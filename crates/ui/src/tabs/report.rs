use std::{path::PathBuf, sync::Arc};

use bira_pc_monitor_core::{
    Snapshot,
    bench::BenchResult,
    i18n::{language, tr},
    report::{Document, Section},
    t,
};
use eframe::egui::{self, Ui, vec2};

use crate::{
    export::{self, Format},
    widgets::{
        Cell, button, card, fields, header, masonry, missing, muted, primary_button, table, text, title,
    },
};

/// O relatório é uma fotografia: a página e os arquivos usam os mesmos dados.
struct Frozen {
    snapshot: Arc<Snapshot>,
    bench: Option<BenchResult>,
    document: Document,
}

pub struct ReportState {
    frozen: Option<Frozen>,
    dir: String,
    saved: Option<Result<PathBuf, String>>,
}

impl Default for ReportState {
    fn default() -> Self {
        Self { frozen: None, dir: export::default_dir(), saved: None }
    }
}

impl ReportState {
    /// Ao sair da página, para que a próxima visita traga dados novos.
    pub fn clear(&mut self) {
        self.frozen = None;
        self.saved = None;
    }
}

pub fn show(ui: &mut Ui, current: &Arc<Snapshot>, bench: Option<&BenchResult>, state: &mut ReportState) {
    let ReportState { frozen, dir, saved } = state;
    let report = frozen.get_or_insert_with(|| Frozen {
        snapshot: current.clone(),
        bench: bench.cloned(),
        document: Document::new(current, bench),
    });

    if report.document.language != language() {
        report.document = Document::new(&report.snapshot, report.bench.as_ref());
    }

    let mut refresh = false;
    let mut export = None;
    header(ui, &report.document.title, &report.document.subtitle, |ui| {
        refresh = button(ui, tr("Atualizar dados")).clicked();
        for format in Format::ALL {
            let clicked = match format {
                Format::Pdf => primary_button(ui, format.label()).clicked(),
                Format::Json => button(ui, format.label()).clicked(),
            };
            if clicked {
                export = Some(format);
            }
        }
    });
    if let Some(format) = export {
        let result = export::save(dir, format, &report.snapshot, report.bench.as_ref());
        *saved = Some(result.map_err(|e| format!("{e:#}")));
    }
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(31.0);
            ui.weak(tr("Salvar em"));
            let width = 420.0_f32.min(ui.available_width());
            ui.add(egui::TextEdit::singleline(dir).desired_width(width).margin(vec2(8.0, 6.0)));
        });
        match saved {
            Some(Ok(path)) => {
                let mut failed = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(t!("Relatório salvo em {0}", path.display().to_string()).to_string());
                    if ui.button(tr("Abrir")).clicked() {
                        failed = export::open(path).err();
                    }
                });
                if let Some(e) = failed {
                    *saved = Some(Err(format!("{e:#}")));
                }
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e.as_str());
            }
            None => {}
        }
    });

    let doc = &report.document;
    masonry(ui, "report", 520.0, doc.sections.len(), |ui, i| show_section(ui, i, &doc.sections[i]));
    if refresh {
        state.clear();
    }
}

fn show_section(ui: &mut Ui, index: usize, s: &Section) {
    title(ui, &s.title, "");
    fields(ui, |ui| {
        for f in &s.fields {
            match &f.value {
                Ok(v) => text(ui, &f.label, v),
                Err(reason) => missing(ui, &f.label, reason),
            }
        }
    });
    for (n, t) in s.tables.iter().enumerate() {
        ui.add_space(8.0);
        let cells = |row: &Vec<String>| row.iter().map(Cell::new).collect();
        table(ui, &format!("report-{index}-{n}"), &t.headers, &t.rows.iter().map(cells).collect::<Vec<_>>());
    }
    for note in &s.notes {
        muted(ui, note);
    }
}
