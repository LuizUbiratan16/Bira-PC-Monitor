use bira_pc_monitor_core::{
    Snapshot,
    cpu::{CacheInfo, CacheKind, CoreKind, cache_size},
    i18n::tr,
    t,
};
use eframe::egui::Ui;

use super::cpu::short_name;
use crate::{
    chip::{self, View},
    theme::palette,
    widgets::{Cell, card, cards, header, muted, table, title},
};

pub fn show(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    let name = short_name(&c.name);
    header(
        ui,
        "Caches",
        &t!("{0}. Cada cache fica embaixo dos núcleos que a dividem.", name).to_string(),
        |_| {},
    );
    if c.caches.is_empty() {
        card(ui, |ui| {
            muted(
                ui,
                if cfg!(windows) {
                    tr("O Windows não informou a topologia de cache desta CPU.")
                } else {
                    tr(
                        "O kernel não expõe a topologia de cache desta CPU (/sys/devices/system/cpu/cpu*/cache).",
                    )
                },
            );
        });
        return;
    }
    let dies = chip::dies(c);
    // Sem saber quais CPUs dividem cada cache não há mapa, só a tabela.
    let known = c.caches.iter().any(|x| !x.groups.is_empty());
    match dies.as_slice() {
        [die] if known && die.cores() <= 2 => {
            cards(ui, "caches-small", 340.0, &[1.0, 1.6], |ui, i| match i {
                0 => chip::show_die(ui, c, &dies, 0, &View::Caches),
                _ => details(ui, s),
            });
        }
        [_, ..] if known => {
            chip::show(ui, c, &dies, &View::Caches);
            card(ui, |ui| details(ui, s));
        }
        _ => card(ui, |ui| details(ui, s)),
    }
}

/// Tipo de core que usa a cache, quando só um tipo usa.
fn owner(s: &Snapshot, cache: &CacheInfo) -> Option<CoreKind> {
    let kind_of = |cpu: &usize| s.info.cpu.topology.iter().find(|c| c.cpu == *cpu)?.kind;
    let mut kinds = cache.groups.iter().flatten().map(kind_of);
    let first = kinds.next()??;
    kinds.all(|k| k == Some(first)).then_some(first)
}

fn details(ui: &mut Ui, s: &Snapshot) {
    let p = palette(ui);
    title(ui, tr("Detalhes por nível"), "");
    let rows: Vec<Vec<Cell>> = s
        .info
        .cpu
        .caches
        .iter()
        .map(|c| {
            let kind = match c.kind {
                CacheKind::Data => tr("dados"),
                CacheKind::Instruction => tr("instruções"),
                CacheKind::Unified => tr("unificado"),
            };
            let owner = owner(s, c);
            let name = format!("L{} {kind}", c.level);
            let mut first = Cell::bold(match owner {
                Some(k) => format!("{name}, {}", chip::kind_name(k)),
                None => name,
            });
            first.color = owner.map(|k| p.tone(Some(k)).solid);
            vec![
                first,
                Cell::new(format!("{} × {}", c.instances, cache_size(c.size_kib))),
                Cell::new(cache_size(c.size_kib * c.instances as u64)),
                Cell::metric(&c.ways, |w| t!("{0} vias", *w).to_string()),
                Cell::metric(&c.sets, u32::to_string),
                Cell::metric(&c.line_bytes, |b| t!("{0} bytes", *b).to_string()),
                Cell::new(t!("{0} thread(s)", c.shared_by).to_string()),
            ]
        })
        .collect();
    let headers = [
        "Cache",
        tr("Tamanho"),
        tr("Total"),
        tr("Associatividade"),
        tr("Conjuntos"),
        tr("Linha"),
        tr("Compartilhado por"),
    ];
    table(ui, "caches", &headers, &rows);
}
