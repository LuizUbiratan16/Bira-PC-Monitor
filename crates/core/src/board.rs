use serde::Serialize;

use crate::{
    CollectError, Metric, Result, SysRoot,
    i18n::Text,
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
    pub boot_mode: Metric<Text>,
    pub secure_boot: Metric<Text>,
    pub chassis: Metric<Text>,
    pub host_bridge: Metric<String>,
    pub chipset: Metric<String>,
}

fn dmi(root: &SysRoot, field: &str) -> Metric<String> {
    let result = read(&root.path(&format!("/sys/class/dmi/id/{field}"))).and_then(|v| {
        // Textos que fabricantes deixam sem preencher.
        const PLACEHOLDERS: [&str; 5] =
            ["", "To be filled by O.E.M.", "Default string", "System Product Name", "Not Specified"];
        if PLACEHOLDERS.contains(&v.as_str()) {
            Err(CollectError::Unsupported(t!("o fabricante não preencheu {0} no SMBIOS", field.to_owned())))
        } else {
            Ok(v)
        }
    });
    result.into()
}

fn chassis_name(code: &str) -> Text {
    match code {
        "3" => t!("Desktop"),
        "4" => t!("Desktop baixo perfil"),
        "6" => t!("Mini torre"),
        "7" => t!("Torre"),
        "8" => t!("Portátil"),
        "9" => Text::raw("Laptop"),
        "10" => t!("Notebook"),
        "13" => t!("All-in-one"),
        "14" => t!("Sub-notebook"),
        "17" => t!("Servidor"),
        "23" => Text::raw("Rack"),
        "30" => t!("Tablet"),
        "31" => t!("Conversível"),
        "32" => t!("Destacável"),
        "35" => t!("Mini PC"),
        _ => t!("Tipo SMBIOS {0}", code.to_owned()),
    }
}

fn secure_boot(root: &SysRoot) -> Metric<Text> {
    let path = root.path("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    let result: Result<Text> = match std::fs::read(&path) {
        // Quatro bytes de atributos seguidos do valor.
        Ok(b) if b.len() == 5 => Ok(if b[4] == 1 { t!("Ativado") } else { t!("Desativado") }),
        Ok(_) => Err(CollectError::parse(path.display().to_string(), t!("tamanho diferente de 5 bytes"))),
        Err(e) => Err(CollectError::io(&path, &e)),
    };
    result.into()
}

pub fn read_info(root: &SysRoot, devices: &[PciDevice], ids: &PciIds) -> BoardInfo {
    let bridge = |class: u32, reason: Text| {
        let dev = devices.iter().find(|d| d.class >> 8 == class);
        Metric::from_option(
            dev.map(|d| {
                let vendor = ids.vendor(d.vendor).unwrap_or_default();
                let name = ids.device(d.vendor, d.device).map_or_else(
                    || format!("[{:04x}:{:04x}]", d.vendor, d.device),
                    |n| format!("{n} [{:04x}:{:04x}]", d.vendor, d.device),
                );
                format!("{vendor} {name}").trim().to_owned()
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
        boot_mode: Metric::ok(if efi { Text::raw("UEFI") } else { t!("BIOS legado") }),
        secure_boot: if efi { secure_boot(root) } else { Metric::na(t!("só existe em boot UEFI")) },
        chassis: dmi(root, "chassis_type").map(|c| chassis_name(&c)),
        host_bridge: bridge(0x0600, t!("nenhuma host bridge no barramento PCI")),
        chipset: bridge(0x0601, t!("nenhuma ponte ISA/LPC/eSPI no barramento PCI")),
    }
}
