use bira_pc_monitor_core::{
    Snapshot,
    format::{mib, mts, percent, volts, whole_mib},
    i18n::tr,
    sensors::HISTORY_LEN,
    smbios::{MemoryDevice, TABLE_PATH},
    t,
};
use eframe::egui::{CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::State;
use crate::{
    theme::{bold, palette},
    widgets::{
        bar, card, cards, columns_for, field, field_text, fields, header, metric, muted, sparkline, stretch,
        text, text_width, title,
    },
};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let m = &s.info.memory;
    let name = [m.installed_mib.value.or(m.usable_mib.value).map(gib), m.kind.value.clone()];
    let name = name.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let table = m.smbios.value.as_ref();
    let subtitle = match (table.map(|t| t.populated().count()), &m.configured_mts.value) {
        (Some(n), Some(speed)) if n > 0 => t!("{0} módulo(s) a {1}", n, mts(speed)).to_string(),
        _ => String::new(),
    };
    header(ui, if name.is_empty() { tr("Memória") } else { &name }, &subtitle, |_| {});
    stretch(ui, "memory", |ui, extra| {
        card(ui, |ui| usage(ui, s, 90.0 + extra));
        if let Some(modules) = table.map(|t| t.modules.as_slice()).filter(|l| !l.is_empty()) {
            cards(ui, "slots", 300.0, &vec![1.0; modules.len()], |ui, i| slot(ui, &modules[i]));
        }
        let count = if table.is_some() { 2 } else { 3 };
        cards(ui, "memory", 270.0, &vec![1.0; count], |ui, i| match i {
            0 => general(ui, s),
            1 => speed(ui, s),
            _ => details(ui, s, state),
        });
        extra
    });
}

/// Capacidade sem casas decimais se for exata: `32 GiB`.
fn gib(mib: u64) -> String {
    if mib >= 1024 && mib.is_multiple_of(1024) { format!("{} GiB", mib / 1024) } else { whole_mib(&mib) }
}

fn usage(ui: &mut Ui, s: &Snapshot, graph: f32) {
    let live = &s.memory;
    let color = palette(ui).blue.solid;
    ui.horizontal_wrapped(|ui| {
        match (&live.used_mib.value, &live.total_mib.value) {
            (Some(used), Some(total)) => {
                ui.label(bold(mib(used)).size(28.0));
                ui.label(RichText::new(t!("em uso de {0}", mib(total)).to_string()).weak());
                ui.label(bold(percent(&(100.0 * used / total.max(1.0)))).size(17.0));
            }
            _ => metric(ui, &live.used_mib, mib),
        };
    });
    bar(ui, live.used_mib.value.zip(live.total_mib.value).map(|(u, t)| u / t), 11.0, color);
    ui.add_space(6.0);
    if let Some(row) = s.sensor("mem.used") {
        let size = vec2(ui.available_width(), graph);
        sparkline(ui, &row.history, Some((0.0, 100.0)), size, HISTORY_LEN, color);
    }
    ui.add_space(4.0);
    let facts = [
        (tr("Disponível"), &live.available_mib),
        ("Cache", &live.cached_mib),
        (tr("Swap em uso"), &live.swap_used_mib),
        (tr("Swap total"), &live.swap_total_mib),
    ];
    // Cada valor fica na mesma linha do nome dele.
    let widest = facts.map(|(label, _)| text_width(ui, label, FontId::proportional(14.0)));
    let widest = widest.into_iter().fold(0.0, f32::max) + 90.0;
    let columns = columns_for(ui, widest, facts.len());
    for row in facts.chunks(columns) {
        ui.horizontal(|ui| {
            for (i, (label, value)) in row.iter().enumerate() {
                if i > 0 {
                    ui.add_space(16.0);
                }
                ui.weak(*label);
                metric(ui, value, mib);
            }
        });
    }
}

