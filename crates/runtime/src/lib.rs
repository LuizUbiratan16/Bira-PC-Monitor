//! O que a interface usa: o [`bira_core`] e a plataforma do sistema em que foi compilado.
//!
//! Por enquanto só existe a do Linux. Nos outros sistemas não há [`Source`] pronta nem `SysRoot`.

pub use bira_core::{
    CollectError, Collector, Command, Limits, Live, Metric, Monitor, Result, Snapshot, Source, StaticInfo,
    bench, board, collect_once, collect_once_with_limits, cpu, format, i18n, memory, pci, report, sensors,
    smbios, spd, t,
};
pub use bira_hardware_hal as hal;

pub mod gpu {
    pub use bira_core::gpu::*;
    pub use bira_hardware_hal::GpuProbe;
}

#[cfg(target_os = "linux")]
pub use bira_platform_linux::SysRoot;
