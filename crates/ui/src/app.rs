use std::{path::PathBuf, sync::Arc, time::Duration};

use corez_core::{Command, Monitor, Snapshot, SysRoot};
use eframe::egui::{self, RichText};

use crate::{
    export::{self, Format},
    screenshots::Screenshots,
    tabs::{self, State, Tab},
};

const INTERVALS: [(&str, u64); 4] = [("500 ms", 500), ("1 s", 1000), ("2 s", 2000), ("5 s", 5000)];

pub struct App {
    monitor: Monitor,
    snapshot: Option<Arc<Snapshot>>,
    fatal: Option<String>,
    tab: Tab,
    state: State,
    interval_ms: u64,
    paused: bool,
    export_dir: String,
    status: Option<Result<PathBuf, String>>,
    screenshots: Option<Screenshots>,
}

impl App {
    pub fn new(ctx: &egui::Context, screenshots: Option<PathBuf>) -> anyhow::Result<Self> {
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(9.0, 4.0);
            style.interaction.tooltip_delay = 0.15;
            style.visuals.weak_text_alpha = 0.8;
        });
        let interval_ms = if screenshots.is_some() { 500 } else { 1000 };
        let repaint = ctx.clone();
        let monitor = Monitor::spawn(SysRoot::default(), Duration::from_millis(interval_ms), move || {
            repaint.request_repaint();
        })?;
        Ok(Self {
            monitor,
            snapshot: None,
            fatal: None,
            tab: Tab::Cpu,
            state: State::default(),
            interval_ms,
            paused: false,
            export_dir: export::default_dir(),
            status: None,
            screenshots: screenshots.map(Screenshots::new),
        })
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for tab in Tab::ALL {
                ui.selectable_value(&mut self.tab, tab, RichText::new(tab.label()).size(14.0));
            }
        });
        ui.horizontal(|ui| {
            let label = INTERVALS.iter().find(|(_, ms)| *ms == self.interval_ms).map_or("", |(l, _)| l);
            egui::ComboBox::from_id_salt("intervalo").selected_text(format!("Atualizar: {label}")).show_ui(
                ui,
                |ui| {
                    for (label, ms) in INTERVALS {
                        if ui.selectable_value(&mut self.interval_ms, ms, label).clicked() {
                            self.monitor.send(Command::SetInterval(Duration::from_millis(ms)));
                        }
                    }
                },
            );
            let pause = if self.paused { "Continuar" } else { "Pausar" };
            if ui.button(pause).clicked() {
                self.paused = !self.paused;
                self.monitor.send(Command::SetPaused(self.paused));
            }
            ui.add_enabled_ui(self.snapshot.is_some(), |ui| {
                ui.menu_button("Exportar relatório", |ui| self.export_menu(ui));
            });
        });
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        ui.label("Pasta de destino");
        ui.add(egui::TextEdit::singleline(&mut self.export_dir).desired_width(260.0));
        for format in Format::ALL {
            if ui.button(format.label()).clicked() {
                self.save_report(format);
                ui.close();
            }
        }
    }

    fn save_report(&mut self, format: Format) {
        if let Some(s) = &self.snapshot {
            let result = export::save(&self.export_dir, format, s, self.state.bench.result());
            self.status = Some(result.map_err(|e| format!("{e:#}")));
        }
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(s) = &self.snapshot {
                let time = s.taken_at.get(11..19).unwrap_or_default();
                ui.weak(format!("Última leitura às {time}, coletada em {:.1} ms", s.collect_ms));
                if self.paused {
                    ui.colored_label(ui.visuals().warn_fg_color, "Pausado");
                }
                if !s.errors.is_empty() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("⚠ {} falha(s) de coleta", s.errors.len()),
                    )
                    .on_hover_text(s.errors.join("\n"));
                }
            }
            match &self.status {
                Some(Ok(path)) => {
                    ui.label(format!("Relatório salvo em {}", path.display()));
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                None => {}
            }
        });
    }
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(s) = self.monitor.latest() {
            self.snapshot = Some(s);
            if let Some(shots) = &mut self.screenshots {
                shots.on_snapshot();
            }
        }
        if let Some(e) = self.monitor.startup_error() {
            self.fatal = Some(e.to_string());
        }
        if let Some(table) = self.state.poll_smbios() {
            self.monitor.send(Command::LoadSmbios(table));
        }
        self.state.bench.poll();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(shots) = &mut self.screenshots {
            shots.update(ui.ctx());
            self.tab = shots.tab();
        }
        egui::Panel::top("barra").show(ui, |ui| {
            ui.add_space(4.0);
            self.toolbar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(e) = &self.fatal {
                ui.colored_label(ui.visuals().error_fg_color, format!("A coleta não pôde começar: {e}"));
                return;
            }
            let Some(snapshot) = self.snapshot.clone() else {
                ui.centered_and_justified(|ui| ui.spinner());
                return;
            };
            egui::ScrollArea::vertical().id_salt(self.tab.label()).auto_shrink(false).show(
                ui,
                |ui| match self.tab {
                    Tab::Cpu => tabs::cpu::show(ui, &snapshot, &mut self.state),
                    Tab::Caches => tabs::caches::show(ui, &snapshot),
                    Tab::Mainboard => tabs::mainboard::show(ui, &snapshot),
                    Tab::Memory => tabs::memory::show(ui, &snapshot, &mut self.state),
                    Tab::Spd => tabs::spd::show(ui, &snapshot, &mut self.state),
                    Tab::Graphics => tabs::graphics::show(ui, &snapshot, &mut self.state),
                    Tab::Sensors => {
                        if tabs::sensors::show(ui, &snapshot, &mut self.state) {
                            self.monitor.send(Command::ResetStats);
                        }
                    }
                    Tab::Bench => {
                        if let Some(format) = tabs::bench::show(ui, &snapshot, &mut self.state.bench) {
                            self.save_report(format);
                        }
                    }
                },
            );
        });
    }
}
