//! Placa-mãe e firmware: `/sys/class/dmi/id`, variáveis EFI e o barramento PCI.

use std::path::PathBuf;

use bira_core::{
    CollectError, Metric, Result,
    board::{BoardDevice, BoardInfo, DeviceKind, chassis_name, filled},
    i18n::Text,
    pci::{PciDevice, PciIds},
    t,
};

use crate::{
    SysRoot,
    sysfs::{file_name, link_name, list, read},
};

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

/// O que está no barramento PCI, mais os rádios Bluetooth e adaptadores de rede USB.
fn onboard(root: &SysRoot, devices: &[PciDevice], ids: &PciIds) -> Vec<BoardDevice> {
    let codecs = codecs(root);
    let mut found: Vec<BoardDevice> = devices
        .iter()
        .filter_map(|d| {
            let kind = DeviceKind::from_pci_class(d.class)?;
            let id = format!("{:04X}:{:04X}", d.vendor, d.device);
            let name = [ids.vendor(d.vendor), ids.device(d.vendor, d.device)];
            let name = name.into_iter().flatten().collect::<Vec<_>>().join(" ");
            let codec = (kind == DeviceKind::Audio)
                // Com o driver SOF a placa de som é um dispositivo abaixo do PCI, não o próprio.
                .then(|| codecs.iter().filter(|(path, _)| path.iter().any(|p| p == d.address.as_str())))
                .map(|list| list.map(|(_, codec)| codec.as_str()).collect::<Vec<_>>().join(", "));
            Some(BoardDevice {
                kind,
                name: if name.is_empty() { id.clone() } else { name },
                detail: codec.filter(|c| !c.is_empty()),
                bus: "PCI",
                id,
                driver: driver(d.driver.clone()),
                driver_version: driver_version(root, d.driver.as_deref()),
            })
        })
        .collect();
    found.extend(usb(root));
    found.sort_by_key(|d| d.kind);
    found
}

fn driver(name: Option<String>) -> Metric<String> {
    Metric::from_option(name, t!("nenhum driver carregado"))
}

fn driver_version(root: &SysRoot, driver: Option<&str>) -> Metric<String> {
    let Some(name) = driver else { return Metric::na(t!("nenhum driver carregado")) };
    match read(&root.path(&format!("/sys/module/{name}/version"))) {
        Ok(version) => Metric::ok(version),
        Err(_) => Metric::na(t!("driver que acompanha o kernel, sem versão própria")),
    }
}

/// Codecs de áudio com o caminho da placa de som no sysfs. Os de HDMI são das GPUs e ficam de fora.
fn codecs(root: &SysRoot) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for card in list(&root.path("/proc/asound")) {
        let Some(number) = file_name(&card).strip_prefix("card").map(str::to_owned) else { continue };
        let device = root.path(&format!("/sys/class/sound/card{number}/device"));
        let Ok(device) = std::fs::canonicalize(device) else { continue };
        for file in list(&card).iter().filter(|f| file_name(f).starts_with("codec#")) {
            let Ok(text) = read(file) else { continue };
            let name = text.lines().find_map(|line| line.strip_prefix("Codec: "));
            if let Some(name) = name.filter(|n| !n.contains("HDMI")) {
                found.push((device.clone(), name.trim().to_owned()));
            }
        }
    }
    found
}

