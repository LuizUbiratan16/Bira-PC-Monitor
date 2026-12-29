use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};

use crate::{
    CollectError, Collector, Live, Result, Snapshot, StaticInfo, i18n::Text, memory, sensors::Tracker, smbios,
};

#[derive(Debug, Clone)]
pub enum Command {
    SetInterval(Duration),
    SetPaused(bool),
    ResetStats,
    /// Tabela SMBIOS bruta, obtida com autorização do usuário.
    LoadSmbios(Vec<u8>),
    Stop,
}

/// De onde vêm os dados. Cada plataforma (ou um teste) tem a sua.
pub trait Source: Send + 'static {
    /// Identifica o hardware e cria os coletores. Executado uma vez, na thread de coleta.
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)>;
}

/// Thread de coleta. Encerra quando este valor é descartado.
pub struct Monitor {
    commands: Sender<Command>,
    snapshots: Receiver<Arc<Snapshot>>,
    startup: Receiver<CollectError>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    /// `notify` é chamada na thread de coleta a cada snapshot, por exemplo para redesenhar a UI.
    pub fn spawn(
        source: impl Source,
        interval: Duration,
        notify: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        let (command_tx, command_rx) = unbounded();
        let (snapshot_tx, snapshot_rx) = bounded(2);
        let (startup_tx, startup_rx) = bounded(1);
        let overflow = snapshot_rx.clone();
        let thread = thread::Builder::new()
            .name("bira-coleta".into())
            .spawn(move || {
                let mut engine = match guarded(t!("inicialização"), || Engine::new(source)) {
                    Ok(engine) => engine,
                    Err(e) => {
                        let _ = startup_tx.send(e);
                        notify();
                        return;
                    }
                };
                run(&mut engine, interval, &command_rx, |snapshot| {
                    // Com a janela oculta ninguém consome: descarta o mais antigo.
                    if snapshot_tx.is_full() {
                        let _ = overflow.try_recv();
                    }
                    let _ = snapshot_tx.try_send(snapshot);
                    notify();
                });
            })
            .map_err(|e| {
                CollectError::Unsupported(t!("não foi possível criar a thread de coleta: {0}", e.to_string()))
            })?;
        Ok(Self { commands: command_tx, snapshots: snapshot_rx, startup: startup_rx, thread: Some(thread) })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Snapshot mais recente ainda não lido.
    pub fn latest(&self) -> Option<Arc<Snapshot>> {
        self.snapshots.try_iter().last()
    }

    /// Erro que impediu a coleta de começar.
    pub fn startup_error(&self) -> Option<CollectError> {
        self.startup.try_recv().ok()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    engine: &mut Engine,
    mut interval: Duration,
    commands: &Receiver<Command>,
    publish: impl Fn(Arc<Snapshot>),
) {
    let mut paused = false;
    let mut next = Instant::now();
    loop {
        if !paused && Instant::now() >= next {
            publish(Arc::new(engine.tick()));
            // Se um ciclo demorar mais que o intervalo, não acumula atraso.
            next = (next + interval).max(Instant::now());
        }
        let command = if paused {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            commands.recv_timeout(next.saturating_duration_since(Instant::now()))
        };
        match command {
            Ok(Command::SetInterval(new)) => {
                interval = new.max(Duration::from_millis(100));
                next = Instant::now() + interval;
            }
            Ok(Command::SetPaused(value)) => {
                paused = value;
                next = Instant::now();
            }
            Ok(Command::ResetStats) => engine.tracker.reset(),
            Ok(Command::LoadSmbios(table)) => {
                engine.load_smbios(&table);
                next = Instant::now();
                if paused {
                    publish(Arc::new(engine.tick()));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Converte um pânico em erro, para que um coletor com defeito não derrube os outros.
fn guarded<T>(name: Text, f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let detail = panic
            .downcast_ref::<&str>()
            .map(|s| Text::raw(*s))
            .or_else(|| panic.downcast_ref::<String>().map(Text::from))
            .unwrap_or_else(|| t!("sem mensagem"));
        Err(CollectError::Unsupported(t!("falha interna em {0}: {1}", name, detail)))
    })
}

struct Engine {
    info: Arc<StaticInfo>,
    collectors: Vec<Box<dyn Collector>>,
    tracker: Tracker,
    sequence: u64,
}

impl Engine {
    fn new(source: impl Source) -> Result<Self> {
        let (info, collectors) = source.open()?;
        Ok(Self { info: Arc::new(info), collectors, tracker: Tracker::default(), sequence: 0 })
    }

    fn load_smbios(&mut self, table: &[u8]) {
        let mut info = (*self.info).clone();
        info.memory = memory::build_info(info.memory.usable_mib.clone(), &info.spd, smbios::parse(table));
        self.info = Arc::new(info);
    }

    fn tick(&mut self) -> Snapshot {
        let start = Instant::now();
        let mut live = Live::default();
        let mut errors = Vec::new();
        for collector in &mut self.collectors {
            let name = collector.name();
            if let Err(e) = guarded(name.clone(), || collector.collect(start, &mut live)) {
                errors.push(t!("{0}: {1}", name, e));
            }
        }
        self.sequence += 1;
        Snapshot {
            sequence: self.sequence,
            taken_at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            info: self.info.clone(),
            cpu: live.cpu,
            memory: live.memory,
            gpus: live.gpus,
            sensors: self.tracker.update(live.readings),
            errors,
            collect_ms: start.elapsed().as_secs_f64() * 1000.0,
        }
    }
}

/// Coleta sem thread, para uso em linha de comando. Precisa de ao menos duas amostras,
/// porque uso e potência são calculados pela diferença entre elas.
pub fn collect_once(source: impl Source, samples: u32, interval: Duration) -> Result<Snapshot> {
    let mut engine = guarded(t!("inicialização"), || Engine::new(source))?;
    let mut snapshot = engine.tick();
    for _ in 1..samples.max(2) {
        thread::sleep(interval);
        snapshot = engine.tick();
    }
    Ok(snapshot)
}
