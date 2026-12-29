use std::{path::PathBuf, sync::Arc};

use bira_pc_monitor_core::{
    Snapshot,
    bench::BenchResult,
    i18n::{language, tr},
    report::{Document, Field, Section, Table},
    t,
};
use eframe::egui::{self, RichText, Sense, Ui};

use crate::{
    export::{self, Format},
    widgets::{columns_for, masonry, section},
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
    ui.horizontal_wrapped(|ui| {
        for format in Format::ALL {
            if ui.button(format.label()).clicked() {
                let result = export::save(dir, format, &report.snapshot, report.bench.as_ref());
                *saved = Some(result.map_err(|e| format!("{e:#}")));
            }
        }
        ui.weak(tr("em"));
        ui.add(egui::TextEdit::singleline(dir).desired_width(260.0));
        refresh = ui.button(tr("Atualizar dados")).clicked();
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
    ui.add_space(6.0);

    let doc = &report.document;
    ui.label(RichText::new(&doc.title).size(20.0).strong());
    ui.weak(&doc.subtitle);
    ui.add_space(6.0);
    masonry(ui, "report", 560.0, doc.sections.len(), |ui, i| {
        let s = &doc.sections[i];
        section(ui, &s.title, |ui| show_section(ui, i, s));
    });
    if refresh {
        state.clear();
    }
}

fn show_section(ui: &mut Ui, index: usize, s: &Section) {
    // Valores longos não cabem em meia coluna. O nome do componente vem sempre no topo.
    let is_long = |f: &&Field| f.value.as_ref().is_ok_and(|v| v.chars().count() > 38);
    let (top, rest) = s.fields.split_at(s.fields.iter().take_while(|f| f.label == tr("Nome")).count());
    let (long, short): (Vec<&Field>, Vec<&Field>) = rest.iter().partition(is_long);
    if !top.is_empty() {
        fields(ui, &format!("report-{index}-top"), &top.iter().collect::<Vec<_>>());
    }
    if !short.is_empty() {
        let columns = columns_for(ui, 260.0, 2);
        let half = short.len().div_ceil(columns);
        ui.columns(columns, |col| {
            for (c, part) in short.chunks(half).enumerate() {
                fields(&mut col[c], &format!("report-{index}-{c}"), part);
            }
        });
    }
    if !long.is_empty() {
        fields(ui, &format!("report-{index}-long"), &long);
    }
    for (n, t) in s.tables.iter().enumerate() {
        ui.add_space(4.0);
        table(ui, &format!("report-{index}-table-{n}"), t);
    }
    for note in &s.notes {
        ui.label(note);
    }
}

fn fields(ui: &mut Ui, id: &str, list: &[&Field]) {
    crate::widgets::fields(ui, id, |ui| {
        for f in list {
            match &f.value {
                Ok(v) => crate::widgets::text(ui, &f.label, v),
                Err(reason) => {
                    ui.label(RichText::new(&f.label).weak());
                    ui.add(egui::Label::new(RichText::new("N/A").weak().underline()).sense(Sense::hover()))
                        .on_hover_text(reason);
                    ui.end_row();
                }
            }
        }
    });
}

fn table(ui: &mut Ui, id: &str, t: &Table) {
    egui::Grid::new(id).striped(true).num_columns(t.headers.len()).spacing([22.0, 5.0]).show(ui, |ui| {
        for h in &t.headers {
            ui.label(RichText::new(*h).weak());
        }
        ui.end_row();
        for row in &t.rows {
            for cell in row {
                ui.label(cell);
            }
            ui.end_row();
        }
    });
}
