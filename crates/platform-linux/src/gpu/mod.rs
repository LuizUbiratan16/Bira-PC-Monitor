//! GPUs: identificação por PCI/DRM e métricas por driver.

mod amd;
pub mod fdinfo;
mod intel;

use std::{path::PathBuf, sync::Arc, time::Instant};

use bira_core::{
    Metric,
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    pci::{PciDevice, PciIds},
    sensors::Kind,
    t,
};
use bira_gpu_common::{ComputeApis, nvidia};
use bira_hardware_hal::{GpuProbe, GpuProvider};

use crate::{
    SysRoot,
    parse::parse_bars,
    sensors::{Channel, hwmon_channels, is_suspended},
    sysfs::{file_name, list, read, read_num},
};

/// Caminhos de uma GPU, usados pelos backends.
#[derive(Debug, Clone)]
pub struct GpuPaths {
    pub device: PathBuf,
    pub card: Option<PathBuf>,
    pub address: String,
}

/// Sem backend de fabricante, restam o PCI e o hwmon.
struct Unsupported;

impl GpuProbe for Unsupported {
    fn name(&self) -> &'static str {
        "PCI + hwmon"
    }
    fn sample(&mut self, _now: Instant, _live: &mut GpuLive) {}
}

/// Envolve o backend do fabricante com o que o Linux faz igual para qualquer GPU.
struct LinuxGpuProbe {
    device: PathBuf,
    vendor: Box<dyn GpuProbe>,
    hwmon: Vec<Channel>,
}

impl GpuProbe for LinuxGpuProbe {
    fn name(&self) -> &'static str {
        self.vendor.name()
    }

    fn sample(&mut self, now: Instant, live: &mut GpuLive) {
        if is_suspended(&self.device) {
            *live =
                GpuLive::unavailable(t!("GPU suspensa para economizar energia; ler as métricas a acordaria"));
            return;
        }
        live.link_current = link(&self.device, "current");
        self.vendor.sample(now, live);
        apply_hwmon(&self.hwmon, live);
    }

    /// Com hwmon, temperatura, ventoinha e potência já aparecem pelo provider de sensores.
    fn sensors_listed_elsewhere(&self) -> bool {
        !self.hwmon.is_empty()
    }
}

pub struct LinuxGpu {
    pub root: SysRoot,
    pub ids: Arc<PciIds>,
}

impl GpuProvider for LinuxGpu {
    fn discover(&mut self, devices: &[PciDevice]) -> Vec<(GpuInfo, Box<dyn GpuProbe>)> {
        let root = &self.root;
        let compute = detect_compute(root);
        // Classe PCI 0x03: VGA, 3D e demais controladores de vídeo.
        devices
            .iter()
            .filter(|d| d.class >> 16 == 0x03)
            .map(|dev| {
                let device = root.path(&format!("/sys/bus/pci/devices/{}", dev.address));
                let card = find_card(&device);
                let paths = GpuPaths { device, card, address: dev.address.clone() };
                let mut info = identify(root, dev, &paths, &self.ids);
                let mut vendor: Box<dyn GpuProbe> = match (dev.driver.as_deref(), dev.vendor) {
                    (Some("amdgpu" | "radeon"), _) => Box::new(amd::AmdProbe::new(paths.clone())),
                    (Some("i915" | "xe"), _) => Box::new(intel::IntelProbe::new(root.clone(), paths.clone())),
                    (Some("nvidia"), _) => nvidia_probe(root, &paths.address),
                    _ => Box::new(Unsupported),
                };
                info.backend = vendor.name().to_owned();
                compute.fill(dev, &mut info);
                vendor.describe(&mut info);

                let hwmon =
                    list(&paths.device.join("hwmon")).iter().flat_map(|d| hwmon_channels(d)).collect();
                let probe = LinuxGpuProbe { device: paths.device, vendor, hwmon };
                (info, Box::new(probe) as Box<dyn GpuProbe>)
            })
            .collect()
    }
}

/// Fora da raiz da máquina (testes), nada de NVML e o `nvidia-smi` é o da própria raiz.
fn nvidia_probe(root: &SysRoot, address: &str) -> Box<dyn GpuProbe> {
    if root.is_host() {
        nvidia::probe(address)
    } else {
        nvidia::smi_probe(root.path("/usr/bin/nvidia-smi"), address)
    }
}

fn find_card(device: &std::path::Path) -> Option<PathBuf> {
    list(&device.join("drm")).into_iter().find(|p| file_name(p).starts_with("card"))
}

