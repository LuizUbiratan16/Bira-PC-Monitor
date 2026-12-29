//! Modelos das GPUs. A coleta fica em cada plataforma e em `bira-gpu-common`.

use serde::Serialize;

use crate::{Metric, gpu_names, i18n::Text, memory::MemoryInfo, pci::Bar};

#[derive(Debug, Clone, Default, Serialize)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub pci_address: String,
    pub pci_id: String,
    pub codename: Metric<String>,
    pub architecture: Metric<String>,
    pub lithography: Metric<String>,
    /// Marca da placa ou do computador.
    pub board_maker: Metric<String>,
    pub subsystem_id: Metric<String>,
    pub revision: Metric<String>,
    pub drm_card: Metric<String>,
    pub driver: Metric<String>,
    pub driver_version: Metric<String>,
    pub driver_date: Metric<String>,
    pub vbios: Metric<String>,
    pub integrated: Metric<bool>,
    /// Unidades de execução, com o nome que o fabricante usa: `48 EUs`, `3584 CUDA`.
    pub cores: Metric<String>,
    pub vram_total_mib: Metric<f64>,
    pub memory_type: Metric<String>,
    pub bus_width_bits: Metric<u32>,
    pub bandwidth_gbs: Metric<f64>,
    pub resizable_bar: Metric<bool>,
    pub bars: Vec<Bar>,
    pub link_max: Metric<String>,
    pub max_core_mhz: Metric<f64>,
    pub power_limit_w: Metric<f64>,
    pub vulkan: Metric<String>,
    pub ray_tracing: Metric<bool>,
    pub mesh_shaders: Metric<bool>,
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
    /// O que está segurando o clock, como o limite de potência.
    pub throttle: Metric<Text>,
}

impl GpuInfo {
    /// Chip e marca da placa, a partir dos IDs PCI. `pci_name` é o nome do chip no `pci.ids`.
    pub fn name_chip(&mut self, ids: (u32, u32), subsystem_vendor: Option<u32>, pci_name: Option<&str>) {
        let chip = gpu_names::lookup(ids.0, ids.1, pci_name);
        let unknown = t!("esta GPU não está na tabela de chips do Bira PC Monitor");
        let (codename, architecture, lithography) = match chip {
            Some((a, b, c)) => (Some(a), Some(b), Some(c)),
            None => (None, None, None),
        };
        self.codename = Metric::from_option(codename, &unknown);
        self.architecture = Metric::from_option(architecture, &unknown);
        self.lithography = Metric::from_option(lithography, unknown);
        self.board_maker = Metric::from_option(
            subsystem_vendor.and_then(gpu_names::board_maker).map(str::to_owned),
            t!("o fabricante da placa não está na tabela do Bira PC Monitor"),
        );
    }

    /// Completa o que depende da memória do sistema e do que os drivers já preencheram.
    pub fn complete(&mut self, memory: &MemoryInfo) {
        if self.integrated.value == Some(true) {
            let from_ram = |note: &Option<Text>| note.clone().or_else(|| Some(t!("é a RAM do sistema")));
            self.memory_type = memory.kind.clone();
            self.memory_type.note = from_ram(&memory.kind.note);
            self.bus_width_bits = memory.bus_width_bits.clone();
            self.bus_width_bits.note = from_ram(&memory.bus_width_bits.note);
            self.bandwidth_gbs = memory.bandwidth_gbs.clone();
            self.bandwidth_gbs.note = from_ram(&memory.bandwidth_gbs.note);
            self.resizable_bar = Metric::na(t!("não se aplica a uma GPU integrada"));
            return;
        }
        // Sem Resizable BAR a CPU só alcança uma janela da VRAM, em geral de 256 MiB.
        let largest = self.bars.iter().map(|b| b.size as f64 / 1_048_576.0).reduce(f64::max);
        self.resizable_bar = match (largest, self.vram_total_mib.value) {
            (Some(bar), Some(vram)) if vram > 0.0 => {
                Metric::noted(bar >= vram * 0.9, t!("compara a maior janela PCI com a VRAM"))
            }
            _ => Metric::na(t!("depende do tamanho das janelas PCI e da VRAM, que não foram informados")),
        };
    }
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
            throttle: Metric::na(&reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{memory, smbios, spd::SpdReport};

    #[test]
    fn resizable_bar_compares_the_window_with_the_vram() {
        let memory = memory::build_info(Metric::ok(1), &SpdReport::default(), smbios::parse(&[]));
        let bar = |mib: u64| vec![Bar { index: 0, size: mib << 20, prefetchable: true }];
        let resizable = |bars, vram| {
            let mut g =
                GpuInfo { bars, vram_total_mib: vram, integrated: Metric::ok(false), ..GpuInfo::default() };
            g.complete(&memory);
            g.resizable_bar.value
        };
        assert_eq!(resizable(bar(256), Metric::ok(8192.0)), Some(false));
        assert_eq!(resizable(bar(8192), Metric::ok(8176.0)), Some(true));
        assert_eq!(resizable(Vec::new(), Metric::ok(8192.0)), None);
        assert_eq!(resizable(bar(256), Metric::default()), None);
    }
}
