use std::{path::PathBuf, sync::Arc, time::Duration};

use bira_pc_monitor_core::{
    CollectError, Command, Monitor, Platform, Snapshot,
    i18n::{self, Language, Text, number, tr},
    t,
};
use eframe::egui::{self, RichText};

#[cfg(target_os = "linux")]
use crate::system_theme::SystemTheme;
use crate::{
    screenshots::Screenshots,
    settings::{Settings, Theme},
    tabs::{self, State, Tab},
};

const INTERVALS: [(&str, u64); 4] = [("500 ms", 500), ("1 s", 1000), ("2 s", 2000), ("5 s", 5000)];

pub struct App {
    monitor: Monitor,
    snapshot: Option<Arc<Snapshot>>,
    fatal: Option<CollectError>,
    tab: Tab,
    state: State,
    interval_ms: u64,
    paused: bool,
    /// Em uso agora; pode ter vindo da linha de comando em vez do arquivo.
    settings: Settings,
    config: Option<PathBuf>,
    settings_error: Option<Text>,
    #[cfg(target_os = "linux")]
    system_theme: SystemTheme,
    screenshots: Option<Screenshots>,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        settings: Settings,
        config: Option<PathBuf>,
        screenshots: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        ctx.set_theme(settings.theme.preference());
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(9.0, 4.0);
            style.interaction.tooltip_delay = 0.15;
            style.visuals.weak_text_alpha = 0.8;
        });
        let interval_ms = if screenshots.is_some() { 500 } else { 1000 };
        let repaint = ctx.clone();
        let monitor = Monitor::spawn(Platform::default(), Duration::from_millis(interval_ms), move || {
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
            settings,
            config,
            settings_error: None,
            #[cfg(target_os = "linux")]
            system_theme: SystemTheme::watch(ctx),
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
            egui::ComboBox::from_id_salt("intervalo")
                .selected_text(t!("Atualizar: {0}", (*label).to_owned()).to_string())
                .show_ui(ui, |ui| {
                    for (label, ms) in INTERVALS {
                        if ui.selectable_value(&mut self.interval_ms, ms, label).clicked() {
                            self.monitor.send(Command::SetInterval(Duration::from_millis(ms)));
                        }
                    }
                });
            let pause = if self.paused { tr("Continuar") } else { tr("Pausar") };
            if ui.button(pause).clicked() {
                self.paused = !self.paused;
                self.monitor.send(Command::SetPaused(self.paused));
            }
            self.settings_menu(ui);
        });
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui) {
        let before = self.settings;
        ui.menu_button(tr("Configurações"), |ui| {
            ui.weak(tr("Tema"));
            for theme in Theme::ALL {
                ui.radio_value(&mut self.settings.theme, theme, theme.label());
            }
            ui.separator();
            ui.weak(tr("Idioma"));
            ui.radio_value(&mut self.settings.language, None, tr("Padrão do sistema"));
            for language in Language::ALL {
                ui.radio_value(&mut self.settings.language, Some(language), language.native_name());
            }
        });
        if self.settings != before {
            self.apply_settings(ui.ctx(), before);
        }
        if let Some(e) = &self.settings_error {
            ui.colored_label(ui.visuals().error_fg_color, e.to_string());
        }
    }

    fn apply_settings(&mut self, ctx: &egui::Context, before: Settings) {
        ctx.set_theme(self.settings.theme.preference());
        i18n::set_language(self.settings.language());
        // Só o que mudou vai para o arquivo: --lang e --theme valem apenas nesta execução.
        let mut saved = Settings::load(self.config.as_deref());
        if self.settings.theme != before.theme {
            saved.theme = self.settings.theme;
        }
        if self.settings.language != before.language {
            saved.language = self.settings.language;
        }
        self.settings_error = saved
            .save(self.config.as_deref())
            .err()
            .map(|e| t!("não foi possível salvar as configurações: {0}", e.to_string()));
        ctx.request_repaint();
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(s) = &self.snapshot {
                let time = s.taken_at.get(11..19).unwrap_or_default();
                ui.weak(
                    t!("Última leitura às {0}, coletada em {1} ms", time.to_owned(), number(s.collect_ms, 1))
                        .to_string(),
                );
                if self.paused {
                    ui.colored_label(ui.visuals().warn_fg_color, tr("Pausado"));
                }
                if !s.errors.is_empty() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("⚠ {}", t!("Falhas de coleta: {0}", s.errors.len())),
                    )
                    .on_hover_text(s.errors.iter().map(Text::to_string).collect::<Vec<_>>().join("\n"));
                }
            }
        });
    }
}