/// Adaptadores USB, achados pelas interfaces de rede e Bluetooth que eles criam.
fn usb(root: &SysRoot) -> Vec<BoardDevice> {
    let interfaces = |class: &str| list(&root.path(&format!("/sys/class/{class}")));
    let network = interfaces("net").into_iter().map(|path| {
        let wireless = path.join("wireless").exists() || path.join("phy80211").exists();
        (path, if wireless { DeviceKind::WiFi } else { DeviceKind::Ethernet })
    });
    let bluetooth = interfaces("bluetooth").into_iter().map(|path| (path, DeviceKind::Bluetooth));
    let mut seen = Vec::new();
    network
        .chain(bluetooth)
        .filter_map(|(path, kind)| {
            // `device` aponta para a interface USB; o dispositivo é o diretório acima dela.
            let interface = std::fs::canonicalize(path.join("device")).ok()?;
            let device = interface.parent()?;
            let vendor = read(&device.join("idVendor")).ok()?;
            let product = read(&device.join("idProduct")).ok()?;
            if seen.contains(&(device.to_path_buf(), kind)) {
                return None;
            }
            seen.push((device.to_path_buf(), kind));
            let id = format!("{vendor}:{product}").to_uppercase();
            let text = |file: &str| read(&device.join(file)).unwrap_or_default();
            let (maker, mut name) = (text("manufacturer"), text("product"));
            if !name.starts_with(&maker) {
                name = format!("{maker} {name}");
            }
            let name = name.trim();
            let module = link_name(&interface.join("driver"));
            Some(BoardDevice {
                kind,
                name: if name.is_empty() { id.clone() } else { name.to_owned() },
                detail: None,
                bus: "USB",
                id,
                driver_version: driver_version(root, module.as_deref()),
                driver: driver(module),
            })
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, os::unix::fs::symlink, path::Path};

    use super::*;

    fn file(root: &Path, path: &str, content: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn link(root: &Path, path: &str, target: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(root.join(target), path).unwrap();
    }

    #[test]
    fn usb_adapters_and_audio_codec() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        for (name, vendor, product, label) in
            [("1-2", "0bda", "8153", "USB 10/100/1000 LAN"), ("1-10", "8087", "0033", "")]
        {
            let device = format!("sys/devices/usb1/{name}");
            file(t, &format!("{device}/idVendor"), vendor);
            file(t, &format!("{device}/idProduct"), product);
            if !label.is_empty() {
                file(t, &format!("{device}/manufacturer"), "Realtek");
                file(t, &format!("{device}/product"), label);
            }
            fs::create_dir_all(t.join(format!("{device}/{name}:1.0"))).unwrap();
        }
        link(t, "sys/class/net/enx0/device", "sys/devices/usb1/1-2/1-2:1.0");
        link(t, "sys/class/bluetooth/hci0/device", "sys/devices/usb1/1-10/1-10:1.0");
        // Interface virtual, sem dispositivo.
        fs::create_dir_all(t.join("sys/class/net/docker0")).unwrap();
        file(t, "proc/asound/card0/codec#0", "Codec: Realtek ALC236\nVendor Id: 0x10ec0236\n");
        file(t, "proc/asound/card0/codec#2", "Codec: Intel Meteorlake HDMI\n");
        let card = "sys/devices/pci0000:00/0000:00:1f.3";
        let sof = format!("{card}/skl_hda_dsp_generic");
        fs::create_dir_all(t.join(&sof)).unwrap();
        link(t, "sys/class/sound/card0/device", card);

        let audio = PciDevice {
            address: "0000:00:1f.3".into(),
            class: 0x04_03_00,
            vendor: 0x8086,
            device: 0x7e28,
            subsystem_vendor: None,
            subsystem_device: None,
            revision: None,
            driver: Some("snd_hda_intel".into()),
        };
        let audio = [audio];
        let found = onboard(&SysRoot::isolated(t), &audio, &PciIds::default());
        let summary: Vec<_> = found
            .iter()
            .map(|d| (d.kind, d.bus, d.id.as_str(), d.name.as_str(), d.detail.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [
                (DeviceKind::Bluetooth, "USB", "8087:0033", "8087:0033", None),
                (DeviceKind::Ethernet, "USB", "0BDA:8153", "Realtek USB 10/100/1000 LAN", None),
                (DeviceKind::Audio, "PCI", "8086:7E28", "8086:7E28", Some("Realtek ALC236")),
            ]
        );

        fs::remove_file(t.join("sys/class/sound/card0/device")).unwrap();
        link(t, "sys/class/sound/card0/device", &sof);
        assert_eq!(onboard(&SysRoot::isolated(t), &audio, &PciIds::default()), found);
    }
}
