use bira_pc_monitor_core::{Snapshot, i18n::tr};
use eframe::egui::Ui;

use crate::widgets::{field_text, fields, masonry, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    masonry(ui, "mainboard", 400.0, 3, |ui, card| match card {
        0 => board(ui, s),
        1 => firmware(ui, s),
        _ => system(ui, s),
    });
}

fn board(ui: &mut Ui, s: &Snapshot) {
    let b = &s.info.board;
    section(ui, tr("Placa-mãe"), |ui| {
        fields(ui, "board", |ui| {
            field_text(ui, tr("Fabricante"), &b.vendor);
            field_text(ui, tr("Modelo"), &b.model);
            field_text(ui, tr("Revisão"), &b.revision);
            field_text(ui, "Chipset", &b.chipset);
            field_text(ui, "Host bridge", &b.host_bridge);
        });
    });
}

fn firmware(ui: &mut Ui, s: &Snapshot) {
    let b = &s.info.board;
    section(ui, "BIOS / UEFI", |ui| {
        fields(ui, "bios", |ui| {
            field_text(ui, tr("Fabricante"), &b.bios_vendor);
            field_text(ui, tr("Versão"), &b.bios_version);
            field_text(ui, tr("Data"), &b.bios_date);
            field_text(ui, "Release", &b.bios_release);
            field_text(ui, tr("Firmware do EC"), &b.ec_release);
            field_text(ui, tr("Modo de boot"), &b.boot_mode);
            field_text(ui, "Secure Boot", &b.secure_boot);
        });
    });
}

fn system(ui: &mut Ui, s: &Snapshot) {
    let b = &s.info.board;
    section(ui, tr("Sistema"), |ui| {
        fields(ui, "system", |ui| {
            field_text(ui, tr("Fabricante"), &b.system_vendor);
            field_text(ui, tr("Produto"), &b.system_name);
            field_text(ui, tr("Gabinete"), &b.chassis);
            text(ui, "Kernel", &s.info.kernel);
        });
    });
}
