//! Coleta de hardware no Linux, por `/proc` e `/sys`, sem exigir root.

pub mod board;
pub mod cpu;
pub mod gpu;
pub mod memory;
pub mod parse;
pub mod pci;
pub mod sensors;
pub mod spd;
pub mod sysfs;

use std::sync::Arc;

use bira_core::{Collector, Result, Source, StaticInfo, smbios};
use bira_hardware_hal::{Backend, FirmwareProvider};

pub use sysfs::SysRoot;

struct LinuxFirmware {
    root: SysRoot,
    ids: Arc<bira_core::pci::PciIds>,
}

impl FirmwareProvider for LinuxFirmware {
    fn smbios_table(&mut self) -> Result<Vec<u8>> {
        let path = self.root.path(smbios::TABLE_PATH);
        std::fs::read(&path).map_err(|e| bira_core::CollectError::io(&path, &e))
    }

    fn board(&mut self, devices: &[bira_core::pci::PciDevice]) -> bira_core::board::BoardInfo {
        board::read_info(&self.root, devices, &self.ids)
    }
}

/// Os providers do Linux sobre uma raiz.
pub fn backend(root: SysRoot) -> Backend {
    let ids = Arc::new(pci::load_ids(&root));
    Backend {
        system: cpu::kernel_release(&root),
        cpu: Box::new(cpu::CpuCollector::new(root.clone())),
        memory: Box::new(memory::LinuxMemory { root: root.clone() }),
        firmware: Box::new(LinuxFirmware { root: root.clone(), ids: ids.clone() }),
        pci: Box::new(pci::LinuxPci { root: root.clone() }),
        gpu: Box::new(gpu::LinuxGpu { root: root.clone(), ids }),
        sensors: vec![
            Box::new(sensors::HwmonCollector::new(root.clone())),
            Box::new(sensors::RaplCollector::new(&root)),
        ],
    }
}

impl Source for SysRoot {
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
        backend(self).open()
    }
}