impl eframe::App for App {
    /// Só no Linux o winit não informa o tema do sistema.
    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        raw_input.system_theme = self.system_theme.current();
    }

    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(s) = self.monitor.latest() {
            self.snapshot = Some(s);
            if let Some(shots) = &mut self.screenshots {
                shots.on_snapshot();
            }
        }
        if let Some(e) = self.monitor.startup_error() {
            self.fatal = Some(e);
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
        if self.tab != Tab::Report {
            self.state.report.clear();
        }
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(e) = &self.fatal {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    t!("A coleta não pôde começar: {0}", e).to_string(),
                );
                return;
            }
            let Some(snapshot) = self.snapshot.clone() else {
                ui.centered_and_justified(|ui| ui.spinner());
                return;
            };
            egui::ScrollArea::vertical().id_salt(self.tab.id()).auto_shrink(false).show(ui, |ui| match self
                .tab
            {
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
                    if tabs::bench::show(ui, &snapshot, &mut self.state.bench) {
                        self.tab = Tab::Report;
                    }
                }
                Tab::Report => {
                    let State { bench, report, .. } = &mut self.state;
                    tabs::report::show(ui, &snapshot, bench.result(), report);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, PointerButton, RawInput, Rect, Shape, pos2, vec2};

    use super::*;

    /// Desenha a barra e devolve onde está cada texto.
    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> Vec<(String, egui::Pos2)> {
        fn collect(shape: &Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| collect(s, out)),
                Shape::Text(t) => out.push((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => {}
            }
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(860.0, 680.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.toolbar(ui));
        output.textures_delta.clear();
        let mut texts = Vec::new();
        output.shapes.iter().for_each(|s| collect(&s.shape, &mut texts));
        texts
    }

    fn click(ctx: &egui::Context, app: &mut App, text: &str) {
        // O menu leva um quadro para ser medido antes de aparecer.
        frame(ctx, app, vec![]);
        let texts = frame(ctx, app, vec![]);
        let at = texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} em {texts:?}")).1;
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, app, vec![Event::PointerMoved(at)]);
        frame(ctx, app, vec![button(true)]);
        frame(ctx, app, vec![button(false)]);
    }

    #[test]
    fn settings_menu_applies_and_saves() {
        let dir = std::env::temp_dir().join(format!("bira-pc-monitor-menu-{}", std::process::id()));
        let config = dir.join("config.json");
        let ctx = egui::Context::default();
        // O idioma português veio "da linha de comando": não deve ir para o arquivo.
        let start = Settings { language: Some(Language::Portuguese), ..Default::default() };
        let mut app = App::new(&ctx, start, Some(config.clone()), None).unwrap();

        click(&ctx, &mut app, "Configurações");
        click(&ctx, &mut app, "Claro");
        frame(&ctx, &mut app, vec![]);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert_eq!(Settings::load(Some(&config)), Settings { theme: Theme::Light, language: None });

        if !frame(&ctx, &mut app, vec![]).iter().any(|(t, _)| t == "Deutsch") {
            click(&ctx, &mut app, "Configurações");
        }
        click(&ctx, &mut app, "Deutsch");
        let texts = frame(&ctx, &mut app, vec![]);
        i18n::set_language(Language::Portuguese);
        assert!(texts.iter().any(|(t, _)| t == "Einstellungen"));
        assert_eq!(Settings::load(Some(&config)).language, Some(Language::German));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
