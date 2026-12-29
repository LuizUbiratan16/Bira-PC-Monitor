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

/// Prazos que impedem uma leitura travada de parar o programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Quanto um ciclo espera cada coletor. Depois disso, os dados dele ficam como N/A até ele
    /// voltar a responder.
    pub collector: Duration,
    /// Quanto o encerramento espera a thread de coleta antes de abandoná-la.
    pub shutdown: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { collector: Duration::from_secs(3), shutdown: Duration::from_secs(1) }
    }
}

/// Thread de coleta. Encerra quando este valor é descartado.
pub struct Monitor {
    commands: Sender<Command>,
    snapshots: Receiver<Arc<Snapshot>>,
    startup: Receiver<CollectError>,
    /// Desconecta quando a thread de coleta termina.
    finished: Receiver<()>,
    limits: Limits,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    /// `notify` é chamada na thread de coleta a cada snapshot, por exemplo para redesenhar a UI.
    pub fn spawn(
        source: impl Source,
        interval: Duration,
        notify: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        Self::spawn_with_limits(source, interval, Limits::default(), notify)
    }

    /// [`Monitor::spawn`] com outros prazos.
    pub fn spawn_with_limits(
        source: impl Source,
        interval: Duration,
        limits: Limits,
        notify: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        let (command_tx, command_rx) = unbounded();
        let (snapshot_tx, snapshot_rx) = bounded(2);
        let (startup_tx, startup_rx) = bounded(1);
        let (finished_tx, finished_rx) = bounded::<()>(0);
        let overflow = snapshot_rx.clone();
        let thread = thread::Builder::new()
            .name("bira-coleta".into())
            .spawn(move || {
                let _finished = finished_tx;
                let mut engine = match guarded(t!("inicialização"), || Engine::new(source, limits)) {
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
        Ok(Self {
            commands: command_tx,
            snapshots: snapshot_rx,
            startup: startup_rx,
            finished: finished_rx,
            limits,
            thread: Some(thread),
        })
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
        // Uma thread presa em uma chamada ao sistema não pode ser encerrada: ela é abandonada,
        // para que o programa feche mesmo assim.
        let ended = self.finished.recv_timeout(self.limits.shutdown) == Err(RecvTimeoutError::Disconnected);
        if let Some(thread) = self.thread.take()
            && ended
        {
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

type Reply = (Live, Result<()>);

/// Um coletor na sua própria thread, para que um que trave não segure os outros.
struct Worker {
    name: Text,
    requests: Sender<Instant>,
    replies: Receiver<Reply>,
    /// Há um pedido sem resposta.
    pending: bool,
    /// Estourou o prazo e ainda não voltou a responder a tempo.
    late: bool,
    /// Último resultado bom, para saber o que marcar como N/A.
    last: Live,
}

impl Worker {
    /// Quanto se espera um coletor que já atrasou, para não repetir a espera a cada ciclo.
    const LATE_GRACE: Duration = Duration::from_millis(100);

    fn spawn(mut collector: Box<dyn Collector>) -> Result<Self> {
        let name = collector.name();
        let (request_tx, request_rx) = bounded::<Instant>(1);
        let (reply_tx, reply_rx) = bounded::<Reply>(1);
        let label = name.clone();
        thread::Builder::new()
            .name("bira-coletor".into())
            .spawn(move || {
                for now in request_rx {
                    let mut live = Live::default();
                    let result = guarded(label.clone(), || collector.collect(now, &mut live));
                    if reply_tx.send((live, result)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| {
                CollectError::Unsupported(t!("não foi possível criar a thread de coleta: {0}", e.to_string()))
            })?;
        Ok(Self {
            name,
            requests: request_tx,
            replies: reply_rx,
            pending: false,
            late: false,
            last: Live::default(),
        })
    }

    /// Pede uma amostra, a menos que a anterior ainda esteja em andamento.
    fn request(&mut self, now: Instant) -> bool {
        // Uma resposta que chegou depois do prazo é velha demais para ser mostrada.
        if self.pending && self.replies.try_recv().is_ok() {
            self.pending = false;
        }
        if self.pending {
            return false;
        }
        self.pending = self.requests.send(now).is_ok();
        self.pending
    }

    fn receive(&mut self, start: Instant, limit: Duration) -> Reply {
        let limit = if self.late { limit.min(Self::LATE_GRACE) } else { limit };
        match self.replies.recv_deadline(start + limit) {
            Ok((live, result)) => {
                self.pending = false;
                self.late = false;
                if result.is_ok() {
                    self.last = live.clone();
                }
                (live, result)
            }
            Err(_) => self.unanswered(),
        }
    }

    fn unanswered(&mut self) -> Reply {
        self.late = true;
        let reason = t!("o coletor {0} não respondeu a tempo", &self.name);
        (self.last.unavailable(&reason), Err(CollectError::Unsupported(reason)))
    }
}

struct Engine {
    info: Arc<StaticInfo>,
    workers: Vec<Worker>,
    limit: Duration,
    tracker: Tracker,
    sequence: u64,
}

impl Engine {
    fn new(source: impl Source, limits: Limits) -> Result<Self> {
        let (info, collectors) = source.open()?;
        let workers = collectors.into_iter().map(Worker::spawn).collect::<Result<_>>()?;
        Ok(Self {
            info: Arc::new(info),
            workers,
            limit: limits.collector,
            tracker: Tracker::default(),
            sequence: 0,
        })
    }

    fn load_smbios(&mut self, table: &[u8]) {
        let mut info = (*self.info).clone();
        info.memory = memory::build_info(info.memory.usable_mib.clone(), &info.spd, smbios::parse(table));
        info.board.add_smbios(table);
        info.cpu.add_smbios(Ok(table));
        info.gpus.iter_mut().for_each(|g| g.complete(&info.memory));
        self.info = Arc::new(info);
    }

    fn tick(&mut self) -> Snapshot {
        let start = Instant::now();
        let mut live = Live::default();
        let mut errors = Vec::new();
        // Todos começam juntos, e o prazo vale para o ciclo, não para cada um em sequência.
        let asked: Vec<bool> = self.workers.iter_mut().map(|w| w.request(start)).collect();
        for (worker, asked) in self.workers.iter_mut().zip(asked) {
            let (part, result) = if asked { worker.receive(start, self.limit) } else { worker.unanswered() };
            if let Err(e) = result {
                errors.push(t!("{0}: {1}", &worker.name, e));
            }
            live.merge(part);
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
    collect_once_with_limits(source, samples, interval, Limits::default())
}

/// [`collect_once`] com outros prazos.
pub fn collect_once_with_limits(
    source: impl Source,
    samples: u32,
    interval: Duration,
    limits: Limits,
) -> Result<Snapshot> {
    let mut engine = guarded(t!("inicialização"), || Engine::new(source, limits))?;
    let mut snapshot = engine.tick();
    for _ in 1..samples.max(2) {
        thread::sleep(interval);
        snapshot = engine.tick();
    }
    Ok(snapshot)
}
