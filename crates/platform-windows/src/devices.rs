//! Rede, Bluetooth, áudio, USB, armazenamento e NPU, pelo gerenciador de configuração.

use bira_core::{
    Metric,
    board::{BoardDevice, DeviceKind, audio_codec, bluetooth_version},
    t,
};
use windows_sys::{Win32::Foundation::DEVPROPKEY, core::GUID};

use crate::{
    parse::hex_after,
    pci::{Entry, Node, present},
    win::{registry_dword, registry_text},
    wlan,
};

/// `*IfType` de uma interface 802.11 no registro do driver de rede.
const IF_TYPE_WIFI: u32 = 71;

/// Versão LMP do rádio. A Microsoft não documenta o nome, mas todo adaptador Bluetooth a tem.
const BLUETOOTH_LMP: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0xa92f26ca_eda7_4b1d_9db2_27b68aa5a2eb), pid: 4 };

pub fn onboard(pci: &[Entry]) -> Vec<BoardDevice> {
    let mut found = Vec::new();
    // Codecs de áudio: nos barramentos HD Audio, o dispositivo PCI é só o controlador.
    for id in ["HDAUDIO", "INTELAUDIO"].iter().flat_map(|e| present(e).unwrap_or_default()) {
        if !id.to_ascii_uppercase().contains(r"\FUNC_01&VEN_") {
            continue;
        }
        if let Some((node, ids)) = Node::locate(&id).zip(hex_after(&id, "VEN_").zip(hex_after(&id, "DEV_"))) {
            found.push(describe(DeviceKind::Audio, node, "PCI", ids));
        }
    }
    let has_codec = !found.is_empty();
    for entry in pci {
        let Some(kind) = DeviceKind::from_pci_class(entry.device.class) else { continue };
        if kind == DeviceKind::Audio && has_codec && entry.node.class().as_deref() != Some("MEDIA") {
            continue;
        }
        found.push(describe(kind, entry.node, "PCI", (entry.device.vendor, entry.device.device)));
    }
    for id in present("USB").unwrap_or_default() {
        let Some(node) = Node::locate(&id) else { continue };
        let kind = match node.class().as_deref() {
            Some("Net") => DeviceKind::Ethernet,
            Some("Bluetooth") => DeviceKind::Bluetooth,
            _ => continue,
        };
        if let Some(ids) = hex_after(&id, "VID_").zip(hex_after(&id, "PID_")) {
            found.push(describe(kind, node, "USB", ids));
        }
    }
    found.sort_by_key(|d| d.kind);
    found
}

fn describe(kind: DeviceKind, node: Node, bus: &'static str, (vendor, device): (u32, u32)) -> BoardDevice {
    let key = node.driver_key();
    let id = format!("{vendor:04X}:{device:04X}");
    let mut kind = kind;
    if matches!(kind, DeviceKind::Ethernet | DeviceKind::WiFi)
        && let Some(if_type) = key.as_deref().and_then(|k| registry_dword(k, "*IfType").ok())
    {
        kind = if if_type == IF_TYPE_WIFI { DeviceKind::WiFi } else { DeviceKind::Ethernet };
    }
    let detail = match kind {
        DeviceKind::WiFi => key
            .as_deref()
            .and_then(|k| registry_text(k, "NetCfgInstanceId").ok())
            .and_then(|guid| wlan::standard(&guid))
            .map(str::to_owned),
        DeviceKind::Bluetooth => node
            .number(&BLUETOOTH_LMP)
            .and_then(|lmp| bluetooth_version(u8::try_from(lmp).ok()?))
            .map(|version| format!("Bluetooth {version}")),
        DeviceKind::Audio => audio_codec(vendor, device),
        _ => None,
    };
    BoardDevice {
        kind,
        name: node.friendly_name().unwrap_or_else(|| id.clone()),
        detail,
        bus,
        id,
        driver: Metric::from_option(node.service(), t!("nenhum driver carregado")),
        driver_version: match key {
            Some(key) => registry_text(&key, "DriverVersion").into(),
            None => Metric::na(t!("nenhum driver carregado")),
        },
    }
}

/// Para firmwares que não descrevem o TPM no SMBIOS.
pub fn tpm() -> Option<String> {
    let ids = present("ACPI").ok()?;
    ids.iter()
        .filter_map(|id| Node::locate(id))
        .find(|node| node.class().as_deref() == Some("SecurityDevices"))?
        .name()
}
