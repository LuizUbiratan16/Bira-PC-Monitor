//! GPUs no Windows: contadores do kernel para todas e a biblioteca do fabricante para o resto.

use std::time::Instant;

use bira_core::{
    Metric,
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    pci::PciDevice,
    t,
};
use bira_gpu_common::{Vulkan, nvidia};
use bira_hardware_hal::{GpuProbe, GpuProvider};

use crate::{
    igcl,
    kmt::Adapter,
    parse::{busiest, pcie_link},
    pci::{self, Entry},
    win::{in_system32, registry_text},
};

const INTEL: u32 = 0x8086;
const NVIDIA: u32 = 0x10DE;
const AMD: u32 = 0x1002;
const MIB: f64 = 1_048_576.0;

pub struct WindowsGpu;

impl GpuProvider for WindowsGpu {
    fn discover(&mut self, _pci: &[PciDevice]) -> Vec<(GpuInfo, Box<dyn GpuProbe>)> {
        // De novo, porque a leitura precisa do nó e do nome que o `PciDevice` não carrega.
        let entries: Vec<Entry> = pci::enumerate()
            .unwrap_or_default()
            .into_iter()
            // Classe PCI 0x03: VGA, 3D e demais controladores de vídeo.
            .filter(|e| e.device.class >> 16 == 0x03)
            .collect();
        if entries.is_empty() {
            return Vec::new();
        }
        let vulkan = Vulkan::detect(true);
        // Sem a biblioteca da Intel, ficam os contadores do Windows.
        let mut intel = match entries.iter().any(|e| e.device.vendor == INTEL) {
            true => igcl::probes().unwrap_or_default(),
            false => Vec::new(),
        };
        entries
            .into_iter()
            .map(|entry| {
                let dev = &entry.device;
                let vendor: Option<Box<dyn GpuProbe>> = match (dev.vendor, dev.driver.as_deref()) {
                    (INTEL, _) => intel
                        .iter()
                        .position(|(address, _)| *address == dev.address)
                        .map(|i| Box::new(intel.swap_remove(i).1) as _),
                    (NVIDIA, Some(driver)) if driver.eq_ignore_ascii_case("nvlddmkm") => {
                        Some(nvidia::probe(&dev.address))
                    }
                    _ => None,
                };
                let mut info = identify(&entry);
                vulkan.fill(dev, &mut info);
                let mut probe = WindowsGpuProbe::new(entry, vendor);
                probe.describe(&mut info);
                (info, Box::new(probe) as Box<dyn GpuProbe>)
            })
            .collect()
    }
}

struct WindowsGpuProbe {
    entry: Entry,
    adapter: Option<Adapter>,
    vendor: Option<Box<dyn GpuProbe>>,
    integrated: bool,
    /// Tempo ocupado de cada engine na última leitura.
    busy: Option<(Instant, Vec<i64>)>,
}

/// Completa o que a biblioteca do fabricante não informou, sem trocar um motivo por outro.
fn complete(slot: &mut Metric<f64>, found: Metric<f64>) {
    let untouched = slot.note == Metric::<f64>::default().note;
    if !slot.is_available() && (found.is_available() || untouched) {
        *slot = found;
    }
}

/// Os contadores do Windows usam zero para o que o driver não preenche.
fn nonzero(value: f64) -> Metric<f64> {
    Metric::from_option((value > 0.0).then_some(value), t!("o driver da GPU não informa este dado"))
}

impl WindowsGpuProbe {
    fn new(entry: Entry, vendor: Option<Box<dyn GpuProbe>>) -> Self {
        Self { entry, adapter: None, vendor, integrated: false, busy: None }
    }

    /// Abre a GPU no kernel, de novo se o driver foi reiniciado ou atualizado.
    fn adapter(&mut self) -> Result<&Adapter, Text> {
        if self.adapter.is_none() {
            self.busy = None;
            self.adapter = Adapter::open(&self.entry.device.address)?;
        }
        self.adapter.as_ref().ok_or_else(|| t!("o Windows não tem um driver de vídeo ativo para esta GPU"))
    }

