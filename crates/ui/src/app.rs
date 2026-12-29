use std::{path::PathBuf, sync::Arc, time::Duration};

use bira_pc_monitor_core::{
    CollectError, Command, Monitor, Platform, Snapshot,
    i18n::{self, Language, Text, number, tr},
    t,
};
use eframe::egui::{self, RichText, containers::menu::MenuButton};

#[cfg(target_os = "linux")]
use crate::system_theme::SystemTheme;
use crate::{
    screenshots::Screenshots,
    settings::{Settings, Theme},
    tabs::{self, State, Tab},
    theme::{self, bold, bold_font, palette},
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
        theme::install(ctx);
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

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        // Em janelas baixas o menu encolhe para caber sem rolagem.
        let compact = ui.available_height() < 640.0;
        let (item, control) = if compact { (29.0, 27.0) } else { (39.0, 36.0) };
        ui.spacing_mut().item_spacing.y = if compact { 2.0 } else { 4.0 };
        ui.add_space(if compact { 2.0 } else { 12.0 });
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(bold("Bira PC Monitor").size(16.0));
        });
        ui.add_space(if compact { 4.0 } else { 14.0 });
        for tab in Tab::ALL {
            if nav_item(ui, tab.label(), self.tab == tab, item) {
                self.tab = tab;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = if compact { 3.0 } else { 7.0 };
            self.status(ui);
            let size = egui::vec2(ui.available_width(), control);
            self.settings_menu(ui, size);
            let pause = if self.paused { tr("Continuar") } else { tr("Pausar") };
            if ui.add(egui::Button::new(pause).min_size(size)).clicked() {
                self.paused = !self.paused;
                self.monitor.send(Command::SetPaused(self.paused));
            }
            if compact {
                ui.spacing_mut().button_padding.x = 4.0;
            }
            let label = INTERVALS.iter().find(|(_, ms)| *ms == self.interval_ms).map_or("", |(l, _)| l);
            let label = t!("Atualizar: {0}", label.replace(' ', "\u{a0}")).to_string();
            MenuButton::from_button(egui::Button::new(label).truncate().min_size(size)).ui(ui, |ui| {
                for (label, ms) in INTERVALS {
                    if ui.radio_value(&mut self.interval_ms, ms, label).clicked() {
                        self.monitor.send(Command::SetInterval(Duration::from_millis(ms)));
                    }
                }
            });
        });
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let before = self.settings;
        MenuButton::from_button(egui::Button::new(tr("Configurações")).min_size(size)).ui(ui, |ui| {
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

    fn tab_content(&mut self, ui: &mut egui::Ui, snapshot: &Arc<Snapshot>) {
        match self.tab {
            Tab::Cpu => tabs::cpu::show(ui, snapshot, &mut self.state),
            Tab::Caches => tabs::caches::show(ui, snapshot),
            Tab::Mainboard => tabs::mainboard::show(ui, snapshot, &mut self.state),
            Tab::Memory => tabs::memory::show(ui, snapshot, &mut self.state),
            Tab::Spd => tabs::spd::show(ui, snapshot, &mut self.state),
            Tab::Graphics => tabs::graphics::show(ui, snapshot, &mut self.state),
            Tab::Sensors => {
                if tabs::sensors::show(ui, snapshot, &mut self.state) {
                    self.monitor.send(Command::ResetStats);
                }
            }
            Tab::Bench => {
                if tabs::bench::show(ui, snapshot, &mut self.state.bench, &mut self.state.gpu) {
                    self.tab = Tab::Report;
                }
            }
            Tab::Report => {
                let State { bench, report, .. } = &mut self.state;
                tabs::report::show(ui, snapshot, &bench.results(), report);
            }
        }
    }

    /// Hora da última leitura e os avisos. Desenhado de baixo para cima.
    fn status(&self, ui: &mut egui::Ui) {
        let Some(s) = &self.snapshot else { return };
        let time = s.taken_at.get(11..19).unwrap_or_default();
        let small = |text: String| RichText::new(text).size(12.0);
        ui.label(small(t!("Última leitura {0}", time.to_owned()).to_string()).weak())
            .on_hover_text(t!("Coletada em {0} ms", number(s.collect_ms, 1)).to_string());
        let warning = ui.visuals().warn_fg_color;
        if self.paused {
            ui.colored_label(warning, tr("Pausado"));
        }
        if !s.errors.is_empty() {
            let text = small(format!("⚠ {}", t!("Falhas de coleta: {0}", s.errors.len()))).color(warning);
            ui.label(text).on_hover_text(s.errors.iter().map(Text::to_string).collect::<Vec<_>>().join("\n"));
        }
    }
}

/// Item do menu lateral. Devolve `true` se foi escolhido.
fn nav_item(ui: &mut egui::Ui, label: &str, selected: bool, height: f32) -> bool {
    let size = egui::vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label));
    let p = palette(ui);
    let fill = match (selected, response.hovered() || response.has_focus()) {
        (true, _) => p.button,
        (false, true) => p.button.gamma_multiply(0.5),
        (false, false) => egui::Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 9.0, fill);
    if response.has_focus() {
        let stroke = egui::Stroke::new(1.0, p.blue.solid);
        ui.painter().rect_stroke(rect, 9.0, stroke, egui::StrokeKind::Inside);
    }
    let (font, color) =
        if selected { (bold_font(14.5), p.text) } else { (egui::FontId::proportional(14.5), p.muted) };
    let at = rect.left_center() + egui::vec2(12.0, 0.0);
    ui.painter().text(at, egui::Align2::LEFT_CENTER, label, font, color);
    response.clicked()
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
        let (width, sidebar) = (ui.available_width(), palette(ui).sidebar);
        let narrow = width < 900.0;
        egui::Panel::left("menu")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(if narrow { 164.0 } else { 204.0 })
            .frame(egui::Frame::new().fill(sidebar).inner_margin(if narrow { 8 } else { 12 }))
            .show(ui, |ui| self.sidebar(ui));
        if self.tab != Tab::Report {
            self.state.report.clear();
        }
        let content = egui::Frame::new().fill(palette(ui).background);
        egui::CentralPanel::default().frame(content).show(ui, |ui| {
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
            let side = if narrow { 14 } else { 28 };
            let margin = egui::Margin { left: side, right: side, top: 22, bottom: 8 };
            egui::ScrollArea::vertical().id_salt(self.tab.id()).auto_shrink(false).show(ui, |ui| {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| self.tab_content(ui, &snapshot));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, PointerButton, RawInput, Rect, Shape, pos2, vec2};

    use super::*;

    /// Desenha o menu lateral e devolve onde está cada texto.
    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> Vec<(String, egui::Pos2)> {
        fn collect(shape: &Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| collect(s, out)),
                Shape::Text(t) => out.push((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => {}
            }
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 680.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.sidebar(ui));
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
