//! O que a interface usa: o [`bira_core`] e a plataforma do sistema em que foi compilado.
//!
//! [`Platform`] é a [`Source`] deste sistema: Linux ou Windows. No macOS ela ainda não existe.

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
pub use bira_platform_linux::{SysRoot, SysRoot as Platform};
#[cfg(target_os = "windows")]
pub use bira_platform_windows::Host as Platform;

/// Idioma do sistema, ou inglês se não for um dos suportados.
pub fn system_language() -> i18n::Language {
    // No Windows as variáveis de locale não costumam existir: vale o idioma de exibição.
    #[cfg(target_os = "windows")]
    return bira_platform_windows::ui_language()
        .and_then(|name| i18n::Language::parse(&name))
        .unwrap_or(i18n::Language::English);
    #[cfg(not(target_os = "windows"))]
    i18n::Language::from_system()
}
