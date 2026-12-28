//! Preferências salvas em `~/.config/corez/config.json`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use corez_core::i18n::{Language, tr};
use eframe::egui::ThemePreference;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => tr("Padrão do sistema"),
            Self::Light => tr("Claro"),
            Self::Dark => tr("Escuro"),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub fn preference(self) -> ThemePreference {
        match self {
            Self::System => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            Self::Dark => ThemePreference::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub theme: Theme,
    /// `None` acompanha o idioma do sistema.
    pub language: Option<Language>,
}

impl Settings {
    pub fn language(&self) -> Language {
        self.language.unwrap_or_else(Language::from_system)
    }

    pub fn load(path: Option<&Path>) -> Self {
        path.and_then(|p| fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    /// Um campo ausente ou inválido volta ao padrão sem descartar os outros.
    fn parse(text: &str) -> Self {
        fn field<T: DeserializeOwned + Default>(json: &serde_json::Value, name: &str) -> T {
            json.get(name).and_then(|v| T::deserialize(v).ok()).unwrap_or_default()
        }
        let json = serde_json::from_str(text).unwrap_or_default();
        Self { theme: field(&json, "theme"), language: field(&json, "language") }
    }

    pub fn save(&self, path: Option<&Path>) -> io::Result<()> {
        let path = path.ok_or_else(|| io::Error::other("HOME?"))?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Troca atômica: uma queda no meio não deixa o arquivo pela metade.
        let partial = path.with_extension("json.tmp");
        fs::write(&partial, serde_json::to_string_pretty(self)?)?;
        fs::rename(partial, path)
    }
}

pub fn path() -> Option<PathBuf> {
    let absolute = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let config = absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")))?;
    Some(config.join("corez/config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tolerance() {
        let s = Settings { theme: Theme::Light, language: Some(Language::German) };
        assert_eq!(Settings::parse(&serde_json::to_string(&s).unwrap()), s);
        assert_eq!(Settings::parse(r#"{"theme":"rosa","language":"fr"}"#).language, Some(Language::French));
        assert_eq!(Settings::parse("lixo"), Settings::default());
    }
}
