use bira_pc_monitor_core::{
    Snapshot,
    i18n::tr,
    sensors::{HISTORY_LEN, Kind, SensorRow},
};
use eframe::egui::{
    self, Align, Color32, Label, Layout, Rect, RichText, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};

use super::State;
use crate::{
    theme::{bold, bold_font, palette},
    widgets::{GAP, button, card, header, masonry, metric, muted, sparkline, text_width, title},
};

const ROW: f32 = 31.0;

/// Sensores do mesmo grupo e da mesma grandeza.
struct Group<'a> {
    title: String,
    detail: String,
    rows: Vec<&'a SensorRow>,
}

/// Devolve `true` se o usuário pediu para zerar as estatísticas.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) -> bool {
    let mut reset = false;
    header(ui, tr("Sensores"), tr("Passe o mouse em N/A para ver o motivo"), |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.sensor_filter)
                .hint_text(tr("Filtrar sensores"))
                .background_color(palette(ui).panel)
                .margin(vec2(10.0, 7.0))
                .desired_width(170.0),
        );
        reset = button(ui, tr("Zerar mín./máx.")).clicked();
    });

    let filter = state.sensor_filter.to_lowercase();
    let groups = groups(s, |r| {
        filter.is_empty()
            || r.label.to_string().to_lowercase().contains(&filter)
            || r.group.to_string().to_lowercase().contains(&filter)
    });
    if groups.is_empty() {
        card(ui, |ui| {
            muted(ui, tr("Nenhum sensor corresponde ao filtro."));
        });
        return reset;
    }
    // Se sobrar altura, as linhas (e os gráficos delas) crescem.
    let longest = groups.iter().map(|g| g.rows.len()).max().unwrap_or(1) as f32;
    let free = ui.clip_rect().height() - (ui.cursor().top() - ui.max_rect().top()) - 100.0 - 2.0 * GAP;
    let height = (free / (longest + 1.0)).clamp(ROW, 54.0);
    masonry(ui, "sensors", 430.0, groups.len(), |ui, i| {
        let g = &groups[i];
        title(ui, &g.title, &g.detail);
        table(ui, s, &g.rows, height);
    });
    reset
}

/// O uso e o clock dos cores ficam em cartões separados, para comparar cada grandeza de cima a baixo.
fn groups<'a>(s: &'a Snapshot, keep: impl Fn(&SensorRow) -> bool) -> Vec<Group<'a>> {
    let mut list: Vec<(String, Option<Kind>, Group)> = Vec::new();
    for r in s.sensors.iter().filter(|r| keep(r)) {
        let split = r.id.starts_with("cpu.").then_some(r.kind);
        let name = r.group.to_string();
        match list.iter_mut().find(|(n, k, _)| *n == name && *k == split) {
            Some((_, _, g)) => g.rows.push(r),
            None => {
                let detail = match split {
                    Some(Kind::Load) => tr("Uso"),
                    Some(Kind::Clock) => tr("Clock"),
                    _ => "",
                };
                let group = Group { title: name.clone(), detail: detail.into(), rows: vec![r] };
                list.push((name, split, group));
            }
        }
    }
    list.into_iter().map(|(_, _, g)| g).collect()
}

/// A cor do tipo de core, como no mapa do chip; os outros sensores ficam em azul.
fn color(ui: &Ui, s: &Snapshot, id: &str) -> Option<Color32> {
    let cpu: usize = id.strip_prefix("cpu.")?.split('.').next()?.parse().ok()?;
    let kind = s.info.cpu.topology.iter().find(|c| c.cpu == cpu)?.kind;
    Some(palette(ui).tone(kind).solid)
}

fn table(ui: &mut Ui, s: &Snapshot, rows: &[&SensorRow], row_height: f32) {
    const STAT: f32 = 74.0;
    const SPACE: f32 = 8.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = palette(ui);
    let width = ui.available_width();
    // Em cartões estreitos a média sai primeiro, depois o mínimo e o máximo ficam no tooltip.
    // O nome do sensor tem prioridade: é ele que diz de qual core é a linha.
    let longest = rows.iter().map(|r| text_width(ui, &r.label.to_string(), bold_font(14.0)));
    let longest = longest.fold(80.0, f32::max).min(210.0) + 4.0;
    let fits = |stats: usize| width - stats as f32 * (STAT + SPACE) >= longest + SPACE + 60.0;
    let stats = [4, 3].into_iter().find(|n| fits(*n)).unwrap_or(1);
    let rest = width - stats as f32 * (STAT + SPACE);
    let name = longest.max(rest * 0.5).min(210.0).min(rest - SPACE - 40.0);
    let history = (rest - name - SPACE).max(40.0);

    let line = |ui: &mut Ui, height: f32, last: bool, draw: &mut dyn FnMut(&mut Ui, usize)| {
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        if !last {
            ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
        }
        let mut x = rect.left();
        for column in 0..stats + 2 {
            let w = match column {
                0 => name,
                c if c <= stats => STAT,
                _ => history,
            };
            let area = Rect::from_min_size(pos2(x, rect.top()), vec2(w, height));
            let layout = Layout::left_to_right(Align::Center);
            draw(&mut ui.new_child(UiBuilder::new().id_salt(column).max_rect(area).layout(layout)), column);
            x += w + SPACE;
        }
    };
    let columns: &[&str] = match stats {
        4 => &[tr("Mínimo"), tr("Atual"), tr("Máximo"), tr("Média")],
        3 => &[tr("Mínimo"), tr("Atual"), tr("Máximo")],
        _ => &[tr("Atual")],
    };
    line(ui, 28.0, false, &mut |ui, column| {
        let label = match column {
            0 => tr("Sensor"),
            c => columns.get(c - 1).copied().unwrap_or(tr("Histórico")),
        };
        ui.add(Label::new(RichText::new(label).weak().size(13.0)).truncate());
    });
    for (n, r) in rows.iter().enumerate() {
        let tone = color(ui, s, &r.id);
        let value = |v: Option<f64>| v.map_or_else(|| "–".to_owned(), |v| r.kind.format(v));
        line(ui, row_height, n + 1 == rows.len(), &mut |ui, column| {
            let shown = if stats == 1 && column == 1 { 2 } else { column };
            match shown {
                0 => {
                    let label = r.label.to_string();
                    let text = match tone {
                        Some(c) => bold(label).color(c),
                        None => RichText::new(label),
                    };
                    let stats = [(tr("Mínimo"), r.min), (tr("Máximo"), r.max), (tr("Média"), r.average)]
                        .map(|(name, v)| format!("{name}: {}", value(v)));
                    ui.add(Label::new(text).truncate()).on_hover_text(stats.join("\n"));
                }
                c if column > stats => {
                    debug_assert!(c > 1);
                    let size = vec2(history, row_height - 9.0);
                    let color = tone.unwrap_or(p.blue.solid);
                    // Uso tem escala fixa, para as linhas serem comparáveis entre si.
                    let range = (r.kind == Kind::Load).then_some((0.0, 100.0));
                    sparkline(ui, &r.history, range, size, HISTORY_LEN, color);
                }
                1 => _ = ui.weak(value(r.min)),
                2 => metric(ui, &r.current, |v| r.kind.format(*v)),
                3 => _ = ui.weak(value(r.max)),
                _ => _ = ui.weak(value(r.average)),
            }
        });
    }
}
