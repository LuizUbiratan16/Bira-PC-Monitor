use bira_pc_monitor_core::{Metric, Snapshot, i18n::tr, t};
use eframe::egui::Ui;

use crate::widgets::{cards, field_text, fields, header, text, title};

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
                field_text(ui, tr("Fabricante"), &b.system_vendor);
                field_text(ui, tr("Produto"), &b.system_name);
                field_text(ui, tr("Gabinete"), &b.chassis);
                text(ui, "Kernel", &s.info.kernel);
            });
        }
    });
}
