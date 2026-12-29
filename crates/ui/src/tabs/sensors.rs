use bira_pc_monitor_core::{
    Snapshot,
    i18n::tr,
    sensors::{HISTORY_LEN, SensorRow},
};
use eframe::egui::{self, RichText, Ui, vec2};

use super::State;
use crate::widgets::{accent, columns_for, metric, remaining_height, sparkline};

/// Devolve `true` se o usuário pediu para zerar as estatísticas.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) -> bool {
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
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

    // Telas largas mostram a lista em dois painéis, ou três se em dois ela ainda pedir rolagem.
    let groups = 1 + rows.windows(2).filter(|w| w[0].group != w[1].group).count();
    let lines = |panels: usize| rows.len().div_ceil(panels) + groups.div_ceil(panels) + 1;
    let height = remaining_height(ui);
    let fit = columns_for(ui, 620.0, 3).min(rows.len());
    let panels = if fit == 3 && lines(2) as f32 * 25.0 <= height { 2 } else { fit };
    let per_panel = rows.len().div_ceil(panels);
    // Se sobrar altura, as linhas (e os gráficos delas) crescem.
    let row_height = (height / lines(panels) as f32 - 7.0).clamp(18.0, 64.0);
    ui.columns(panels, |col| {
        for (n, (ui, part)) in col.iter_mut().zip(rows.chunks(per_panel)).enumerate() {
            table(ui, n, part, row_height);
        }
    });
    reset
}

fn table(ui: &mut Ui, n: usize, rows: &[&SensorRow], row_height: f32) {
    const GAP: f32 = 10.0;
    const STAT: f32 = 74.0;
    let width = ui.available_width();
    let name = (width * 0.22).clamp(130.0, 240.0);
    // O histórico fica com o que sobra da largura.
    let history = (width - name - 4.0 * STAT - 5.0 * GAP - 4.0).max(80.0);
    let cell = |ui: &mut Ui, width: f32, content: &mut dyn FnMut(&mut Ui)| {
        ui.allocate_ui_with_layout(
            vec2(width, row_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(width);
                content(ui);
            },
        );
    };

    egui::Grid::new(("sensors", n)).striped(true).num_columns(6).spacing([GAP, 5.0]).show(ui, |ui| {
        let titles = [tr("Sensor"), tr("Mínimo"), tr("Atual"), tr("Máximo"), tr("Média"), tr("Histórico")];
        for (i, title) in titles.into_iter().enumerate() {
            let width = match i {
                0 => name,
                5 => history,
                _ => STAT,
            };
            cell(ui, width, &mut |ui| {
                ui.label(RichText::new(title).weak());
            });
        }
        ui.end_row();
        let mut group = None;
        for r in rows {
            if group != Some(&r.group) {
                group = Some(&r.group);
                ui.label(RichText::new(r.group.to_string()).strong().color(accent(ui)));
                ui.end_row();
            }
            let stat = |ui: &mut Ui, v: Option<f64>| {
                cell(ui, STAT, &mut |ui| {
                    match v {
                        Some(v) => ui.label(r.kind.format(v)),
                        None => ui.weak("–"),
                    };
                });
            };
            cell(ui, name, &mut |ui| {
                ui.add(egui::Label::new(r.label.to_string()).truncate());
            });
            stat(ui, r.min);
            cell(ui, STAT, &mut |ui| metric(ui, &r.current, |v| r.kind.format(*v)));
            stat(ui, r.max);
            stat(ui, r.average);
            sparkline(ui, &r.history, None, vec2(history, row_height), HISTORY_LEN);
            ui.end_row();
        }
    });
}
