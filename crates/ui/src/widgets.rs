//! Peças reutilizadas pelas abas.

use corez_core::Metric;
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
        response.on_hover_text(note);
    }
}

pub fn field<T>(ui: &mut Ui, label: &str, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
    ui.label(RichText::new(label).weak());
    metric_label(ui, m, format, egui::TextWrapMode::Wrap);
    ui.end_row();
}

pub fn field_text(ui: &mut Ui, label: &str, m: &Metric<String>) {
    field(ui, label, m, String::clone);
}

pub fn text(ui: &mut Ui, label: &str, value: impl Into<String>) {
    ui.label(RichText::new(label).weak());
    ui.add(egui::Label::new(RichText::new(value).strong()).wrap());
    ui.end_row();
}

pub fn mhz(v: &f64) -> String {
    format!("{v:.0} MHz")
}

pub fn watts(v: &f64) -> String {
    format!("{v:.1} W")
}

pub fn celsius(v: &f64) -> String {
    format!("{v:.1} °C")
}

pub fn percent(v: &f64) -> String {
    format!("{v:.1} %")
}

/// MiB em GiB quando passa de 1 GiB.
pub fn mib(v: &f64) -> String {
    if *v >= 1024.0 { format!("{:.2} GiB", v / 1024.0) } else { format!("{v:.0} MiB") }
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
    ui.add(
        egui::ProgressBar::new(fraction.clamp(0.0, 1.0) as f32)
            .text(label)
            .fill(accent(ui).gamma_multiply(0.6)),
    );
}