    fn kernel(&mut self, now: Instant, live: &mut GpuLive) -> Result<(), Text> {
        let integrated = self.integrated;
        let adapter = self.adapter()?;
        let (busy, memory) = (adapter.running_time()?, adapter.memory()?);
        let performance = adapter.performance().unwrap_or_default();
        let (core, _) = adapter.core_clock();

        let load = self.busy.as_ref().and_then(|(before, old)| busiest(old, &busy, now - *before));
        complete(
            &mut live.load_percent,
            match load {
                Some(load) => Metric::noted(load, t!("engine mais ocupada, somando todos os programas")),
                None => Metric::na(t!("aguardando a segunda amostra")),
            },
        );
        self.busy = Some((now, busy));

        live.shared_used_mib = Metric::ok(memory.shared as f64 / MIB);
        if !integrated || self.entry.device.vendor != INTEL {
            complete(&mut live.vram_used_mib, Metric::ok(memory.dedicated as f64 / MIB));
        }
        complete(&mut live.core_mhz, nonzero(core as f64 / 1e6));
        if !integrated {
            complete(&mut live.memory_mhz, nonzero(performance.MemoryFrequency as f64 / 1e6));
            complete(&mut live.fan_rpm, nonzero(f64::from(performance.FanRPM)));
        }
        complete(&mut live.temperature_c, nonzero(f64::from(performance.Temperature) / 10.0));
        Ok(())
    }
}

impl GpuProbe for WindowsGpuProbe {
    fn name(&self) -> &'static str {
        self.vendor.as_ref().map_or("WDDM", |v| v.name())
    }

    fn describe(&mut self, info: &mut GpuInfo) {
        let intel = self.entry.device.vendor == INTEL;
        let kernel =
            self.adapter().map(|a| (a.integrated(), a.bios(), a.dedicated_bytes(), a.core_clock().1));
        if let Ok((integrated, bios, dedicated, max_clock)) = kernel {
            if !info.integrated.is_available()
                && let Some(integrated) = integrated
            {
                info.integrated = Metric::ok(integrated);
            }
            info.vbios = Metric::from_option(bios, t!("este driver não publica a versão do VBIOS"));
            info.vram_total_mib = Metric::from(dedicated).map(|b| b as f64 / MIB);
            info.max_core_mhz = nonzero(max_clock as f64 / 1e6);
        }
        if let Some(vendor) = &mut self.vendor {
            vendor.describe(info);
        }
        self.integrated = info.integrated.value == Some(true);
        if self.integrated {
            if intel {
                info.vram_total_mib =
                    Metric::na(t!("GPU integrada: não tem VRAM própria, usa a RAM do sistema"));
            } else if info.vram_total_mib.is_available() {
                info.vram_total_mib.note = Some(t!("RAM reservada para a GPU pelo firmware"));
            }
            info.power_limit_w =
                Metric::na(t!("a iGPU divide o limite de potência do processador (aba CPU)"));
        }
        info.link_max = self.link(pci::Link::Max);
        info.backend = match &self.vendor {
            Some(vendor) => format!("WDDM + {}", vendor.name()),
            None => "WDDM".to_owned(),
        };
    }

    fn sample(&mut self, now: Instant, live: &mut GpuLive) {
        if self.entry.is_suspended() {
            self.busy = None;
            *live =
                GpuLive::unavailable(t!("GPU suspensa para economizar energia; ler as métricas a acordaria"));
            return;
        }
        if self.integrated {
            let fan = t!("a iGPU não tem ventoinha própria");
            (live.fan_rpm, live.fan_percent) = (Metric::na(&fan), Metric::na(&fan));
            live.memory_mhz = Metric::na(t!("a iGPU usa a RAM do sistema; veja a aba Memória"));
            if self.entry.device.vendor == INTEL {
                live.vram_used_mib = Metric::na(t!("GPU integrada: não tem VRAM própria"));
            }
        }
        if let Some(vendor) = &mut self.vendor {
            vendor.sample(now, live);
        }
        let missing = match self.kernel(now, live) {
            Ok(()) => t!("o driver da GPU não informa este dado"),
            Err(e) => {
                // Um handle antigo deixa de valer quando o driver reinicia.
                self.adapter = None;
                e
            }
        };
        for slot in [
            &mut live.load_percent,
            &mut live.memory_load_percent,
            &mut live.vram_used_mib,
            &mut live.shared_used_mib,
            &mut live.core_mhz,
            &mut live.memory_mhz,
            &mut live.temperature_c,
            &mut live.hotspot_c,
            &mut live.memory_temperature_c,
            &mut live.fan_rpm,
            &mut live.fan_percent,
            &mut live.power_w,
        ] {
            complete(slot, Metric::na(&missing));
        }
        live.link_current = self.link(pci::Link::Current);
        if !live.throttle.is_available() {
            live.throttle = Metric::na(t!("o driver da GPU não informa este dado"));
        }
    }
}

