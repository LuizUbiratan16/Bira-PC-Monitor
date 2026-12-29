//! O monitor sobre uma raiz do Linux quase vazia.

#![cfg(target_os = "linux")]

use std::{
    thread,
    time::{Duration, Instant},
};

use bira_core::{
    Collector, Command, Limits, Live, Monitor, Result, Source, StaticInfo, collect_once, i18n::Text, t,
};
use bira_platform_linux::SysRoot;

/// Só `/proc`: simula um contêiner sem `/sys`.
fn bare_root() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let proc = tmp.path().join("proc");
    std::fs::create_dir_all(&proc).unwrap();
    std::fs::write(proc.join("cpuinfo"), include_str!("fixtures/cpuinfo-tigerlake.txt")).unwrap();
    std::fs::write(proc.join("meminfo"), include_str!("fixtures/meminfo.txt")).unwrap();
    std::fs::write(proc.join("stat"), "cpu  1 0 1 8 0 0 0 0\ncpu0 1 0 1 8 0 0 0 0\n").unwrap();
    tmp
}

struct Broken;

impl Collector for Broken {
    fn name(&self) -> Text {
        Text::raw("defeituoso")
    }
    fn collect(&mut self, _: Instant, _: &mut Live) -> Result<()> {
        panic!("estouro")
    }
}

/// O backend real com um coletor defeituoso na frente.
struct WithBroken(SysRoot);

impl Source for WithBroken {
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
        let (info, mut collectors) = self.0.open()?;
        collectors.insert(0, Box::new(Broken));
        Ok((info, collectors))
    }
}

#[test]
fn missing_sysfs_and_panics_do_not_stop_the_tick() {
    let tmp = bare_root();
    let source = WithBroken(SysRoot::isolated(tmp.path()));
    let s = collect_once(source, 2, Duration::from_millis(1)).unwrap();
    assert!(s.errors.iter().any(|e| e.to_string().contains("estouro")));
    assert!(s.memory.total_mib.is_available());
    assert_eq!(s.cpu.cores[0].mhz.note, Some(t!("lido de /proc/cpuinfo")));
    assert!(!s.info.board.vendor.is_available());
    assert!(!s.info.cpu.tdp_w.is_available());
}

#[test]
fn thread_publishes_pauses_and_stops() {
    let tmp = bare_root();
    let m = Monitor::spawn(SysRoot::isolated(tmp.path()), Duration::from_millis(100), || {}).unwrap();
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
    let m = Monitor::spawn(SysRoot::isolated(tmp.path()), Duration::from_millis(100), || {}).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert!(m.startup_error().unwrap().to_string().contains("cpuinfo"));
}

#[test]
fn smbios_granted_later_fills_the_memory_tab() {
    let tmp = bare_root();
    let m = Monitor::spawn(SysRoot::isolated(tmp.path()), Duration::from_millis(100), || {}).unwrap();
    thread::sleep(Duration::from_millis(400));
    assert!(!m.latest().unwrap().info.memory.installed_mib.is_available());
    // Um módulo de 8 GiB (tipo 17) e o fim da tabela.
    let mut table = vec![0u8; 0x28];
    (table[0], table[1], table[0x0D]) = (17, 0x28, 0x20);
    table.extend([0, 0, 127, 4, 0, 0, 0, 0]);
    m.send(Command::LoadSmbios(table));
    thread::sleep(Duration::from_millis(400));
    let memory = &m.latest().unwrap().info.memory;
    assert_eq!(memory.installed_mib.value, Some(8192));
    assert!(memory.usable_mib.is_available());
}

/// Um arquivo do kernel que nunca responde: um FIFO sem ninguém para escrever.
fn hang(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    assert!(std::process::Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[test]
fn a_stuck_kernel_file_neither_freezes_the_monitor_nor_blocks_the_exit() {
    let tmp = bare_root();
    hang(&tmp.path().join("proc/stat"));
    let limits = Limits { collector: Duration::from_millis(200), ..Limits::default() };
    let root = SysRoot::isolated(tmp.path());
    let m = Monitor::spawn_with_limits(root, Duration::from_millis(100), limits, || {}).unwrap();
    thread::sleep(Duration::from_millis(800));
    let s = m.latest().expect("o monitor parou de publicar");
    assert!(s.errors.iter().any(|e| e.to_string().contains("não respondeu")));
    assert!(s.memory.total_mib.is_available());
    let start = Instant::now();
    drop(m);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}
