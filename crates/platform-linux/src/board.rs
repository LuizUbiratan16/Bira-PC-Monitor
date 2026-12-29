//! Placa-mãe e firmware: `/sys/class/dmi/id`, variáveis EFI e o barramento PCI.

use bira_core::{
    CollectError, Metric, Result,
    board::{BoardDevice, BoardInfo, DeviceKind, chassis_name, filled},
    i18n::Text,
    pci::{PciDevice, PciIds},
    t,
};

use crate::{SysRoot, sysfs::read};

fn dmi(root: &SysRoot, field: &str) -> Metric<String> {
    match read(&root.path(&format!("/sys/class/dmi/id/{field}"))) {
        Ok(value) => filled(value, field),
        Err(e) => Metric::na(e),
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
        // Placas ARM sem SMBIOS, como a Raspberry Pi, se identificam pela árvore de dispositivos.
        system_name: dmi(root, "product_name").or(|| {
            match read(&root.path("/sys/firmware/devicetree/base/model")) {
                Ok(model) => Metric::noted(model, t!("lido da árvore de dispositivos (device tree)")),
                Err(_) => dmi(root, "product_name"),
            }
        }),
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
        tpm: Metric::from_option(
            read(&root.path("/sys/class/tpm/tpm0/tpm_version_major")).ok().map(|major| {
                match major.as_str() {
                    "1" => "TPM 1.2".to_owned(),
                    major => format!("TPM {major}.0"),
                }
            }),
            t!("nenhum TPM encontrado"),
        ),
        devices: onboard(root, devices, ids),
        // Só o SMBIOS os descreve, e a tabela é restrita ao root.
        slots: Vec::new(),
        ports: Vec::new(),
    }
}

/// O que está no barramento PCI. Bluetooth e adaptadores USB ainda não são listados no Linux.
fn onboard(root: &SysRoot, devices: &[PciDevice], ids: &PciIds) -> Vec<BoardDevice> {
    let mut found: Vec<BoardDevice> = devices
        .iter()
        .filter_map(|d| {
            let id = format!("{:04X}:{:04X}", d.vendor, d.device);
            let name = [ids.vendor(d.vendor), ids.device(d.vendor, d.device)];
            let name = name.into_iter().flatten().collect::<Vec<_>>().join(" ");
            Some(BoardDevice {
                kind: DeviceKind::from_pci_class(d.class)?,
                name: if name.is_empty() { id.clone() } else { name },
                detail: None,
                bus: "PCI",
                id,
                driver: Metric::from_option(d.driver.clone(), t!("nenhum driver carregado")),
                driver_version: match &d.driver {
                    Some(name) => match read(&root.path(&format!("/sys/module/{name}/version"))) {
                        Ok(version) => Metric::ok(version),
                        Err(_) => Metric::na(t!("driver que acompanha o kernel, sem versão própria")),
                    },
                    None => Metric::na(t!("nenhum driver carregado")),
                },
            })
        })
        .collect();
    found.sort_by_key(|d| d.kind);
    found
}
