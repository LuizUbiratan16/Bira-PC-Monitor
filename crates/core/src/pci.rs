//! Enumeração PCI por sysfs e nomes pelo `pci.ids` do sistema.

use std::{collections::HashMap, path::PathBuf};

use serde::Serialize;

use crate::{
    SysRoot,
    sysfs::{file_name, link_name, list, read, read_hex},
};

#[derive(Debug, Clone)]
pub struct PciDevice {
    pub path: PathBuf,
    /// Endereço no formato `0000:00:02.0`.
    pub address: String,
    pub class: u32,
    pub vendor: u32,
    pub device: u32,
    pub subsystem_vendor: Option<u32>,
    pub subsystem_device: Option<u32>,
    pub revision: Option<u32>,
    pub driver: Option<String>,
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
                path,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bar {
    pub index: usize,
    pub size: u64,
    pub prefetchable: bool,
}

/// Lê as seis primeiras linhas de `resource` (`início fim flags`).
pub fn parse_bars(text: &str) -> Vec<Bar> {
    const IO: u64 = 0x100;
    const PREFETCH: u64 = 0x2000;
    text.lines()
        .take(6)
        .enumerate()
        .filter_map(|(index, line)| {
            let mut n = line.split_whitespace().map(|h| u64::from_str_radix(h.trim_start_matches("0x"), 16));
            let (start, end, flags) = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
            (end > start && flags & IO == 0).then(|| Bar {
                index,
                size: end - start + 1,
                prefetchable: flags & PREFETCH != 0,
            })
        })
        .collect()
}

/// Base de nomes PCI. Vazia se o pacote `hwdata` não estiver instalado.
#[derive(Debug, Default)]
pub struct PciIds {
    vendors: HashMap<u32, String>,
    devices: HashMap<(u32, u32), String>,
}

impl PciIds {
    pub fn load(root: &SysRoot) -> Self {
        ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"]
            .iter()
            .find_map(|p| read(&root.path(p)).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut ids = Self::default();
        let mut vendor = None;
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') || line.starts_with("\t\t") {
                continue;
            }
            if line.starts_with("C ") {
                break; // Começa a lista de classes.
            }
            let (is_device, entry) = match line.strip_prefix('\t') {
                Some(rest) => (true, rest),
                None => (false, line),
            };
            let Some((id, name)) = entry.split_once("  ") else { continue };
            let Ok(id) = u32::from_str_radix(id, 16) else { continue };
            if !is_device {
                vendor = Some(id);
                ids.vendors.insert(id, name.to_owned());
            } else if let Some(v) = vendor {
                ids.devices.insert((v, id), name.to_owned());
            }
        }
        ids
    }

    pub fn vendor(&self, id: u32) -> Option<&str> {
        self.vendors.get(&id).map(String::as_str)
    }

    pub fn device(&self, vendor: u32, device: u32) -> Option<&str> {
        self.devices.get(&(vendor, device)).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_ids() {
        let ids = PciIds::parse(
            "# comentário\n1002  AMD\n\t73bf  Navi 21\n\t\t1002 0e3a  RX 6900 XT\n8086  Intel\n\t9a78  Tiger Lake-LP GT2\nC 03  Display\n\t00  VGA\n",
        );
        assert_eq!(ids.vendor(0x8086), Some("Intel"));
        assert_eq!(ids.device(0x8086, 0x9a78), Some("Tiger Lake-LP GT2"));
        assert_eq!(ids.device(0x1002, 0x73bf), Some("Navi 21"));
        assert_eq!(ids.device(0x1002, 0x0e3a), None);
    }

    #[test]
    fn bars_from_real_resource() {
        let bars = parse_bars(include_str!("../tests/fixtures/resource-tgl-igpu.txt"));
        // A BAR4 é de I/O e fica de fora.
        assert_eq!(
            bars,
            [
                Bar { index: 0, size: 16 << 20, prefetchable: false },
                Bar { index: 2, size: 256 << 20, prefetchable: true },
            ]
        );
    }
}
