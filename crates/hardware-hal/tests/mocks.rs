//! O monitor sobre um `Backend` inteiramente falso: roda igual em qualquer sistema operacional.

use std::time::{Duration, Instant};

use bira_core::{
    CollectError, Metric, Result, SysRoot,
    board::{self, BoardInfo},
    collect_once,
    cpu::{CoreLive, CpuInfo, CpuLive},
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    memory::MemoryLive,
    pci::PciDevice,
    sensors::{Kind, Reading},
    spd::SpdReport,
};
use bira_hardware_hal::*;

/// Modelos sem dados, obtidos de uma coleta sobre um diretório quase vazio.
fn empty_models() -> (CpuInfo, BoardInfo) {
    let cpu = CpuInfo {
        name: "CPU falsa".into(),
        vendor: "Teste".into(),
        architecture: "mock".into(),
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
    };
    let nowhere = SysRoot::isolated("/nao/existe");
    (cpu, board::read_info(&nowhere, &[], &Default::default()))
}

struct Cpu {
    fail_sample: bool,
}

impl CpuProvider for Cpu {
    fn info(&mut self) -> Result<CpuInfo> {
        Ok(empty_models().0)
    }

    fn sample(&mut self, _: Instant) -> Result<CpuLive> {
        if self.fail_sample {
            return Err(CollectError::Unsupported(Text::raw("contador indisponível")));
        }
        Ok(CpuLive {
            load_percent: Metric::ok(25.0),
            cores: vec![CoreLive {
                cpu: 0,
                load_percent: Metric::ok(25.0),
                mhz: Metric::na(Text::raw("sem clock")),
            }],
            ..CpuLive::default()
        })
    }
}

struct Memory;

impl MemoryProvider for Memory {
    fn usable_mib(&mut self) -> Metric<u64> {
        Metric::ok(8192)
    }
    fn sample(&mut self, _: Instant) -> Result<MemoryLive> {
        Ok(MemoryLive { used_percent: Metric::ok(50.0), ..MemoryLive::default() })
    }
    fn spd(&mut self) -> SpdReport {
        SpdReport { modules: Vec::new(), notes: vec![Text::raw("sem SPD nesta plataforma")] }
    }
}

struct Firmware;

impl FirmwareProvider for Firmware {
    fn smbios_table(&mut self) -> Result<Vec<u8>> {
        Err(CollectError::Permission { path: "SMBIOS".into() })
    }
    fn board(&mut self, _: &[PciDevice]) -> BoardInfo {
        empty_models().1
    }
}

struct Pci;

impl PciProvider for Pci {
    fn devices(&mut self) -> Result<Vec<PciDevice>> {
        Err(CollectError::Unsupported(Text::raw("sem PCI")))
    }
}

struct Probe {
    listed_elsewhere: bool,
}

impl GpuProbe for Probe {
    fn name(&self) -> &'static str {
        "mock"
    }
    fn sample(&mut self, _: Instant, live: &mut GpuLive) {
        live.load_percent = Metric::ok(10.0);
    }
    fn sensors_listed_elsewhere(&self) -> bool {
        self.listed_elsewhere
    }
}

fn gpu_info() -> GpuInfo {
    let mut info = GpuInfo {
        name: "GPU falsa".into(),
        vendor: "Teste".into(),
        pci_address: String::new(),
        pci_id: String::new(),
        subsystem_id: Metric::default(),
        revision: Metric::default(),
        drm_card: Metric::default(),
        driver: Metric::default(),
        driver_version: Metric::default(),
        vbios: Metric::default(),
        integrated: Metric::default(),
        vram_total_mib: Metric::default(),
        bars: Vec::new(),
        link_max: Metric::default(),
        max_core_mhz: Metric::default(),
        power_limit_w: Metric::default(),
        vulkan: Metric::default(),
        cuda: Metric::default(),
        rocm: Metric::default(),
        opencl: Metric::default(),
        backend: String::new(),
    };
    info.backend = "mock".into();
    info
}

struct Gpus;

impl GpuProvider for Gpus {
    fn discover(&mut self, _: &[PciDevice]) -> Vec<(GpuInfo, Box<dyn GpuProbe>)> {
        vec![
            (gpu_info(), Box::new(Probe { listed_elsewhere: false })),
            (gpu_info(), Box::new(Probe { listed_elsewhere: true })),
        ]
    }
}

struct Extra;

impl SensorProvider for Extra {
    fn name(&self) -> Text {
        Text::raw("extra")
    }
    fn sample(&mut self, _: Instant, out: &mut Vec<Reading>) -> Result<()> {
        out.push(Reading::new("x.1", Text::raw("x"), Text::raw("x"), Kind::Fan, Metric::ok(900.0)));
        Ok(())
    }
}

fn backend(fail_sample: bool) -> Backend {
    Backend {
        system: "mock 1.0".into(),
        cpu: Box::new(Cpu { fail_sample }),
        memory: Box::new(Memory),
        firmware: Box::new(Firmware),
        pci: Box::new(Pci),
        gpu: Box::new(Gpus),
        sensors: vec![Box::new(Extra)],
    }
}

#[test]
fn sensor_ids_are_the_same_on_every_platform() {
    let s = collect_once(backend(false), 2, Duration::from_millis(1)).unwrap();
    let ids: Vec<&str> = s.sensors.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "cpu.load",
            "cpu.0.load",
            "cpu.0.clock",
            "mem.used",
            "gpu.0.load",
            "gpu.0.core",
            "gpu.0.memory",
            "gpu.0.temp",
            "gpu.0.fan",
            "gpu.0.power",
            "gpu.1.load",
            "gpu.1.core",
            "gpu.1.memory",
            "x.1",
        ]
    );
    assert_eq!(s.info.kernel, "mock 1.0");
    assert_eq!(s.info.memory.usable_mib.value, Some(8192));
    // O motivo da falta do SMBIOS chega à aba Memória.
    assert!(s.info.memory.installed_mib.note.as_ref().unwrap().to_string().contains("SMBIOS"));
    assert_eq!(s.sensor("cpu.0.clock").unwrap().current.value, None);
    assert!(s.errors.is_empty());
}

#[test]
fn a_failing_provider_does_not_take_the_others_down() {
    let s = collect_once(backend(true), 2, Duration::from_millis(1)).unwrap();
    assert_eq!(s.errors.len(), 1);
    assert!(s.errors[0].to_string().contains("contador indisponível"));
    assert!(s.sensor("cpu.load").is_none());
    assert!(s.sensor("mem.used").is_some() && s.sensor("x.1").is_some());
}
