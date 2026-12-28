use corez_core::{Snapshot, cpu::CacheKind};
use eframe::egui::Ui;

use crate::widgets::{field, fields, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    let caches = &s.info.cpu.caches;
    if caches.is_empty() {
        ui.label("O kernel não expõe a topologia de cache desta CPU (/sys/devices/system/cpu/cpu*/cache).");
        return;
    }
    for (i, c) in caches.iter().enumerate() {
        let kind = match c.kind {
            CacheKind::Data => "dados",
            CacheKind::Instruction => "instruções",
            CacheKind::Unified => "unificado",
        };
        section(ui, &format!("{} ({kind})", c.label()), |ui| {
            let size = |kib: u64| {
                if kib < 1024 { format!("{kib} KiB") } else { format!("{:.2} MiB", kib as f64 / 1024.0) }
            };
            ui.columns(2, |col| {
                fields(&mut col[0], &format!("cache-a-{i}"), |ui| {
                    text(ui, "Tamanho", format!("{} × {}", c.instances, size(c.size_kib)));
                    text(ui, "Total", size(c.size_kib * c.instances as u64));
                    text(ui, "Compartilhado por", format!("{} thread(s)", c.shared_by));
                });
                fields(&mut col[1], &format!("cache-b-{i}"), |ui| {
                    field(ui, "Associatividade", &c.ways, |w| format!("{w}-way"));
                    field(ui, "Conjuntos", &c.sets, u32::to_string);
                    field(ui, "Linha", &c.line_bytes, |b| format!("{b} bytes"));
                });
            });
        });
    }
}
