//! Backend do Bira PC Monitor: coleta de hardware no Linux sem nenhuma dependência de UI.
//!
//! * [`Metric`] representa um valor ou o motivo de ele não existir. Não há dados simulados.
//! * [`Collector`] é a interface dos coletores periódicos e [`gpu::GpuProbe`] a dos backends de GPU.
//! * [`Monitor`] roda tudo em uma thread própria e publica [`Snapshot`]s por canal.

#[macro_use]
pub mod i18n;

pub mod bench;
pub mod board;
pub mod cpu;
mod cpu_names;
mod error;
pub mod format;
pub mod gpu;
mod linux;
pub mod memory;
mod metric;
mod monitor;
pub mod pci;
pub mod report;
pub mod sensors;
pub mod smbios;
mod snapshot;
pub mod spd;
mod sysfs;

pub use error::{CollectError, Result};
pub use metric::Metric;
pub use monitor::{Command, Monitor, Source, collect_once};
pub use snapshot::{Collector, Live, Snapshot, StaticInfo};
pub use sysfs::SysRoot;
