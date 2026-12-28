use corez_core::Snapshot;
use eframe::egui::Ui;

use crate::widgets::{field_text, fields, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    let b = &s.info.board;
    section(ui, "Placa-mãe", |ui| {
        fields(ui, "board", |ui| {
            field_text(ui, "Fabricante", &b.vendor);
            field_text(ui, "Modelo", &b.model);
            field_text(ui, "Revisão", &b.revision);
            field_text(ui, "Chipset", &b.chipset);
            field_text(ui, "Host bridge", &b.host_bridge);
        });
    });
    section(ui, "BIOS / UEFI", |ui| {
        fields(ui, "bios", |ui| {
            field_text(ui, "Fabricante", &b.bios_vendor);
            field_text(ui, "Versão", &b.bios_version);
            field_text(ui, "Data", &b.bios_date);
            field_text(ui, "Release", &b.bios_release);
            field_text(ui, "Firmware do EC", &b.ec_release);
            field_text(ui, "Modo de boot", &b.boot_mode);
            field_text(ui, "Secure Boot", &b.secure_boot);
        });
    });
    section(ui, "Sistema", |ui| {
        fields(ui, "system", |ui| {
            field_text(ui, "Fabricante", &b.system_vendor);
            field_text(ui, "Produto", &b.system_name);
            field_text(ui, "Gabinete", &b.chassis);
            text(ui, "Kernel", &s.info.kernel);
        });
    });
}
