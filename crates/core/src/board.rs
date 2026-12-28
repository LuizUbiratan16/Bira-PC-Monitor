use serde::Serialize;

use crate::{
    CollectError, Metric, Result, SysRoot,
    pci::{PciDevice, PciIds},
    sysfs::read,
};

/// Placa-mãe e firmware. Números de série e UUID ficam de fora de propósito.
#[derive(Debug, Clone, Serialize)]
pub struct BoardInfo {
    pub system_vendor: Metric<String>,
    pub system_name: Metric<String>,
    pub vendor: Metric<String>,
    pub model: Metric<String>,
    pub revision: Metric<String>,
    pub bios_vendor: Metric<String>,
    pub bios_version: Metric<String>,
    pub bios_date: Metric<String>,
    pub bios_release: Metric<String>,
    pub ec_release: Metric<String>,
    pub boot_mode: Metric<String>,
    pub secure_boot: Metric<String>,
    pub chassis: Metric<String>,
    pub host_bridge: Metric<String>,
    pub chipset: Metric<String>,
}

fn dmi(root: &SysRoot, field: &str) -> Metric<String> {
    let result = read(&root.path(&format!("/sys/class/dmi/id/{field}"))).and_then(|v| {
        // Textos que fabricantes deixam sem preencher.
        const PLACEHOLDERS: [&str; 5] =
            ["", "To be filled by O.E.M.", "Default string", "System Product Name", "Not Specified"];
        if PLACEHOLDERS.contains(&v.as_str()) {
            Err(CollectError::Unsupported(format!("o fabricante não preencheu {field} no SMBIOS")))
        } else {
            Ok(v)
        }
    });
    result.into()
}

fn chassis_name(code: &str) -> String {
    let name = match code {
        "3" => "Desktop",
        "4" => "Desktop baixo perfil",
        "6" => "Mini torre",
        "7" => "Torre",
        "8" => "Portátil",
        "9" => "Laptop",
        "10" => "Notebook",
        "13" => "All-in-one",
        "14" => "Sub-notebook",
        "17" => "Servidor",
        "23" => "Rack",
        "30" => "Tablet",
        "31" => "Conversível",
        "32" => "Destacável",
        "35" => "Mini PC",
        _ => return format!("Tipo SMBIOS {code}"),
    };
    name.to_owned()
}

fn secure_boot(root: &SysRoot) -> Metric<String> {
    let path = root.path("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    let result: Result<String> = match std::fs::read(&path) {
        // Quatro bytes de atributos seguidos do valor.
        Ok(b) if b.len() == 5 => Ok(if b[4] == 1 { "Ativado" } else { "Desativado" }.to_owned()),
        Ok(_) => Err(CollectError::parse(path.display().to_string(), "tamanho diferente de 5 bytes")),
        Err(e) => Err(CollectError::io(&path, &e)),
    };
    result.into()
}

pub fn read_info(root: &SysRoot, devices: &[PciDevice], ids: &PciIds) -> BoardInfo {
    let bridge = |class: u32, reason: &str| {
        let dev = devices.iter().find(|d| d.class >> 8 == class);
        Metric::from_option(
            dev.map(|d| {
                let vendor = ids.vendor(d.vendor).unwrap_or("Vendor desconhecido");
                let name = ids.device(d.vendor, d.device).map_or_else(
                    || format!("[{:04x}:{:04x}]", d.vendor, d.device),
                    |n| format!("{n} [{:04x}:{:04x}]", d.vendor, d.device),
                );
                format!("{vendor} {name}")
            }),
            reason,
        )
    };
    let efi = root.path("/sys/firmware/efi").exists();
    BoardInfo {
        system_vendor: dmi(root, "sys_vendor"),
        system_name: dmi(root, "product_name"),
        vendor: dmi(root, "board_vendor"),
        model: dmi(root, "board_name"),
        revision: dmi(root, "board_version"),
        bios_vendor: dmi(root, "bios_vendor"),
        bios_version: dmi(root, "bios_version"),
        bios_date: dmi(root, "bios_date"),
        bios_release: dmi(root, "bios_release"),
        ec_release: dmi(root, "ec_firmware_release"),
        boot_mode: Metric::ok(if efi { "UEFI" } else { "BIOS legado" }.to_owned()),
        secure_boot: if efi { secure_boot(root) } else { Metric::na("só existe em boot UEFI") },
        chassis: dmi(root, "chassis_type").map(|c| chassis_name(&c)),
        host_bridge: bridge(0x0600, "nenhuma host bridge no barramento PCI"),
        chipset: bridge(0x0601, "nenhuma ponte ISA/LPC/eSPI no barramento PCI"),
    }
}
