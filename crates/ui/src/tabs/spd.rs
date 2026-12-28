use corez_core::Snapshot;
use eframe::egui::{self, RichText, Ui};

use super::State;
use crate::widgets::{fields, mib, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let spd = &s.info.spd;
    for note in &spd.notes {
        ui.label(note);
    }
    if spd.modules.is_empty() {
        return;
    }
    state.dimm = state.dimm.min(spd.modules.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, m) in spd.modules.iter().enumerate() {
            ui.selectable_value(&mut state.dimm, i, format!("Módulo {} ({})", i + 1, m.bus_address));
        }
    });

    // Um SPD ausente não pode passar por memória inexistente.
    let covered: u64 = spd.modules.iter().filter_map(|m| m.size_mib).sum();
    if s.memory.total_mib.value.is_some_and(|total| total > covered as f64) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "O kernel publicou o SPD de {} dos {} utilizáveis. O restante está em outro módulo \
                 ou em memória soldada, sem SPD acessível.",
                mib(&(covered as f64)),
                s.memory.total_mib.value.as_ref().map(mib).unwrap_or_default()
            ),
        );
    }

    let m = &spd.modules[state.dimm];
    section(ui, "Módulo", |ui| {
        ui.columns(2, |col| {
            fields(&mut col[0], "spd-a", |ui| {
                text(ui, "Tipo", format!("{} {}", m.kind, m.module_type));
                text(ui, "Tamanho", m.size_mib.map_or("N/A".into(), |v| mib(&(v as f64))));
                text(ui, "Velocidade máx.", format!("{} MT/s", m.max_mts));
                text(ui, "Ranks", m.ranks.map_or("N/A".into(), |r| r.to_string()));
                text(ui, "Chips", m.device_width.map_or("N/A".into(), |w| format!("x{w}")));
            });
            fields(&mut col[1], "spd-b", |ui| {
                text(ui, "Fabricante", &m.manufacturer);
                text(ui, "Fabricante DRAM", &m.dram_manufacturer);
                text(ui, "Part number", &m.part_number);
                text(ui, "Fabricação", m.manufactured.clone().unwrap_or_else(|| "N/A".into()));
                text(ui, "Perfil extra", m.overclock_profile.clone().unwrap_or_else(|| "Nenhum".into()));
                text(ui, "CRC", if m.crc_ok { "Válido" } else { "Inválido: SPD corrompido" });
            });
        });
    });

    section(ui, "Tabela de timings JEDEC", |ui| {
        egui::Grid::new("spd-jedec").striped(true).num_columns(7).min_col_width(74.0).show(ui, |ui| {
            for title in ["Velocidade", "Clock", "CL", "tRCD", "tRP", "tRAS", "tRC"] {
                ui.label(RichText::new(title).weak());
            }
            ui.end_row();
            for p in &m.jedec {
                ui.strong(format!("{} MT/s", p.mts));
                ui.label(format!("{} MHz", p.mts / 2));
                for v in [p.cl, p.trcd, p.trp, p.tras, p.trc] {
                    ui.label(v.to_string());
                }
                ui.end_row();
            }
        });
        let t = &m.timings_ns;
        ui.add_space(4.0);
        ui.weak(format!(
            "Mínimos em ns: tCK {:.3}, tAA {:.2}, tRCD {:.2}, tRP {:.2}, tRAS {:.2}, tRC {:.2}",
            t.tck_min, t.taa, t.trcd, t.trp, t.tras, t.trc
        ));
    });
}
