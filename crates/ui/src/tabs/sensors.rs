use bira_pc_monitor_core::{
    Snapshot,
    i18n::tr,
    sensors::{HISTORY_LEN, SensorRow},
};
use eframe::egui::{self, RichText, Ui, vec2};

use super::State;
use crate::widgets::{accent, metric, sparkline};

/// Devolve `true` se o usuário pediu para zerar as estatísticas.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) -> bool {
    let mut reset = false;
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.sensor_filter)
                .hint_text(tr("Filtrar sensores"))
                .desired_width(200.0),
        );
        reset = ui.button(tr("Zerar mín./máx.")).clicked();
        ui.weak(tr("Passe o mouse em N/A para ver o motivo"));
    });
    ui.add_space(4.0);

    let filter = state.sensor_filter.to_lowercase();
    let rows: Vec<&SensorRow> = s
        .sensors
        .iter()
        .filter(|r| {
            filter.is_empty()
                || r.label.to_string().to_lowercase().contains(&filter)
                || r.group.to_string().to_lowercase().contains(&filter)
        })
        .collect();
    if rows.is_empty() {
        ui.weak(tr("Nenhum sensor corresponde ao filtro."));
        return reset;
    }

    egui::Grid::new("sensors").striped(true).num_columns(6).spacing([18.0, 5.0]).show(ui, |ui| {
        for title in [tr("Sensor"), tr("Mínimo"), tr("Atual"), tr("Máximo"), tr("Média"), tr("Histórico")]
        {
            ui.label(RichText::new(title).weak());
        }
        ui.end_row();
        let mut group = None;
        for r in rows {
            if group != Some(&r.group) {
                group = Some(&r.group);
                ui.label(RichText::new(r.group.to_string()).strong().color(accent(ui)));
                ui.end_row();
            }
            let stat = |ui: &mut Ui, v: Option<f64>| match v {
                Some(v) => ui.label(r.kind.format(v)),
                None => ui.weak("–"),
            };
            ui.allocate_ui_with_layout(
                vec2(170.0, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(170.0);
                    ui.add(egui::Label::new(r.label.to_string()).truncate());
                },
            );
            stat(ui, r.min);
            metric(ui, &r.current, |v| r.kind.format(*v));
            stat(ui, r.max);
            stat(ui, r.average);
            sparkline(ui, &r.history, None, vec2(170.0, 18.0), HISTORY_LEN);
            ui.end_row();
        }
    });
    reset
}
