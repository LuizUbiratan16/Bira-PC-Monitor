use bira_pc_monitor_core::{
    Snapshot,
    format::{mib, mts, whole_mib},
    i18n::{number, tr},
    spd::SpdModule,
    t,
};
use eframe::egui::{self, RichText, Ui};

use super::State;
use crate::widgets::{fields, masonry, pair, section, text};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let spd = &s.info.spd;
    for note in &spd.notes {
        ui.label(note.to_string());
    }
    if spd.modules.is_empty() {
        return;
    }
    state.dimm = state.dimm.min(spd.modules.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, m) in spd.modules.iter().enumerate() {
            ui.selectable_value(
                &mut state.dimm,
                i,
                t!("Módulo {0} ({1})", i + 1, &m.bus_address).to_string(),
            );
        }
    });

    // Um SPD ausente não pode passar por memória inexistente.
    let covered: u64 = spd.modules.iter().filter_map(|m| m.size_mib).sum();
    if s.memory.total_mib.value.is_some_and(|total| total > covered as f64) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            t!("O kernel publicou o SPD de {0} dos {1} utilizáveis. O restante está em outro módulo ou em memória soldada, sem SPD acessível.", whole_mib(&covered), s.memory.total_mib.value.as_ref().map(mib).unwrap_or_default()).to_string(),
        );
    }

    let m = &spd.modules[state.dimm];
    masonry(ui, "spd", 640.0, 2, |ui, card| match card {
        0 => module(ui, m),
        _ => timings(ui, m),
    });
}

fn module(ui: &mut Ui, m: &SpdModule) {
    section(ui, tr("Módulo"), |ui| {
        pair(
            ui,
            |ui| {
                fields(ui, "spd-a", |ui| {
                    text(ui, tr("Tipo"), format!("{} {}", m.kind, m.module_type));
                    text(ui, tr("Tamanho"), m.size_mib.map_or("N/A".into(), |v| whole_mib(&v)));
                    text(ui, tr("Velocidade máx."), mts(&m.max_mts));
                    text(ui, "Ranks", m.ranks.map_or("N/A".into(), |r| r.to_string()));
                    text(ui, tr("Chips"), m.device_width.map_or("N/A".into(), |w| format!("x{w}")));
                });
            },
            |ui| {
                fields(ui, "spd-b", |ui| {
                    text(ui, tr("Fabricante"), &m.manufacturer);
                    text(ui, tr("Fabricante DRAM"), &m.dram_manufacturer);
                    text(ui, tr("Part number"), &m.part_number);
                    text(
                        ui,
                        tr("Fabricação"),
                        m.manufactured.as_ref().map_or_else(|| "N/A".into(), ToString::to_string),
                    );
                    text(ui, tr("Perfil extra"), m.overclock_profile.as_deref().unwrap_or(tr("Nenhum")));
                    text(ui, "CRC", if m.crc_ok { tr("Válido") } else { tr("Inválido: SPD corrompido") });
                });
            },
        );
    });
}

fn timings(ui: &mut Ui, m: &SpdModule) {
    section(ui, tr("Tabela de timings JEDEC"), |ui| {
        // As sete colunas dividem a largura do cartão.
        let gap = ui.spacing().item_spacing.x;
        let column = ((ui.available_width() - 6.0 * gap) / 7.0).clamp(48.0, 160.0);
        egui::Grid::new("spd-jedec").striped(true).num_columns(7).min_col_width(column).show(ui, |ui| {
            for title in [tr("Velocidade"), tr("Clock"), "CL", "tRCD", "tRP", "tRAS", "tRC"] {
                ui.label(RichText::new(title).weak());
            }
            ui.end_row();
            for p in &m.jedec {
                ui.strong(mts(&p.mts));
                ui.label(format!("{} MHz", p.mts / 2));
                for v in [p.cl, p.trcd, p.trp, p.tras, p.trc] {
                    ui.label(v.to_string());
                }
                ui.end_row();
            }
        });
        let t = &m.timings_ns;
        ui.add_space(4.0);
        let minimums = [
            ("tCK", t.tck_min, 3),
            ("tAA", t.taa, 2),
            ("tRCD", t.trcd, 2),
            ("tRP", t.trp, 2),
            ("tRAS", t.tras, 2),
            ("tRC", t.trc, 2),
        ]
        .map(|(name, ns, decimals)| format!("{name} {}", number(ns, decimals)))
        .join("; ");
        ui.weak(t!("Mínimos em ns: {0}", minimums).to_string());
    });
}
