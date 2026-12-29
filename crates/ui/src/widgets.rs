//! Peças reutilizadas pelas abas.

use std::fmt::Display;

use bira_pc_monitor_core::Metric;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Label, Layout, Margin, Rect, Response, RichText, Sense,
    Shape, Stroke, TextWrapMode, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::theme::{bold, bold_font, palette};

/// Espaço entre cartões.
pub const GAP: f32 = 14.0;
const CARD_MARGIN: Margin = Margin::symmetric(20, 16);

// Texto e métricas

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(Label::new(RichText::new(text).weak()).wrap())
}

/// Título de cartão, com um complemento discreto ao lado.
pub fn title(ui: &mut Ui, title: &str, detail: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(bold(title).size(15.0));
        if !detail.is_empty() {
            ui.label(RichText::new(detail).weak().size(13.0));
        }
    });
    ui.add_space(4.0);
}

fn metric_text<T>(m: &Metric<T>, format: impl FnOnce(&T) -> String) -> RichText {
    match &m.value {
        Some(v) => bold(format(v)),
        None => RichText::new("N/A").weak().underline(),
    }
}

/// Valor de uma métrica; se faltar, "N/A" com o motivo no tooltip.
pub fn metric<T>(ui: &mut Ui, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
    let response = ui.add(Label::new(metric_text(m, format)).wrap_mode(TextWrapMode::Extend));
    if let Some(note) = &m.note {
        response.on_hover_text(note.to_string());
    }
}

/// Janela baixa, como em 1440p com escala de 150%: linhas e gráficos ficam menores para caber mais.
pub fn compact(ui: &Ui) -> bool {
    ui.ctx().content_rect().height() < 1000.0
}

/// Lista de [`field`] e [`text`], sem espaço entre as linhas.
pub fn fields(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        rows(ui);
    });
}

/// Rótulo à esquerda, valor à direita e um traço embaixo. O valor quebra em linhas se for longo.
fn field_row(ui: &mut Ui, label: &str, value: RichText, note: Option<String>) {
    let pad = if compact(ui) { 4.5 } else { 7.0 };
    let start = ui.cursor().min;
    let width = ui.available_width();
    let font = FontId::proportional(14.0);
    let wanted = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::WHITE).size().x;
    let label_width = wanted.min(width * 0.6);
    let area =
        |left: f32, right: f32| Rect::from_min_max(pos2(left, start.y + pad), pos2(right, f32::INFINITY));

    let left = area(start.x, start.x + label_width + 1.0);
    let mut child = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
    child.add(Label::new(RichText::new(label).weak()).wrap());
    let mut bottom = child.min_rect().bottom();

    let right = area(start.x + label_width + 14.0, start.x + width);
    let mut child = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Max)));
    let response = child.add(Label::new(value).wrap());
    if let Some(note) = note {
        response.on_hover_text(note);
    }
    bottom = bottom.max(child.min_rect().bottom()) + pad;

    ui.painter().hline(start.x..=start.x + width, bottom, Stroke::new(1.0, palette(ui).line));
    ui.allocate_rect(Rect::from_min_max(start, pos2(start.x + width, bottom)), Sense::hover());
}

pub fn field<T>(ui: &mut Ui, label: &str, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
    field_row(ui, label, metric_text(m, format), m.note.as_ref().map(ToString::to_string));
}

pub fn field_text(ui: &mut Ui, label: &str, m: &Metric<impl Display>) {
    field(ui, label, m, ToString::to_string);
}

pub fn text(ui: &mut Ui, label: &str, value: impl Display) {
    field_row(ui, label, bold(value.to_string()), None);
}

pub fn missing(ui: &mut Ui, label: &str, reason: &str) {
    field_row(ui, label, RichText::new("N/A").weak().underline(), Some(reason.to_owned()));
}

// Cabeçalho e controles

