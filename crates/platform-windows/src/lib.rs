//! Coleta de hardware no Windows por APIs nativas, sem administrador, sem WMI e sem processos externos,
//! exceto o `nvidia-smi` quando a NVML não carrega.
//!
//! Só o [`parse`] existe nos outros sistemas, para que os testes dele rodem em qualquer lugar.

pub mod parse;

#[cfg(windows)]
mod board;
#[cfg(windows)]
mod cpu;
#[cfg(windows)]
mod cpuid;
#[cfg(windows)]
mod devices;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod igcl;
#[cfg(windows)]
mod kmt;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod pci;
#[cfg(windows)]
mod pdh;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod wlan;

#[cfg(windows)]
pub use host::{Host, backend};
#[cfg(windows)]
pub use win::ui_language;

#[cfg(windows)]
mod host {
    use bira_core::{Collector, Result, Source, StaticInfo};
    use bira_hardware_hal::Backend;

    use crate::{board, cpu, gpu, memory, pci, win};

    /// A máquina em que o programa roda.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Host(());

    pub fn backend() -> Backend {
        Backend {
            system: win::version(),
            cpu: Box::new(cpu::WindowsCpu::default()),
            memory: Box::new(memory::WindowsMemory),
            firmware: Box::new(board::WindowsFirmware),
            pci: Box::new(pci::WindowsPci),
            gpu: Box::new(gpu::WindowsGpu),
            // Fora da GPU, temperatura, tensão e ventoinhas exigem um driver de kernel no Windows.
            sensors: Vec::new(),
        }
    }

    impl Source for Host {
        fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
            backend().open()
        }
    }
}
