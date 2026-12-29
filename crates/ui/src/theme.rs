//! Cores, fonte e estilo do egui nos temas claro e escuro.

use std::{path::PathBuf, sync::Arc};

use bira_pc_monitor_core::cpu::CoreKind;
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextStyle,
    Theme, Ui, vec2,
};

/// Cor cheia de um tipo de core e o fundo suave dos blocos dele.
#[derive(Debug, Clone, Copy)]
pub struct Tone {
    pub solid: Color32,
    pub soft: Color32,
}

pub struct Palette {
    pub background: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub blue: Tone,
    pub teal: Tone,
    pub sand: Tone,
    /// Texto sobre as cores cheias.
    pub on_tone: Color32,
    /// Bloco da L3.
    pub l3: Color32,
    pub on_l3: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Palette = Palette {
    background: rgb(0x15171B),
    sidebar: rgb(0x111316),
    panel: rgb(0x1E2126),
    button: rgb(0x2A3038),
    button_hover: rgb(0x39414D),
    text: rgb(0xF2F4F7),
    muted: rgb(0xA3ABB8),
    line: rgb(0x2C3037),
    warning: rgb(0xF0C27A),
    error: rgb(0xFF9A8F),
    blue: Tone { solid: rgb(0xA9C1FF), soft: rgb(0x232B40) },
    teal: Tone { solid: rgb(0x86D6C2), soft: rgb(0x1A322D) },
    sand: Tone { solid: rgb(0xDCC08F), soft: rgb(0x332B1B) },
    on_tone: rgb(0x12151B),
    l3: rgb(0xF4F1EA),
    on_l3: rgb(0x12151B),
};

const LIGHT: Palette = Palette {
    background: rgb(0xF1F3F6),
    sidebar: rgb(0xE6E9EE),
    panel: rgb(0xFFFFFF),
    button: rgb(0xD9DEE6),
    button_hover: rgb(0xC9D0DB),
    text: rgb(0x181B21),
    muted: rgb(0x555D6A),
    line: rgb(0xE3E6EB),
    warning: rgb(0x8A5A00),
    error: rgb(0xB3261E),
    blue: Tone { solid: rgb(0x3F62C9), soft: rgb(0xE1E8FB) },
    teal: Tone { solid: rgb(0x1F7A67), soft: rgb(0xD9EFE9) },
    sand: Tone { solid: rgb(0x8C6318), soft: rgb(0xF5EAD3) },
    on_tone: rgb(0xFFFFFF),
    l3: rgb(0x2B303A),
    on_l3: rgb(0xF4F1EA),
};

pub fn palette(ui: &Ui) -> &'static Palette {
    of(ui.visuals().dark_mode)
}

fn of(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

impl Palette {
    /// Cor do tipo de core. Processadores com cores iguais ficam em azul.
    pub fn tone(&self, kind: Option<CoreKind>) -> Tone {
        match kind {
            None | Some(CoreKind::Performance) => self.blue,
            Some(CoreKind::Efficiency) => self.teal,
            Some(CoreKind::LowPower) => self.sand,
        }
    }
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

/// Texto em destaque, na variante mais pesada da fonte.
pub fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(bold_family()).strong()
}

/// Fonte da interface e a variante mais pesada dela, instaladas com o sistema.
fn system_fonts() -> Vec<[PathBuf; 2]> {
    if cfg!(windows) {
        let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()));
        return vec![["segoeui.ttf", "seguisb.ttf"].map(|f| dir.join("Fonts").join(f))];
    }
    [
        ["noto/NotoSans-Regular.ttf", "noto/NotoSans-SemiBold.ttf"],
        ["truetype/noto/NotoSans-Regular.ttf", "truetype/noto/NotoSans-Bold.ttf"],
        ["google-noto/NotoSans-Regular.ttf", "google-noto/NotoSans-SemiBold.ttf"],
        ["truetype/dejavu/DejaVuSans.ttf", "truetype/dejavu/DejaVuSans-Bold.ttf"],
        ["TTF/DejaVuSans.ttf", "TTF/DejaVuSans-Bold.ttf"],
    ]
    .map(|pair| pair.map(|f| PathBuf::from("/usr/share/fonts").join(f)))
    .into()
}

