//! Modelos das GPUs. A coleta fica em cada plataforma e em `bira-gpu-common`.

use serde::Serialize;

use crate::{Metric, i18n::Text, pci::Bar};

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