/// Título da aba e, à direita, os controles dela. Em janelas estreitas os controles vão para baixo.
pub fn header(ui: &mut Ui, title: &str, subtitle: &str, controls: impl FnOnce(&mut Ui)) {
    let titles = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add(Label::new(bold(title).size(26.0)).wrap());
        if !subtitle.is_empty() {
            muted(ui, subtitle);
        }
    };
    // A largura dos controles é a do quadro anterior.
    let key = ui.make_persistent_id("header-controls");
    let wanted: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
    let width = ui.available_width();
    let used = if wanted + 300.0 <= width {
        let start = ui.cursor().min;
        let left = Rect::from_min_size(start, vec2(width - wanted - 24.0, f32::INFINITY));
        let mut child = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
        titles(&mut child);
        let height = child.min_rect().height().max(40.0);
        let right = Rect::from_min_size(pos2(start.x + width - wanted, start.y), vec2(wanted, height));
        let layout = Layout::left_to_right(Align::Center);
        let mut child = ui.new_child(UiBuilder::new().id_salt("controls").max_rect(right).layout(layout));
        controls(&mut child);
        let used = child.min_rect().width();
        ui.allocate_rect(Rect::from_min_size(start, vec2(width, height)), Sense::hover());
        used
    } else {
        ui.scope(titles);
        ui.add_space(4.0);
        ui.horizontal(controls).response.rect.width()
    };
    if (used - wanted).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, used));
        ui.ctx().request_repaint();
    }
    ui.add_space(GAP - 6.0);
}

/// Escolha entre poucas opções, em uma faixa só.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, options: &[(T, String)]) {
    let p = palette(ui);
    egui::Frame::new().fill(p.panel).corner_radius(10).inner_margin(4).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (value, label) in options {
                let on = current == value;
                let text = if on { bold(label) } else { RichText::new(label).color(p.muted) };
                let fill = if on { p.button_hover } else { Color32::TRANSPARENT };
                let button = egui::Button::selectable(on, text).fill(fill).corner_radius(7);
                if ui.add(button.min_size(vec2(0.0, 28.0))).clicked() {
                    *current = *value;
                }
            }
        });
    });
}

/// Botão da ação principal da aba.
pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    let p = palette(ui);
    ui.add(egui::Button::new(bold(label).color(p.on_tone)).fill(p.blue.solid).min_size(vec2(0.0, 32.0)))
}

pub fn button(ui: &mut Ui, label: &str) -> Response {
    ui.add(egui::Button::new(label).min_size(vec2(0.0, 32.0)))
}

// Cartões

/// Cartão que ocupa a largura disponível.
pub fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let fill = palette(ui).panel;
    egui::Frame::new().fill(fill).corner_radius(14).inner_margin(CARD_MARGIN).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
    ui.add_space(GAP - ui.spacing().item_spacing.y);
}

/// Quantas colunas de pelo menos `min_width` cabem em `width`, de 1 a `max`.
fn columns_in(width: f32, min_width: f32, max: usize) -> usize {
    (((width + GAP) / (min_width + GAP)) as usize).clamp(1, max.max(1))
}

pub fn columns_for(ui: &Ui, min_width: f32, max: usize) -> usize {
    columns_in(ui.available_width(), min_width, max)
}

/// Colunas para `count` cartões em linhas cheias: 4 cartões ficam em 4, 2 ou 1 colunas, e não em 3 + 1.
fn even_columns(width: f32, min_width: f32, count: usize) -> usize {
    let fit = columns_in(width, min_width, count);
    count.div_ceil(count.div_ceil(fit).max(1)).max(1)
}

