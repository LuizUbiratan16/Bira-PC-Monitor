use bira_pc_monitor_core::{
    Snapshot,
    format::{mib, mts, whole_mib},
    i18n::{number, tr},
    spd::SpdModule,
    t,
};
use eframe::egui::Ui;

use super::State;
use crate::widgets::{Cell, card, cards, fields, header, muted, segmented, table, text, title};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let spd = &s.info.spd;
    state.dimm = state.dimm.min(spd.modules.len().saturating_sub(1));
    match spd.modules.get(state.dimm) {
        Some(m) => {
            let size = m.size_mib.map(|v| whole_mib(&v)).unwrap_or_default();
            let subtitle = format!("{size} {} {}, {}", m.kind, m.module_type, mts(&m.max_mts));
            let options: Vec<_> =
                (0..spd.modules.len()).map(|i| (i, t!("Módulo {0}", i + 1).to_string())).collect();
            header(ui, &format!("{} {}", m.manufacturer, m.part_number), subtitle.trim(), |ui| {
                if options.len() > 1 {
                    segmented(ui, &mut state.dimm, &options);
                }
            });
        }
        None => header(ui, "SPD", "", |_| {}),
    }
    if !spd.notes.is_empty() {
        card(ui, |ui| {
            for note in &spd.notes {
                muted(ui, note.to_string());
            }
        });
    }
    let Some(m) = spd.modules.get(state.dimm) else { return };

    // Um SPD ausente não pode passar por memória inexistente.
    let covered: u64 = spd.modules.iter().filter_map(|m| m.size_mib).sum();
    if s.memory.total_mib.value.is_some_and(|total| total > covered as f64) {
        card(ui, |ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t!("O kernel publicou o SPD de {0} dos {1} utilizáveis. O restante está em outro módulo ou em memória soldada, sem SPD acessível.", whole_mib(&covered), s.memory.total_mib.value.as_ref().map(mib).unwrap_or_default()).to_string(),
            );
        });
    }
    cards(ui, "spd", 340.0, &[1.0, 1.9], |ui, i| match i {
        0 => module(ui, m),
        _ => timings(ui, m),
    });
}

fn module(ui: &mut Ui, m: &SpdModule) {
    title(ui, tr("Módulo"), "");
    fields(ui, |ui| {
        text(ui, tr("Tipo"), format!("{} {}", m.kind, m.module_type));
        text(ui, tr("Tamanho"), m.size_mib.map_or("N/A".into(), |v| whole_mib(&v)));
        text(ui, tr("Fabricante"), &m.manufacturer);
        text(ui, tr("Fabricante DRAM"), &m.dram_manufacturer);
        text(ui, tr("Part number"), &m.part_number);
        text(ui, tr("Fabricação"), m.manufactured.as_ref().map_or_else(|| "N/A".into(), ToString::to_string));
        text(ui, "Ranks", m.ranks.map_or("N/A".into(), |r| r.to_string()));
        text(ui, tr("Chips"), m.device_width.map_or("N/A".into(), |w| format!("x{w}")));
        text(ui, tr("Perfil extra"), m.overclock_profile.as_deref().unwrap_or(tr("Nenhum")));
        text(ui, "CRC", if m.crc_ok { tr("Válido") } else { tr("Inválido: SPD corrompido") });
        text(ui, "SMBus", &m.bus_address);
    });
}

fn timings(ui: &mut Ui, m: &SpdModule) {
    title(ui, tr("Tabela de timings JEDEC"), "");
    let rows: Vec<Vec<Cell>> = m
        .jedec
        .iter()
        .map(|p| {
            let mut row = vec![Cell::bold(mts(&p.mts)), Cell::new(format!("{} MHz", p.mts / 2))];
            row.extend([p.cl, p.trcd, p.trp, p.tras, p.trc].map(|v| Cell::new(v.to_string())));
            row
        })
        .collect();
    let headers = [tr("Velocidade"), tr("Clock"), "CL", "tRCD", "tRP", "tRAS", "tRC"];
    table(ui, "spd-jedec", &headers, &rows);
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
    muted(ui, t!("Mínimos em ns: {0}", minimums).to_string());
}
