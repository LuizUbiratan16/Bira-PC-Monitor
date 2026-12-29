//! Prazos e recuperação do monitor, com coletores falsos: roda em qualquer sistema.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use bira_core::{
    Collector, Limits, Live, Metric, Monitor, Result, Snapshot, Source, StaticInfo, collect_once_with_limits,
    cpu::{CoreLive, CpuInfo, CpuLive},
    i18n::Text,
    memory,
    sensors::{Kind, Reading},
    spd::SpdReport,
};

fn static_info() -> StaticInfo {
    let spd = SpdReport::default();
    let smbios = bira_core::smbios::parse(&[]);
    StaticInfo {
        kernel: "falso".into(),
        cpu: CpuInfo {
            name: "CPU falsa".into(),
            vendor: String::new(),
            architecture: String::new(),
            codename: Metric::default(),
            lithography: Metric::default(),
            family: Metric::default(),
            model: Metric::default(),
            stepping: Metric::default(),
            microcode: Metric::default(),
            sockets: 1,
            cores: 1,
            threads: 1,
            tdp_w: Metric::default(),
            power_limit_long_w: Metric::default(),
            power_limit_short_w: Metric::default(),
            base_mhz: Metric::default(),
            min_mhz: Metric::default(),
            max_mhz: Metric::default(),
            bus_mhz: Metric::default(),
            scaling_driver: Metric::default(),
            x86_level: Metric::default(),
            instructions: Vec::new(),
            caches: Vec::new(),
            topology: Vec::new(),
        },
        board: bira_core::board::BoardInfo::unavailable(Text::raw("falso")),
        memory: memory::build_info(Metric::ok(1), &spd, smbios),
        spd,
        gpus: Vec::new(),
    }
}

/// Publica um valor de CPU; antes, espera ser liberado se houver um portão.
struct Cpu {
    gate: Option<Receiver<()>>,
    calls: u32,
}

impl Collector for Cpu {
    fn name(&self) -> Text {
        Text::raw("travado")
    }
    fn collect(&mut self, _: Instant, out: &mut Live) -> Result<()> {
        self.calls += 1;
        // A primeira amostra passa, para haver um último valor conhecido.
        if self.calls > 1
            && let Some(gate) = self.gate.take()
        {
            let _ = gate.recv();
        }
        out.cpu = CpuLive {
            load_percent: Metric::ok(f64::from(self.calls)),
            cores: vec![CoreLive { cpu: 0, load_percent: Metric::ok(1.0), mhz: Metric::ok(1000.0) }],
            ..CpuLive::default()
        };
        out.readings.push(reading("cpu.load", f64::from(self.calls)));
        Ok(())
    }
}

struct Healthy;

impl Collector for Healthy {
    fn name(&self) -> Text {
        Text::raw("saudável")
    }
    fn collect(&mut self, _: Instant, out: &mut Live) -> Result<()> {
        out.readings.push(reading("ok", 1.0));
        Ok(())
    }
}

fn reading(id: &str, value: f64) -> Reading {
    Reading::new(id, Text::raw("g"), Text::raw("l"), Kind::Load, Metric::ok(value))
}

struct Fake(Option<Receiver<()>>);

impl Source for Fake {
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
        Ok((static_info(), vec![Box::new(Cpu { gate: self.0, calls: 0 }), Box::new(Healthy)]))
    }
}

fn stuck() -> (Fake, Sender<()>) {
    let (release, gate) = channel();
    (Fake(Some(gate)), release)
}

fn limits() -> Limits {
    Limits { collector: Duration::from_millis(100), shutdown: Duration::from_millis(500) }
}

#[test]
fn a_stuck_collector_turns_into_na_and_the_others_go_on() {
    let (source, release) = stuck();
    let s = collect_once_with_limits(source, 2, Duration::from_millis(1), limits()).unwrap();
    assert!(s.errors[0].to_string().contains("não respondeu"));
    // O valor anterior não é apresentado como atual, mas o sensor continua na tabela.
    assert_eq!(s.cpu.load_percent.value, None);
    assert_eq!(s.cpu.cores[0].mhz.value, None);
    let row = s.sensor("cpu.load").unwrap();
    assert_eq!((row.current.value, row.max), (None, Some(1.0)));
    assert_eq!(s.sensor("ok").unwrap().current.value, Some(1.0));
    drop(release);
}

fn next(m: &Monitor, wanted: impl Fn(&Snapshot) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        if m.latest().is_some_and(|s| wanted(&s)) {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn the_collector_is_used_again_when_it_answers() {
    let (source, release) = stuck();
    let m = Monitor::spawn_with_limits(source, Duration::from_millis(100), limits(), || {}).unwrap();
    assert!(next(&m, |s| !s.errors.is_empty()));
    release.send(()).unwrap();
    assert!(next(&m, |s| s.errors.is_empty() && s.cpu.load_percent.is_available()));
}

#[test]
fn closing_does_not_wait_for_a_stuck_collector() {
    let (source, release) = stuck();
    let long = Limits { collector: Duration::from_secs(60), shutdown: Duration::from_millis(500) };
    let m = Monitor::spawn_with_limits(source, Duration::from_millis(100), long, || {}).unwrap();
    thread::sleep(Duration::from_millis(400));
    let start = Instant::now();
    drop(m);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    drop(release);
}
