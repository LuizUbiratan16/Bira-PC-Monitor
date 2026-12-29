use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};

use crate::{
    CollectError, Collector, Live, Result, Snapshot, StaticInfo, SysRoot, board,
    cpu::{self, CpuCollector},
    gpu::GpuCollector,
    i18n::Text,
    memory::{self, MemoryCollector},
    pci::{self, PciIds},
    sensors::{HwmonCollector, RaplCollector, Tracker},
    smbios, spd,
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

impl Source for SysRoot {
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
        let root = self;
        let cpu = cpu::read_info(&root)?;
        let ids = PciIds::load(&root);
        let devices = pci::enumerate(&root);
        let spd = spd::read_all(&root);
        let usable_mib = memory::read_usable_mib(&root);
        let memory = memory::build_info(usable_mib, &spd, smbios::read(&root));
        let (gpu, gpus) = GpuCollector::discover(&root, &devices, &ids);
        let collectors: Vec<Box<dyn Collector>> = vec![
            Box::new(CpuCollector::new(root.clone(), &cpu)),
            Box::new(MemoryCollector::new(root.clone())),
            Box::new(gpu),
            Box::new(HwmonCollector::new(root.clone())),
            Box::new(RaplCollector::new(&root)),
        ];
        let info = StaticInfo {
            kernel: cpu::kernel_release(&root),
            board: board::read_info(&root, &devices, &ids),
            cpu,
            memory,
            spd,
            gpus,
        };
        Ok((info, collectors))
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;
    impl Collector for Broken {
        fn name(&self) -> Text {
            Text::raw("defeituoso")
        }
        fn collect(&mut self, _: Instant, _: &mut Live) -> Result<()> {
            panic!("estouro")
        }
    }

    /// Só `/proc`: simula um contêiner sem `/sys`.
    fn bare_root() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let proc = tmp.path().join("proc");
        std::fs::create_dir_all(&proc).unwrap();
        std::fs::write(proc.join("cpuinfo"), include_str!("../tests/fixtures/cpuinfo-tigerlake.txt"))
            .unwrap();
        std::fs::write(proc.join("meminfo"), include_str!("../tests/fixtures/meminfo.txt")).unwrap();
        std::fs::write(proc.join("stat"), "cpu  1 0 1 8 0 0 0 0\ncpu0 1 0 1 8 0 0 0 0\n").unwrap();
        tmp
    }

    #[test]
    fn missing_sysfs_and_panics_do_not_stop_the_tick() {
        let tmp = bare_root();
        let mut engine = Engine::new(SysRoot::new(tmp.path())).unwrap();
        engine.collectors.insert(0, Box::new(Broken));
        let s = engine.tick();
        assert!(s.errors.iter().any(|e| e.to_string().contains("estouro")));
        assert!(s.memory.total_mib.is_available());
        assert_eq!(s.cpu.cores[0].mhz.note, Some(t!("lido de /proc/cpuinfo")));
        assert!(!s.info.board.vendor.is_available());
        assert!(!s.info.cpu.tdp_w.is_available());
    }

    #[test]
    fn thread_publishes_pauses_and_stops() {
        let tmp = bare_root();
        let m = Monitor::spawn(SysRoot::new(tmp.path()), Duration::from_millis(100), || {}).unwrap();
        thread::sleep(Duration::from_millis(1500));
        let first = m.latest().expect("nenhum snapshot").sequence;
        m.send(Command::SetPaused(true));
        thread::sleep(Duration::from_millis(300));
        m.latest();
        thread::sleep(Duration::from_millis(300));
        assert!(m.latest().is_none());
        m.send(Command::SetPaused(false));
        thread::sleep(Duration::from_millis(300));
        assert!(m.latest().unwrap().sequence > first);
        drop(m);
    }

    #[test]
    fn startup_failure_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let m = Monitor::spawn(SysRoot::new(tmp.path()), Duration::from_millis(100), || {}).unwrap();
        thread::sleep(Duration::from_millis(300));
        assert!(m.startup_error().unwrap().to_string().contains("cpuinfo"));
    }
}
