//! GPUs: identificação por PCI/DRM e métricas por backend de fabricante.

mod amd;
pub mod fdinfo;
mod intel;
mod nvidia;
#[cfg(feature = "vulkan")]
mod vulkan;

use std::{path::PathBuf, time::Instant};

use serde::Serialize;

use crate::{
    Collector, Live, Metric, Result, SysRoot,
    i18n::Text,
    pci::{Bar, PciDevice, PciIds, parse_bars},
    sensors::{Channel, Kind, Reading, hwmon_channels, is_suspended},
    sysfs::{file_name, list, read, read_num},
};

pub use amd::parse_dpm;
pub use nvidia::parse_smi;

#[derive(Debug, Clone, Serialize)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub pci_address: String,
    pub pci_id: String,
    pub subsystem_id: Metric<String>,
    pub revision: Metric<String>,
    pub drm_card: Metric<String>,
    pub driver: Metric<String>,
    pub driver_version: Metric<String>,
    pub vbios: Metric<String>,
    pub integrated: Metric<bool>,
    pub vram_total_mib: Metric<f64>,
    pub bars: Vec<Bar>,
    pub link_max: Metric<String>,
    pub max_core_mhz: Metric<f64>,
    pub power_limit_w: Metric<f64>,
    pub vulkan: Metric<String>,
    pub cuda: Metric<Text>,
    pub rocm: Metric<Text>,
    pub opencl: Metric<String>,
    pub backend: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GpuLive {
    pub load_percent: Metric<f64>,
    pub memory_load_percent: Metric<f64>,
    pub vram_used_mib: Metric<f64>,
    /// Memória do sistema usada pela GPU (GTT ou iGPU).
    pub shared_used_mib: Metric<f64>,
    pub core_mhz: Metric<f64>,
    pub memory_mhz: Metric<f64>,
    pub temperature_c: Metric<f64>,
    pub hotspot_c: Metric<f64>,
    pub memory_temperature_c: Metric<f64>,
    pub fan_rpm: Metric<f64>,
    pub fan_percent: Metric<f64>,
    pub power_w: Metric<f64>,
    pub link_current: Metric<String>,
}

impl GpuLive {
    /// Todas as métricas indisponíveis pelo mesmo motivo.
    pub fn unavailable(reason: impl Into<Text>) -> Self {
        let reason = reason.into();
        let na = || Metric::na(&reason);
        Self {
            load_percent: na(),
            memory_load_percent: na(),
            vram_used_mib: na(),
            shared_used_mib: na(),
            core_mhz: na(),
            memory_mhz: na(),
            temperature_c: na(),
            hotspot_c: na(),
            memory_temperature_c: na(),
            fan_rpm: na(),
            fan_percent: na(),
            power_w: na(),
            link_current: Metric::na(&reason),
        }
    }
}

/// Backend de um fabricante. Sobrescreve apenas o que sabe ler.
pub trait GpuProbe: Send {
    fn name(&self) -> &'static str;
    /// Completa a identificação, uma vez.
    fn describe(&mut self, _info: &mut GpuInfo) {}
    /// Lê as métricas do ciclo.
    fn sample(&mut self, now: Instant, live: &mut GpuLive);
}

/// Caminhos de uma GPU, usados pelos backends.
#[derive(Debug, Clone)]
pub struct GpuPaths {
    pub device: PathBuf,
    pub card: Option<PathBuf>,
    pub address: String,
}

struct Unsupported;

impl GpuProbe for Unsupported {
    fn name(&self) -> &'static str {
        "PCI + hwmon"
    }
    fn sample(&mut self, _now: Instant, _live: &mut GpuLive) {}
}

struct Gpu {
    paths: GpuPaths,
    probe: Box<dyn GpuProbe>,
    hwmon: Vec<Channel>,
}

pub struct GpuCollector {
    gpus: Vec<Gpu>,
}

fn find_card(device: &std::path::Path) -> Option<PathBuf> {
    list(&device.join("drm")).into_iter().find(|p| file_name(p).starts_with("card"))
}