impl WindowsGpuProbe {
    fn link(&self, which: pci::Link) -> Metric<String> {
        let text = self.entry.link(which).and_then(|(speed, width)| pcie_link(speed, width));
        let reason = if self.integrated {
            t!("sem link PCIe físico (GPU integrada ao processador)")
        } else {
            t!("o Windows não informa o link PCIe desta GPU")
        };
        Metric::from_option(text, reason)
    }
}

fn identify(entry: &Entry) -> GpuInfo {
    let dev = &entry.device;
    let id = format!("{:04X}:{:04X}", dev.vendor, dev.device);
    let registry = |value: &str| {
        let key = entry.node.driver_key().ok_or_else(|| t!("nenhum driver carregado"))?;
        registry_text(&key, value).map_err(Text::from)
    };
    let from_registry = |value: &str| match registry(value) {
        Ok(text) => Metric::ok(text),
        Err(e) => Metric::na(e),
    };
    let missing = || t!("o Windows não informa este dado");
    let unknown = || Metric::na(t!("o driver da GPU não informa este dado"));
    let mut info = GpuInfo {
        name: entry.name.clone().unwrap_or_else(|| format!("GPU [{id}]")),
        vendor: match dev.vendor {
            INTEL => "Intel Corporation".to_owned(),
            NVIDIA => "NVIDIA Corporation".to_owned(),
            AMD => "Advanced Micro Devices, Inc.".to_owned(),
            other => registry("ProviderName").unwrap_or_else(|_| format!("0x{other:04X}")),
        },
        pci_address: dev.address.clone(),
        pci_id: id,
        subsystem_id: Metric::from_option(
            dev.subsystem_vendor.zip(dev.subsystem_device).map(|(v, s)| format!("{v:04X}:{s:04X}")),
            missing(),
        ),
        revision: Metric::from_option(dev.revision.map(|r| format!("{r:02X}")), missing()),
        drm_card: Metric::na(t!("o DRM só existe no Linux")),
        driver: Metric::from_option(dev.driver.clone(), t!("nenhum driver carregado")),
        driver_version: from_registry("DriverVersion"),
        driver_date: from_registry("DriverDate"),
        vbios: Metric::na(t!("este driver não publica a versão do VBIOS")),
        integrated: Metric::na(t!("o driver não informa se a GPU é integrada")),
        vram_total_mib: Metric::na(t!("este driver não informa a VRAM")),
        bars: Vec::new(),
        link_max: Metric::default(),
        max_core_mhz: Metric::na(t!("o driver da GPU não informa este dado")),
        power_limit_w: Metric::na(t!("o driver da GPU não informa este dado")),
        vulkan: Metric::na(t!("não verificado")),
        cuda: match dev.vendor {
            NVIDIA if in_system32("nvcuda.dll") => Metric::ok(t!("Disponível")),
            NVIDIA => Metric::na(t!("o driver da NVIDIA não instalou a nvcuda.dll")),
            _ => Metric::na(t!("não se aplica: CUDA é exclusivo da NVIDIA")),
        },
        rocm: match dev.vendor {
            AMD => Metric::na(t!("não verificado")),
            _ => Metric::na(t!("não se aplica: ROCm é da AMD")),
        },
        // O registro guarda o caminho da biblioteca que o driver desta GPU instalou.
        opencl: match registry("OpenCLDriverName") {
            Ok(path) => Metric::ok(path.rsplit('\\').next().unwrap_or(&path).to_owned()),
            Err(_) => Metric::na(t!("o driver desta GPU não registrou o OpenCL")),
        },
        cores: unknown(),
        memory_type: unknown(),
        bus_width_bits: Metric::na(t!("o driver da GPU não informa este dado")),
        bandwidth_gbs: Metric::na(t!("o driver da GPU não informa este dado")),
        ray_tracing: Metric::na(t!("depende do Vulkan, que não atende esta GPU")),
        mesh_shaders: Metric::na(t!("depende do Vulkan, que não atende esta GPU")),
        ..GpuInfo::default()
    };
    // O Windows não traz o pci.ids, de onde sai o chip da AMD e da NVIDIA.
    info.name_chip((dev.vendor, dev.device), dev.subsystem_vendor, None);
    info
}