/// Sem as fontes do sistema, vale a que vem no egui, que só tem um peso.
fn fonts(candidates: Vec<[PathBuf; 2]>) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.insert(bold_family(), fallback);
    let found = candidates
        .into_iter()
        .find_map(|[regular, bold]| Some([std::fs::read(regular).ok()?, std::fs::read(bold).ok()?]));
    if let Some(files) = found {
        let families = [("system", FontFamily::Proportional), ("system-bold", bold_family())];
        for (data, (name, family)) in files.into_iter().zip(families) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    }
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts(system_fonts()));
    for theme in [Theme::Dark, Theme::Light] {
        let p = of(theme == Theme::Dark);
        ctx.style_mut_of(theme, |style| {
            for (name, size) in [(TextStyle::Body, 14.0), (TextStyle::Button, 14.0), (TextStyle::Small, 12.5)]
            {
                style.text_styles.insert(name, FontId::proportional(size));
            }
            style.spacing.item_spacing = vec2(8.0, 6.0);
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.interaction.tooltip_delay = 0.15;

            let v = &mut style.visuals;
            v.panel_fill = p.background;
            v.window_fill = p.panel;
            v.window_stroke = Stroke::new(1.0, p.button);
            v.extreme_bg_color = p.background;
            v.faint_bg_color = p.background;
            v.weak_text_color = Some(p.muted);
            v.warn_fg_color = p.warning;
            v.error_fg_color = p.error;
            v.selection.bg_fill = p.blue.solid.gamma_multiply(0.35);
            v.selection.stroke = Stroke::new(1.0, p.blue.solid);
            v.hyperlink_color = p.blue.solid;
            v.window_corner_radius = CornerRadius::same(12);
            v.menu_corner_radius = CornerRadius::same(10);
            let w = &mut v.widgets;
            for (state, fill) in [
                (&mut w.noninteractive, p.panel),
                (&mut w.inactive, p.button),
                (&mut w.hovered, p.button_hover),
                (&mut w.active, p.button_hover),
                (&mut w.open, p.button_hover),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::NONE;
                state.fg_stroke = Stroke::new(1.0, p.text);
                state.corner_radius = CornerRadius::same(8);
                state.expansion = 0.0;
            }
            w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
            // O foco do teclado precisa aparecer.
            w.hovered.bg_stroke = Stroke::new(1.0, p.muted.gamma_multiply(0.5));
            w.active.bg_stroke = Stroke::new(1.0, p.blue.solid);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contraste do WCAG entre duas cores opacas.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let c = egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn texts_are_readable_in_both_themes() {
        for (name, p) in [("escuro", &DARK), ("claro", &LIGHT)] {
            let mut pairs =
                vec![(p.on_l3, p.l3), (p.text, p.button), (p.warning, p.panel), (p.error, p.panel)];
            for back in [p.background, p.sidebar, p.panel] {
                pairs.extend([(p.text, back), (p.muted, back)]);
            }
            for tone in [p.blue, p.teal, p.sand] {
                pairs.extend([(p.on_tone, tone.solid), (p.muted, tone.soft), (tone.solid, p.panel)]);
                pairs.push((tone.solid, p.background));
            }
            for (text, back) in pairs {
                let ratio = contrast(text, back);
                assert!(ratio >= 4.5, "tema {name}: {text:?} sobre {back:?} tem contraste {ratio:.2}");
            }
        }
    }

    #[test]
    fn missing_system_fonts_keep_the_default() {
        let f = fonts(vec![["nao-existe.ttf".into(), "nao-existe-bold.ttf".into()]]);
        assert_eq!(f.families[&bold_family()], f.families[&FontFamily::Proportional]);
        assert!(!f.families[&bold_family()].is_empty());
    }
}