impl GpuCollector {
    /// Identifica as GPUs e escolhe o backend de cada uma.
    pub fn discover(root: &SysRoot, devices: &[PciDevice], ids: &PciIds) -> (Self, Vec<GpuInfo>) {
        let compute = ComputeApis::detect(root);
        let (mut gpus, mut infos) = (Vec::new(), Vec::new());
        // Classe PCI 0x03: VGA, 3D e demais controladores de vídeo.
        for dev in devices.iter().filter(|d| d.class >> 16 == 0x03) {
            let paths = GpuPaths {
                device: dev.path.clone(),
                card: find_card(&dev.path),
                address: dev.address.clone(),
            };
            let mut info = identify(root, dev, &paths, ids);
            let mut probe: Box<dyn GpuProbe> = match (dev.driver.as_deref(), dev.vendor) {
                (Some("amdgpu" | "radeon"), _) => Box::new(amd::AmdProbe::new(paths.clone())),
                (Some("i915" | "xe"), _) => Box::new(intel::IntelProbe::new(root.clone(), paths.clone())),
                (Some("nvidia"), _) => nvidia::probe(root, &paths),
                _ => Box::new(Unsupported),
            };
            info.backend = probe.name().to_owned();
            compute.fill(dev, &mut info);
            probe.describe(&mut info);

            let hwmon: Vec<Channel> =
                list(&dev.path.join("hwmon")).iter().flat_map(|d| hwmon_channels(d)).collect();
            gpus.push(Gpu { paths, probe, hwmon });
            infos.push(info);
        }
        (Self { gpus }, infos)
    }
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
    GpuInfo {
        name: ids.device(dev.vendor, dev.device).map_or_else(|| format!("GPU [{id}]"), str::to_owned),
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
        backend: String::new(),
    }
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

impl Collector for GpuCollector {
    fn name(&self) -> Text {
        Text::raw("GPU")
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        for (i, gpu) in self.gpus.iter_mut().enumerate() {
            let live = if is_suspended(&gpu.paths.device) {
                GpuLive::unavailable(t!("GPU suspensa para economizar energia; ler as métricas a acordaria"))
            } else {
                let mut live =
                    GpuLive { link_current: link(&gpu.paths.device, "current"), ..GpuLive::default() };
                gpu.probe.sample(now, &mut live);
                apply_hwmon(&gpu.hwmon, &mut live);
                live
            };
            let group = Text::raw(format!("GPU {i}"));
            let mut push = |id: &str, label: Text, kind, value: &Metric<f64>| {
                out.readings.push(Reading::new(format!("gpu.{i}.{id}"), &group, label, kind, value.clone()));
            };
            push("load", t!("Uso"), Kind::Load, &live.load_percent);
            push("core", t!("Clock do núcleo"), Kind::Clock, &live.core_mhz);
            push("memory", t!("Clock da memória"), Kind::Clock, &live.memory_mhz);
            // Com hwmon, estes já aparecem na tabela pelo HwmonCollector.
            if gpu.hwmon.is_empty() {
                push("temp", t!("Temperatura"), Kind::Temperature, &live.temperature_c);
                push("fan", t!("Ventoinha"), Kind::FanDuty, &live.fan_percent);
                push("power", t!("Potência"), Kind::Power, &live.power_w);
            }
            out.gpus.push(live);
        }
        Ok(())
    }
}

/// APIs de computação instaladas no sistema.
struct ComputeApis {
    #[cfg(feature = "vulkan")]
    vulkan: Result<Vec<vulkan::VulkanDevice>, Text>,
    cuda: bool,
    kfd: bool,
    rocm: bool,
    opencl: Vec<String>,
}

fn has_library(root: &SysRoot, name: &str) -> bool {
    ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/opt/rocm/lib"]
        .iter()
        .any(|d| root.path(d).join(name).exists())
}

impl ComputeApis {
    fn detect(root: &SysRoot) -> Self {
        Self {
            #[cfg(feature = "vulkan")]
            vulkan: if root.is_host() { vulkan::enumerate() } else { Ok(Vec::new()) },
            cuda: has_library(root, "libcuda.so.1"),
            kfd: root.path("/dev/kfd").exists(),
            rocm: has_library(root, "libhsa-runtime64.so.1"),
            opencl: list(&root.path("/etc/OpenCL/vendors"))
                .iter()
                .map(|p| file_name(p).trim_end_matches(".icd").to_owned())
                .collect(),
        }
    }

    fn fill(&self, dev: &PciDevice, info: &mut GpuInfo) {
        #[cfg(feature = "vulkan")]
        match &self.vulkan {
            Ok(devices) => match vulkan::matching(devices, dev) {
                Some(v) => {
                    info.name = v.name.clone();
                    info.vulkan = Metric::noted(v.api_version.clone(), v.driver.clone());
                    info.integrated = Metric::ok(v.integrated);
                    info.vram_total_mib = if v.integrated {
                        Metric::na(t!("GPU integrada: não tem VRAM própria, usa a RAM do sistema"))
                    } else {
                        Metric::noted(v.device_local_mib, t!("maior heap local informado pelo Vulkan"))
                    };
                }
                None => info.vulkan = Metric::na(t!("nenhum driver Vulkan instalado atende esta GPU")),
            },
            Err(e) => info.vulkan = Metric::na(e),
        }
        #[cfg(not(feature = "vulkan"))]
        {
            info.vulkan = Metric::na(t!("o Bira PC Monitor foi compilado sem a feature vulkan"));
        }

        if dev.vendor == 0x10DE {
            info.cuda = if self.cuda {
                Metric::noted(t!("Disponível"), t!("libcuda.so.1 encontrada"))
            } else {
                Metric::na(t!("libcuda.so.1 não encontrada (driver proprietário da NVIDIA)"))
            };
        }
        if dev.vendor == 0x1002 {
            info.rocm = match (self.kfd, self.rocm) {
                (true, true) => {
                    Metric::noted(t!("Disponível"), t!("/dev/kfd e libhsa-runtime64 encontrados"))
                }
                (true, false) => {
                    Metric::na(t!("o kernel tem suporte (/dev/kfd), mas o runtime ROCm não está instalado"))
                }
                _ => Metric::na(t!("/dev/kfd não existe")),
            };
        }
        info.opencl = if self.opencl.is_empty() {
            Metric::na(t!("nenhum ICD em /etc/OpenCL/vendors"))
        } else {
            Metric::noted(
                self.opencl.join(", "),
                t!("ICDs instalados no sistema, não necessariamente para esta GPU"),
            )
        };
    }
}