fn identify(root: &SysRoot, dev: &PciDevice, paths: &GpuPaths, ids: &PciIds) -> GpuInfo {
    let d = &paths.device;
    let id = format!("{:04X}:{:04X}", dev.vendor, dev.device);
    let driver_version = match &dev.driver {
        Some(name) => match read(&root.path(&format!("/sys/module/{name}/version"))) {
            Ok(v) => Metric::ok(v),
            Err(_) => Metric::na(t!("driver que acompanha o kernel, sem versão própria")),
        },
        None => Metric::na(t!("nenhum driver carregado")),
    };
    let pci_name = ids.device(dev.vendor, dev.device);
    let mut info = GpuInfo {
        name: pci_name.map_or_else(|| format!("GPU [{id}]"), str::to_owned),
        vendor: ids.vendor(dev.vendor).map_or_else(|| format!("0x{:04X}", dev.vendor), str::to_owned),
        pci_address: dev.address.clone(),
        pci_id: id,
        subsystem_id: Metric::from_option(
            dev.subsystem_vendor.zip(dev.subsystem_device).map(|(v, s)| format!("{v:04X}:{s:04X}")),
            t!("{0} ausente no sysfs", "subsystem".to_owned()),
        ),
        revision: Metric::from_option(
            dev.revision.map(|r| format!("{r:02X}")),
            t!("{0} ausente no sysfs", "revision".to_owned()),
        ),
        drm_card: Metric::from_option(
            paths.card.as_deref().map(file_name),
            t!("o driver não registrou um dispositivo DRM"),
        ),
        driver: Metric::from_option(dev.driver.clone(), t!("nenhum driver carregado")),
        driver_version,
        driver_date: Metric::na(t!("no Linux o driver acompanha o kernel ou o Mesa, sem data própria")),
        vbios: Metric::na(t!("este driver não publica a versão do VBIOS")),
        integrated: Metric::na(t!("o driver não informa se a GPU é integrada")),
        vram_total_mib: Metric::na(t!("este driver não informa a VRAM")),
        bars: read(&d.join("resource")).map(|t| parse_bars(&t)).unwrap_or_default(),
        link_max: link(d, "max"),
        max_core_mhz: Metric::default(),
        power_limit_w: Metric::default(),
        vulkan: Metric::na(t!("não verificado")),
        cuda: Metric::na(t!("não se aplica: CUDA é exclusivo da NVIDIA")),
        rocm: Metric::na(t!("não se aplica: ROCm é da AMD")),
        opencl: Metric::na(t!("não verificado")),
        cores: Metric::na(t!("o driver da GPU não informa este dado")),
        memory_type: Metric::na(t!("o driver da GPU não informa este dado")),
        bus_width_bits: Metric::na(t!("o driver da GPU não informa este dado")),
        bandwidth_gbs: Metric::na(t!("o driver da GPU não informa este dado")),
        ray_tracing: Metric::na(t!("depende do Vulkan, que não atende esta GPU")),
        mesh_shaders: Metric::na(t!("depende do Vulkan, que não atende esta GPU")),
        ..GpuInfo::default()
    };
    info.name_chip((dev.vendor, dev.device), dev.subsystem_vendor, pci_name);
    if let (None, Some(name)) = (&info.board_maker.value, dev.subsystem_vendor.and_then(|v| ids.vendor(v))) {
        info.board_maker = Metric::ok(name.to_owned());
    }
    info
}

/// Link PCIe em texto. GPUs integradas informam `Unknown` ou largura 0/255.
fn link(device: &std::path::Path, which: &str) -> Metric<String> {
    let speed = read(&device.join(format!("{which}_link_speed")));
    let width = read_num::<u32>(&device.join(format!("{which}_link_width")));
    match (speed, width) {
        (Ok(s), Ok(w)) if !s.starts_with("Unknown") && (1..=32).contains(&w) => {
            Metric::ok(format!("x{w} @ {}", s.trim_end_matches(" PCIe")))
        }
        (Err(e), _) | (_, Err(e)) => Metric::na(e),
        _ => Metric::na(t!("sem link PCIe físico (GPU integrada ao processador)")),
    }
}

/// Preenche a partir do hwmon o que o backend deixou em aberto.
fn apply_hwmon(channels: &[Channel], live: &mut GpuLive) {
    let find = |kind: Kind, labels: &[&str]| {
        channels
            .iter()
            .find(|c| {
                c.kind == kind
                    && (labels.is_empty() || matches!(&c.label, Text::Raw(l) if labels.contains(&l.as_str())))
            })
            .map(Channel::read)
    };
    let set = |slot: &mut Metric<f64>, found: Option<Metric<f64>>| {
        if let Some(m) = found
            && !slot.is_available()
        {
            *slot = m;
        }
    };
    set(
        &mut live.temperature_c,
        find(Kind::Temperature, &["edge", "pkg"]).or_else(|| find(Kind::Temperature, &[])),
    );
    set(&mut live.hotspot_c, find(Kind::Temperature, &["junction"]));
    set(&mut live.memory_temperature_c, find(Kind::Temperature, &["mem", "vram"]));
    set(&mut live.fan_rpm, find(Kind::Fan, &[]));
    set(&mut live.fan_percent, find(Kind::FanDuty, &[]));
    set(&mut live.power_w, find(Kind::Power, &[]));
    set(&mut live.core_mhz, find(Kind::Clock, &["sclk"]));
    set(&mut live.memory_mhz, find(Kind::Clock, &["mclk"]));
}

fn has_library(root: &SysRoot, name: &str) -> bool {
    ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/opt/rocm/lib"]
        .iter()
        .any(|d| root.path(d).join(name).exists())
}

fn detect_compute(root: &SysRoot) -> ComputeApis {
    ComputeApis {
        vulkan: bira_gpu_common::Vulkan::detect(root.is_host()),
        cuda: has_library(root, "libcuda.so.1"),
        kfd: root.path("/dev/kfd").exists(),
        rocm: has_library(root, "libhsa-runtime64.so.1"),
        opencl: list(&root.path("/etc/OpenCL/vendors"))
            .iter()
            .map(|p| file_name(p).trim_end_matches(".icd").to_owned())
            .collect(),
    }
}
