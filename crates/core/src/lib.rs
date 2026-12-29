//! O núcleo do Bira PC Monitor, sem nada de sistema operacional nem de UI.
//!
//! * [`Metric`] representa um valor ou o motivo de ele não existir. Não há dados simulados.
//! * [`Collector`] é a interface dos coletores periódicos e [`Source`] a de quem os cria.
//! * [`Monitor`] roda tudo em uma thread própria e publica [`Snapshot`]s por canal.

#[macro_use]
pub mod i18n;

pub mod bench;
pub mod board;
pub mod cpu;
pub mod cpu_names;
mod error;
pub mod format;
pub mod gpu;
pub mod gpu_bench;
pub mod gpu_names;
pub mod memory;
mod metric;
mod monitor;
pub mod pci;
pub mod report;
pub mod sensors;
pub mod smbios;
mod snapshot;
pub mod spd;

pub use error::{CollectError, Result};
pub use metric::Metric;
pub use monitor::{Command, Limits, Monitor, Source, collect_once, collect_once_with_limits};
pub use snapshot::{Collector, Live, Snapshot, StaticInfo};
