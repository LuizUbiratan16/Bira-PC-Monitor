//! Peças reutilizadas pelas abas.

use std::fmt::Display;

use bira_pc_monitor_core::Metric;
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

pub fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(86, 168, 245) } else { Color32::from_rgb(20, 98, 176) }
}

/// Bloco com título e borda, como os grupos do CPU-Z.
pub fn section(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style()).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong().color(accent(ui)));
        ui.add_space(4.0);
        content(ui);
    });
    ui.add_space(6.0);
}

/// Grade de duas colunas para [`field`] e [`text`].
pub fn fields(ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([14.0, 5.0]).min_col_width(112.0).show(ui, rows);
}

/// Valor de uma métrica em uma linha; se faltar, "N/A" com o motivo no tooltip.
pub fn metric<T>(ui: &mut Ui, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
    metric_label(ui, m, format, egui::TextWrapMode::Extend);
}

fn metric_label<T>(ui: &mut Ui, m: &Metric<T>, format: impl FnOnce(&T) -> String, wrap: egui::TextWrapMode) {
    let response = match &m.value {
        Some(v) => ui.add(egui::Label::new(RichText::new(format(v)).strong()).wrap_mode(wrap)),
        None => ui.add(egui::Label::new(RichText::new("N/A").weak().underline()).sense(Sense::hover())),
    };
    if let Some(note) = &m.note {
        response.on_hover_text(note.to_string());
    }
}

pub fn field<T>(ui: &mut Ui, label: &str, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
    ui.label(RichText::new(label).weak());
    metric_label(ui, m, format, egui::TextWrapMode::Wrap);
    ui.end_row();
}

pub fn field_text(ui: &mut Ui, label: &str, m: &Metric<impl Display>) {
    field(ui, label, m, ToString::to_string);
}

pub fn text(ui: &mut Ui, label: &str, value: impl Display) {
    ui.label(RichText::new(label).weak());
    ui.add(egui::Label::new(RichText::new(value.to_string()).strong()).wrap());
    ui.end_row();
}

/// Gráfico de área. Sem `range`, a escala se ajusta aos dados.
pub fn sparkline(
    ui: &mut Ui,
    data: &[f32],
    range: Option<(f32, f32)>,
    size: Vec2,
    capacity: usize,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius::same(3), ui.visuals().extreme_bg_color);
    let color = accent(ui);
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
    let fill = color.gamma_multiply(0.22);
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

/// Barra de uso com o texto à direita.
pub fn usage_bar(ui: &mut Ui, fraction: f64, label: String) {
    // O texto escuro do tema claro precisa de um fundo mais suave.
    let strength = if ui.visuals().dark_mode { 0.6 } else { 0.3 };
    ui.add(
        egui::ProgressBar::new(fraction.clamp(0.0, 1.0) as f32)
            .text(label)
            .fill(accent(ui).gamma_multiply(strength)),
    );
}

// Layout responsivo: o número de colunas sai da largura, e os gráficos ocupam a altura que sobra.

/// Quantas colunas de pelo menos `min_width` cabem agora, de 1 a `max`.
pub fn columns_for(ui: &Ui, min_width: f32, max: usize) -> usize {
    let gap = ui.spacing().item_spacing.x;
    (((ui.available_width() + gap) / (min_width + gap)) as usize).clamp(1, max.max(1))
}

/// Altura visível que falta preencher. Só vale no `Ui` de topo da aba, e não muda com a rolagem.
pub fn remaining_height(ui: &Ui) -> f32 {
    ui.clip_rect().height() - (ui.cursor().top() - ui.max_rect().top())
}

/// Distribui `count` cartões em colunas, cada um na mais curta. Devolve a altura ocupada.
///
/// As alturas são as do quadro anterior, então o arranjo se acerta no quadro seguinte.
pub fn masonry(
    ui: &mut Ui,
    id: &str,
    min_width: f32,
    count: usize,
    mut card: impl FnMut(&mut Ui, usize),
) -> f32 {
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
    let top = ui.cursor().top();
    ui.columns(columns, |cols| {
        for (ui, list) in cols.iter_mut().zip(&placed) {
            for &i in list {
                let start = ui.cursor().top();
                card(ui, i);
                heights[i] = ui.cursor().top() - start;
            }
        }
    });
    if heights != last {
        ui.data_mut(|d| d.insert_temp(key, heights));
        ui.ctx().request_repaint();
    }
    ui.cursor().top() - top
}

/// Um cartão principal e dois menores: três colunas em telas largas, o principal sobre os outros
/// dois em telas médias, e tudo empilhado nas estreitas.
pub fn lead_and_two(
    ui: &mut Ui,
    lead: impl FnOnce(&mut Ui),
    second: impl FnOnce(&mut Ui),
    third: impl FnOnce(&mut Ui),
) {
    match columns_for(ui, 420.0, 3) {
        3 => ui.columns(3, |col| {
            lead(&mut col[0]);
            second(&mut col[1]);
            third(&mut col[2]);
        }),
        2 => {
            lead(ui);
            ui.columns(2, |col| {
                second(&mut col[0]);
                third(&mut col[1]);
            });
        }
        _ => {
            lead(ui);
            second(ui);
            third(ui);
        }
    }
}

/// Duas grades de campos, lado a lado se couberem.
pub fn pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    if columns_for(ui, 250.0, 2) == 2 {
        ui.columns(2, |col| {
            left(&mut col[0]);
            right(&mut col[1]);
        });
    } else {
        left(ui);
        ui.add_space(5.0);
        right(ui);
    }
}