/// Cartões em linhas, todos com a altura do maior da linha. `weights` dá a largura relativa de cada
/// um enquanto couberem todos em uma linha. Se as linhas não fecharem, vira [`masonry`].
pub fn cards(
    ui: &mut Ui,
    id: &str,
    min_width: f32,
    weights: &[f32],
    mut content: impl FnMut(&mut Ui, usize),
) {
    let count = weights.len();
    if count == 0 {
        return;
    }
    let width = ui.available_width();
    let columns = even_columns(width, min_width, count);
    // Uma última linha incompleta deixaria um buraco: aí os cartões se empilham em colunas.
    if !count.is_multiple_of(columns) {
        return masonry(ui, id, min_width, count, content);
    }
    let key = ui.make_persistent_id(("cards", id));
    // Alturas do quadro anterior: o fundo é desenhado antes de se conhecer o conteúdo.
    let last: Vec<f32> = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut heights = vec![0.0_f32; count];
    let fill = palette(ui).panel;
    let margin = CARD_MARGIN.sum();
    for first in (0..count).step_by(columns) {
        let row = first..(first + columns).min(count);
        let tallest = row.clone().filter_map(|i| last.get(i)).copied().fold(0.0, f32::max);
        let usable = width - GAP * (columns - 1) as f32;
        let total: f32 = if columns == count { weights.iter().sum() } else { columns as f32 };
        let start = ui.cursor().min;
        let mut x = start.x;
        let mut bottom = start.y;
        for i in row {
            let share = if columns == count { weights[i] } else { 1.0 };
            let w = usable * share / total;
            let rect = Rect::from_min_size(pos2(x, start.y), vec2(w, f32::INFINITY));
            let mut child = ui.new_child(
                UiBuilder::new().id_salt((id, i)).max_rect(rect).layout(Layout::top_down(Align::Min)),
            );
            let frame = egui::Frame::new().fill(fill).corner_radius(14).inner_margin(CARD_MARGIN);
            frame.show(&mut child, |ui| {
                ui.set_width(w - margin.x);
                ui.set_min_height(tallest);
                heights[i] = ui.scope(|ui| content(ui, i)).response.rect.height();
            });
            bottom = bottom.max(child.min_rect().bottom());
            x += w + GAP;
        }
        ui.allocate_rect(Rect::from_min_max(start, pos2(start.x + width, bottom)), Sense::hover());
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
    let changed = last.len() != count || last.iter().zip(&heights).any(|(a, b)| (a - b).abs() > 0.5);
    if changed {
        ui.data_mut(|d| d.insert_temp(key, heights));
        ui.ctx().request_repaint();
    }
}

/// Distribui `count` cartões de alturas diferentes em colunas, cada um na mais curta.
///
/// As alturas são as do quadro anterior, então o arranjo se acerta no quadro seguinte.
pub fn masonry(ui: &mut Ui, id: &str, min_width: f32, count: usize, mut content: impl FnMut(&mut Ui, usize)) {
    let columns = columns_for(ui, min_width, count);
    let key = ui.make_persistent_id(("masonry", id));
    let last: Vec<f32> = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut used = vec![0.0_f32; columns];
    let mut placed = vec![Vec::new(); columns];
    for i in 0..count {
        let shortest = (0..columns).min_by(|a, b| used[*a].total_cmp(&used[*b])).unwrap_or(0);
        used[shortest] += last.get(i).copied().unwrap_or(1.0);
        placed[shortest].push(i);
    }
    let mut heights = vec![0.0; count];
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.columns(columns, |cols| {
            for (ui, list) in cols.iter_mut().zip(&placed) {
                ui.spacing_mut().item_spacing.x = 8.0;
                for &i in list {
                    let start = ui.cursor().top();
                    card(ui, |ui| content(ui, i));
                    heights[i] = ui.cursor().top() - start;
                }
            }
        });
    });
    if heights != last {
        ui.data_mut(|d| d.insert_temp(key, heights));
        ui.ctx().request_repaint();
    }
}

/// Entrega ao conteúdo a altura que sobra na janela, para os gráficos crescerem. O conteúdo devolve
/// quanto dessa sobra usou.
pub fn stretch(ui: &mut Ui, id: &str, content: impl FnOnce(&mut Ui, f32) -> f32) {
    // O que já foi desenhado na aba, como o título, também ocupa a janela.
    let above = ui.cursor().top() - ui.max_rect().top();
    let viewport = ui.clip_rect().height() - 2.0 * GAP - 4.0 - above;
    let key = ui.make_persistent_id(("stretch", id));
    // Altura do conteúdo sem a sobra, medida no quadro anterior.
    let fixed: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(f32::INFINITY);
    let extra = (viewport - fixed).max(0.0);
    let top = ui.cursor().top();
    let used = content(ui, extra);
    let natural = ui.cursor().top() - top - used;
    if (natural - fixed).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, natural));
        ui.ctx().request_repaint();
    }
}

/// Número em destaque: rótulo, valor e um detalhe embaixo.
pub fn kpi<T>(ui: &mut Ui, label: &str, m: &Metric<T>, format: impl FnOnce(&T) -> String, detail: &str) {
    ui.spacing_mut().item_spacing.y = 1.0;
    muted(ui, label);
    let response = ui.add(Label::new(metric_text(m, format).size(25.0)).truncate());
    if let Some(note) = &m.note {
        response.on_hover_text(note.to_string());
    }
    ui.add(Label::new(RichText::new(detail).weak().size(12.5)).truncate());
}

/// Barra fina de proporção.
pub fn bar(ui: &mut Ui, fraction: Option<f64>, height: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, radius, palette(ui).background);
    if let Some(f) = fraction.filter(|f| f.is_finite() && *f > 0.0) {
        let mut filled = rect;
        filled.set_width((rect.width() * f.min(1.0) as f32).max(height));
        ui.painter().rect_filled(filled, radius, color);
    }
}

