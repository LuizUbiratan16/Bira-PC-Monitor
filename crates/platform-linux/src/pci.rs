//! Enumeração PCI por sysfs e o `pci.ids` instalado.

use bira_core::{
    Result,
    pci::{PciDevice, PciIds},
};
use bira_hardware_hal::PciProvider;

use crate::{
    SysRoot,
    sysfs::{file_name, link_name, list, read, read_hex},
};

pub struct LinuxPci {
    pub root: SysRoot,
}

impl PciProvider for LinuxPci {
    fn devices(&mut self) -> Result<Vec<PciDevice>> {
        Ok(enumerate(&self.root))
    }
}

pub fn enumerate(root: &SysRoot) -> Vec<PciDevice> {
    list(&root.path("/sys/bus/pci/devices"))
        .into_iter()
        .filter_map(|path| {
            Some(PciDevice {
                address: file_name(&path),
                class: read_hex(&path.join("class")).ok()?,
                vendor: read_hex(&path.join("vendor")).ok()?,
                device: read_hex(&path.join("device")).ok()?,
                subsystem_vendor: read_hex(&path.join("subsystem_vendor")).ok(),
                subsystem_device: read_hex(&path.join("subsystem_device")).ok(),
                revision: read_hex(&path.join("revision")).ok(),
                driver: link_name(&path.join("driver")),
            })
        })
        .collect()
}

/// Vazia se o pacote `hwdata` não estiver instalado.
pub fn load_ids(root: &SysRoot) -> PciIds {
    ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"]
        .iter()
        .find_map(|p| read(&root.path(p)).ok())
        .map(|text| PciIds::parse(&text))
        .unwrap_or_default()
}
