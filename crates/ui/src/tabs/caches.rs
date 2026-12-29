use bira_pc_monitor_core::{
    Snapshot,
    cpu::CacheKind,
    i18n::{number, tr},
    t,
};
use eframe::egui::Ui;

use crate::widgets::{field, fields, masonry, pair, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    let caches = &s.info.cpu.caches;
    if caches.is_empty() {
        ui.label(if cfg!(windows) {
            tr("O Windows não informou a topologia de cache desta CPU.")
        } else {
            tr("O kernel não expõe a topologia de cache desta CPU (/sys/devices/system/cpu/cpu*/cache).")
        });
        return;
    }
    masonry(ui, "caches", 440.0, caches.len(), |ui, i| {
        let c = &caches[i];
        let kind = match c.kind {
            CacheKind::Data => tr("dados"),
            CacheKind::Instruction => tr("instruções"),
            CacheKind::Unified => tr("unificado"),
        };
        section(ui, &format!("{} ({kind})", c.label()), |ui| {
            let size = |kib: u64| {
                if kib < 1024 {
                    format!("{kib} KiB")
                } else {
                    format!("{} MiB", number(kib as f64 / 1024.0, 2))
                }
            };
            pair(
                ui,
                |ui| {
                    fields(ui, &format!("cache-a-{i}"), |ui| {
                        text(ui, tr("Tamanho"), format!("{} × {}", c.instances, size(c.size_kib)));
                        text(ui, tr("Total"), size(c.size_kib * c.instances as u64));
                        text(ui, tr("Compartilhado por"), t!("{0} thread(s)", c.shared_by));
                    });
                },
                |ui| {
                    fields(ui, &format!("cache-b-{i}"), |ui| {
                        field(ui, tr("Associatividade"), &c.ways, |w| format!("{w}-way"));
                        field(ui, tr("Conjuntos"), &c.sets, u32::to_string);
                        field(ui, tr("Linha"), &c.line_bytes, |b| t!("{0} bytes", *b).to_string());
                    });
                },
            );
        });
    });
}