fn general(ui: &mut Ui, s: &Snapshot) {
    let m = &s.info.memory;
    title(ui, tr("Geral"), "");
    fields(ui, |ui| {
        field_text(ui, tr("Tipo"), &m.kind);
        field(ui, tr("Instalada"), &m.installed_mib, whole_mib);
        field(ui, tr("Utilizável"), &m.usable_mib, whole_mib);
        field_text(ui, tr("Slots"), &m.slots);
        field(ui, tr("Capacidade máx."), &m.max_capacity_mib, whole_mib);
        field_text(ui, "ECC", &m.ecc);
    });
}

fn speed(ui: &mut Ui, s: &Snapshot) {
    let m = &s.info.memory;
    title(ui, tr("Velocidade e timings"), "");
    fields(ui, |ui| {
        field(ui, tr("Configurada"), &m.configured_mts, mts);
        field(ui, tr("Nominal"), &m.rated_mts, mts);
        field(ui, tr("Canais"), &m.channels, usize::to_string);
        field(ui, tr("Tensão"), &m.voltage, volts);
        field_text(ui, tr("Timings JEDEC"), &m.spd_timings);
    });
}

fn slot(ui: &mut Ui, d: &MemoryDevice) {
    let Some(size) = d.size_mib else {
        title(ui, &d.locator, "");
        stick(ui, false);
        muted(ui, tr("Vazio"));
        return;
    };
    title(ui, &d.locator, &format!("{} {}", gib(size), d.description()));
    stick(ui, true);
    fields(ui, |ui| {
        text(ui, tr("Part number"), &d.part_number);
        text(ui, tr("Fabricante"), &d.manufacturer);
        text(ui, tr("Velocidade"), d.configured_mts.or(d.rated_mts).map_or("N/A".into(), |v| mts(&v)));
    });
}

/// Desenho de um módulo; só o contorno se o slot estiver vazio.
fn stick(ui: &mut Ui, present: bool) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let painter = ui.painter();
    if !present {
        painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, p.line), StrokeKind::Inside);
        return;
    }
    painter.rect_filled(rect, CornerRadius::same(8), p.teal.soft);
    let mut contacts = rect;
    contacts.set_top(rect.bottom() - 7.0);
    painter.rect_filled(contacts, CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, p.sand.solid);
    let area =
        Rect::from_min_max(rect.min + vec2(14.0, 11.0), pos2(rect.right() - 14.0, contacts.top() - 9.0));
    let width = (area.width() - 7.0 * 9.0) / 8.0;
    for i in 0..8 {
        let at = pos2(area.left() + i as f32 * (width + 9.0), area.top());
        painter.rect_filled(
            Rect::from_min_size(at, vec2(width, area.height())),
            4.0,
            p.teal.solid.gamma_multiply(0.35),
        );
    }
}

/// Sem a tabela SMBIOS: o motivo e, no Linux, o botão para autorizar a leitura.
fn details(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    title(ui, tr("Mais detalhes"), "");
    // No Windows a tabela não exige autorização: se faltou, não há o que o usuário possa liberar.
    if cfg!(windows) {
        if let Some(reason) = &s.info.memory.smbios.note {
            muted(ui, t!("vem da tabela SMBIOS: {0}", reason).to_string());
        }
        return;
    }
    muted(
        ui,
        tr("Slots, canais e a velocidade configurada ficam na tabela SMBIOS, que o Linux restringe ao root."),
    );
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!state.smbios_pending(), eframe::egui::Button::new(tr("Autorizar leitura única")))
            .on_hover_text(
                t!("O sistema pedirá a sua senha para executar: {0}", format!("cat {TABLE_PATH}"))
                    .to_string(),
            )
            .clicked()
        {
            state.request_smbios(ui.ctx());
        }
        if state.smbios_pending() {
            ui.spinner();
        }
        if let Some(e) = &state.smbios_error {
            ui.colored_label(ui.visuals().error_fg_color, e.to_string());
        }
    });
}
