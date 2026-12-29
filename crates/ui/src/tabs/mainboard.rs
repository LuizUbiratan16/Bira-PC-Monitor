use bira_pc_monitor_core::{
    Metric, Snapshot,
    board::{BoardDevice, DeviceKind},
    i18n::tr,
    t,
};
use eframe::egui::Ui;

use crate::widgets::{cards, field_text, fields, header, muted, text, title};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    let b = &s.info.board;
    let join = |parts: [&Metric<String>; 2]| {
        parts.into_iter().filter_map(|m| m.value.clone()).collect::<Vec<_>>().join(" ")
    };
    let name = [join([&b.system_vendor, &b.system_name]), join([&b.vendor, &b.model])]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_else(|| tr("Placa-mãe").into());
    let board = b.model.value.as_ref().map(|m| t!("placa {0}", m).to_string()).unwrap_or_default();
    header(ui, &name, &board, |_| {});
    cards(ui, "mainboard", 290.0, &[1.0; 3], |ui, i| match i {
        0 => {
            title(ui, tr("Placa-mãe"), "");
            fields(ui, |ui| {
                field_text(ui, tr("Fabricante"), &b.vendor);
                field_text(ui, tr("Modelo"), &b.model);
                field_text(ui, tr("Revisão"), &b.revision);
                field_text(ui, "Chipset", &b.chipset);
                field_text(ui, "Host bridge", &b.host_bridge);
            });
        }
        1 => {
            title(ui, "BIOS / UEFI", "");
            fields(ui, |ui| {
                field_text(ui, tr("Fabricante"), &b.bios_vendor);
                field_text(ui, tr("Versão"), &b.bios_version);
                field_text(ui, tr("Data"), &b.bios_date);
                field_text(ui, "Release", &b.bios_release);
                field_text(ui, tr("Firmware do EC"), &b.ec_release);
            });
        }
        _ => {
            title(ui, tr("Inicialização e sistema"), "");
            fields(ui, |ui| {
                field_text(ui, tr("Modo de boot"), &b.boot_mode);
                field_text(ui, "Secure Boot", &b.secure_boot);
                field_text(ui, "TPM", &b.tpm);
                field_text(ui, tr("Fabricante"), &b.system_vendor);
                field_text(ui, tr("Produto"), &b.system_name);
                field_text(ui, tr("Gabinete"), &b.chassis);
                text(ui, "Kernel", &s.info.kernel);
            });
        }
    });

    let network =
        |d: &&BoardDevice| matches!(d.kind, DeviceKind::WiFi | DeviceKind::Bluetooth | DeviceKind::Ethernet);
    let (network, others): (Vec<_>, Vec<_>) = b.devices.iter().partition(network);
    let firmware = !b.slots.is_empty() || !b.ports.is_empty();
    // Cartão sem conteúdo não aparece: o Linux só lê os slots como root.
    let shown: Vec<Card> = [
        (!network.is_empty()).then_some(Card::Devices(tr("Rede e Bluetooth"), network)),
        (!others.is_empty()).then_some(Card::Devices(tr("Áudio e controladores"), others)),
        firmware.then_some(Card::Firmware),
    ]
    .into_iter()
    .flatten()
    .collect();
    cards(ui, "mainboard-devices", 290.0, &vec![1.0; shown.len()], |ui, i| match &shown[i] {
        Card::Devices(name, list) => {
            title(ui, name, "");
            muted(ui, tr("Passe o mouse no nome para ver o driver"));
            fields(ui, |ui| devices(ui, list));
        }
        Card::Firmware => {
            title(ui, tr("Slots e portas"), "");
            muted(ui, tr("Segundo o firmware da placa"));
            fields(ui, |ui| {
                for slot in &b.slots {
                    text(ui, &slot.name, slot.summary());
                }
                if !b.ports.is_empty() {
                    text(ui, tr("Portas externas"), b.ports.join(", "));
                }
            });
        }
    });
}

enum Card<'a> {
    Devices(&'static str, Vec<&'a BoardDevice>),
    Firmware,
}

/// Uma linha por dispositivo e, abaixo, o padrão ou modelo quando o nome não o diz.
fn devices(ui: &mut Ui, list: &[&BoardDevice]) {
    let mut shown: Vec<(&BoardDevice, String, Vec<String>)> = Vec::new();
    for &d in list {
        let name = d.name.replace("(R)", "").replace("(TM)", "");
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let driver = [&d.driver, &d.driver_version].into_iter().filter_map(|m| m.value.clone());
        let driver = driver.collect::<Vec<_>>().join(" ");
        let mut about = format!("{} {}", d.bus, d.id);
        if !driver.is_empty() {
            about = format!("{about}, {}", t!("driver {0}", driver));
        }
        // Controladores iguais, como os dois xHCI da Intel, dividem a linha.
        match shown.iter_mut().find(|(x, n, _)| x.kind == d.kind && *n == name) {
            Some((_, _, abouts)) => abouts.push(about),
            None => shown.push((d, name, vec![about])),
        }
    }
    for (d, name, abouts) in shown {
        let label = match d.kind {
            DeviceKind::Usb => "USB".to_owned(),
            DeviceKind::Storage => tr("Armazenamento").to_owned(),
            DeviceKind::Ethernet if d.bus == "USB" => "Ethernet USB".to_owned(),
            kind => kind.label().to_string(),
        };
        let value = if abouts.len() > 1 { format!("{} × {name}", abouts.len()) } else { name };
        field_text(ui, &label, &Metric::noted(value, abouts.join("\n")));
        if let Some(detail) = &d.detail {
            let label = match d.kind {
                DeviceKind::Audio => "Codec",
                DeviceKind::Bluetooth => tr("Versão"),
                _ => tr("Padrão"),
            };
            text(ui, label, detail);
        }
    }
}
