use bira_pc_monitor_core::{Snapshot, i18n::tr};
use eframe::egui::Ui;

use crate::widgets::{field_text, fields, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot) {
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
    section(ui, tr("Sistema"), |ui| {
        fields(ui, "system", |ui| {
            field_text(ui, tr("Fabricante"), &b.system_vendor);
            field_text(ui, tr("Produto"), &b.system_name);
            field_text(ui, tr("Gabinete"), &b.chassis);
            text(ui, "Kernel", &s.info.kernel);
        });
    });
}