/// Gráfico de área. Sem `range`, a escala se ajusta aos dados.
pub fn sparkline(
    ui: &mut Ui,
    data: &[f32],
    range: Option<(f32, f32)>,
    size: Vec2,
    capacity: usize,
    color: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, CornerRadius::same(8), palette(ui).background);
    let (min, max) = range.unwrap_or_else(|| {
        let (lo, hi) = data.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        // Uma folga evita que ruído mínimo pareça um pico.
        let pad = ((hi - lo) * 0.15).max(hi.abs() * 0.02).max(0.001);
        (lo - pad, hi + pad)
    });
    if data.len() < 2 || max <= min {
        return response;
    }
    // A amostra mais nova fica na borda direita.
    let step = rect.width() / (capacity.max(2) - 1) as f32;
    let x = |i: usize| rect.right() - (data.len() - 1 - i) as f32 * step;
    let inner = rect.shrink2(vec2(0.0, 2.0));
    let y = |v: f32| inner.bottom() - ((v - min) / (max - min)).clamp(0.0, 1.0) * inner.height();
    let points: Vec<_> = data.iter().enumerate().map(|(i, v)| pos2(x(i), y(*v))).collect();
    let fill = color.gamma_multiply(0.18);
    let mut mesh = egui::Mesh::default();
    for p in &points {
        mesh.colored_vertex(*p, fill);
        mesh.colored_vertex(pos2(p.x, rect.bottom()), fill);
    }
    for i in 0..points.len() as u32 - 1 {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(points, Stroke::new(1.5, color)));
    response
}

// Tabela

/// Uma célula de [`table`].
#[derive(Default)]
pub struct Cell {
    pub text: String,
    pub color: Option<Color32>,
    pub bold: bool,
    pub note: Option<String>,
}

impl Cell {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }

    pub fn bold(text: impl Into<String>) -> Self {
        Self { bold: true, ..Self::new(text) }
    }

    pub fn metric<T>(m: &Metric<T>, format: impl FnOnce(&T) -> String) -> Self {
        let text = m.value.as_ref().map_or_else(|| "N/A".to_owned(), format);
        Self { text, note: m.note.as_ref().map(ToString::to_string), ..Default::default() }
    }
}

/// Tabela com traços entre as linhas. As colunas têm a largura do conteúdo e dividem a sobra; se não
/// couberem, a tabela rola na horizontal.
pub fn table(ui: &mut Ui, id: &str, headers: &[&str], rows: &[Vec<Cell>]) {
    const COLUMN_GAP: f32 = 12.0;
    const ROW: f32 = 33.0;
    let p = palette(ui);
    let mut widths: Vec<f32> =
        headers.iter().map(|h| text_width(ui, h, FontId::proportional(14.0))).collect();
    for row in rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            let font = if cell.bold { bold_font(14.0) } else { FontId::proportional(14.0) };
            *w = w.max(text_width(ui, &cell.text, font));
        }
    }
    let content = widths.iter().map(|w| w + COLUMN_GAP).sum::<f32>();
    let spare = ((ui.available_width() - content) / widths.len().max(1) as f32).max(0.0);
    for w in &mut widths {
        *w += COLUMN_GAP + spare;
    }
    let width: f32 = widths.iter().sum();
    egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let header: Vec<Cell> =
            headers.iter().map(|h| Cell { color: Some(p.muted), ..Cell::new(*h) }).collect();
        for (n, row) in std::iter::once(&header).chain(rows).enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
            if n < rows.len() {
                ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
            }
            let mut x = rect.left();
            for (cell, w) in row.iter().zip(&widths) {
                let area = Rect::from_min_size(pos2(x, rect.top()), vec2(*w, ROW));
                x += w;
                let text = if cell.bold { bold(&cell.text) } else { RichText::new(&cell.text) };
                let text = match cell.color {
                    Some(color) => text.color(color),
                    None => text,
                };
                let layout = Layout::left_to_right(Align::Center);
                let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(layout));
                let response = child.add(Label::new(text).wrap_mode(TextWrapMode::Extend));
                if let Some(note) = &cell.note {
                    response.on_hover_text(note);
                }
            }
        }
    });
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fill_the_rows() {
        assert_eq!(even_columns(1000.0, 200.0, 4), 4);
        assert_eq!(even_columns(700.0, 200.0, 4), 2, "3 + 1 vira 2 + 2");
        assert_eq!(even_columns(300.0, 200.0, 4), 1);
        assert_eq!(even_columns(100.0, 200.0, 1), 1);
    }
}
