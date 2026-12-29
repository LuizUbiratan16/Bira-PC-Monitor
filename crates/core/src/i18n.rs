//! Idiomas. As mensagens usam o texto em português como chave do [`catalog`].
//!
//! O core guarda [`Text`] (chave e argumentos) em vez de texto pronto, então trocar de idioma vale
//! na hora, inclusive para os motivos de N/A já coletados.

mod catalog;

use std::{
    collections::HashMap,
    fmt,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde::{Deserialize, Serialize, Serializer};

use crate::CollectError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "pt")]
    Portuguese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "de")]
    German,
}

impl Language {
    pub const ALL: [Self; 4] = [Self::Portuguese, Self::English, Self::French, Self::German];

    pub fn code(self) -> &'static str {
        ["pt", "en", "fr", "de"][self as usize]
    }

    /// Nome no próprio idioma, para o seletor.
    pub fn native_name(self) -> &'static str {
        ["Português", "English", "Français", "Deutsch"][self as usize]
    }

    /// Aceita `pt`, `pt_BR.UTF-8`, `de-AT` e afins.
    pub fn parse(locale: &str) -> Option<Self> {
        let code = locale.split(['_', '-', '.', '@']).next()?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Idioma do sistema pelas variáveis de locale. Inglês se não for um dos suportados.
    pub fn from_system() -> Self {
        Self::from_locales(["LC_ALL", "LC_MESSAGES", "LANG"].map(|v| std::env::var(v).ok()))
    }

    fn from_locales(values: [Option<String>; 3]) -> Self {
        // A primeira variável preenchida decide, como na libc.
        values
            .into_iter()
            .flatten()
            .find(|v| !v.is_empty())
            .and_then(|v| Self::parse(&v))
            .unwrap_or(Self::English)
    }
}

static CURRENT: AtomicUsize = AtomicUsize::new(Language::Portuguese as usize);

pub fn set_language(language: Language) {
    CURRENT.store(language as usize, Ordering::Relaxed);
}

pub fn language() -> Language {
    Language::ALL[CURRENT.load(Ordering::Relaxed)]
}

static INDEX: LazyLock<HashMap<&str, &[&str; 4]>> =
    LazyLock::new(|| catalog::ENTRIES.iter().map(|e| (e[0], e)).collect());

fn lookup(key: &'static str, language: Language) -> &'static str {
    INDEX.get(key).map_or(key, |entry| entry[language as usize])
}

/// Traduz um texto fixo para o idioma atual.
pub fn tr(key: &'static str) -> &'static str {
    lookup(key, language())
}

/// Número com o separador decimal do idioma atual.
pub fn number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if language() == Language::English { text } else { text.replace('.', ",") }
}

/// Mensagem traduzida só ao ser exibida. Crie com [`crate::t!`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    /// Texto que não se traduz, como um nome lido do hardware.
    Raw(String),
    /// Chave do catálogo e os valores de `{0}`, `{1}`...
    Key(&'static str, Vec<Text>),
}

impl Text {
    pub fn raw(text: impl Into<String>) -> Self {
        Self::Raw(text.into())
    }

    pub fn render(&self, language: Language) -> String {
        match self {
            Self::Raw(text) => text.clone(),
            Self::Key(key, args) => {
                let mut rest = lookup(key, language);
                let mut out = String::with_capacity(rest.len());
                while let Some(open) = rest.find('{') {
                    out.push_str(&rest[..open]);
                    let Some(close) = rest[open..].find('}').map(|i| i + open) else { break };
                    match rest[open + 1..close].parse::<usize>().ok().and_then(|i| args.get(i)) {
                        Some(arg) => out.push_str(&arg.render(language)),
                        None => out.push_str(&rest[open..=close]),
                    }
                    rest = &rest[close + 1..];
                }
                out + rest
            }
        }
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.render(language()))
    }
}

impl Serialize for Text {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

// Não há conversão de `&str`, para que um texto fixo sem tradução não compile.
impl From<String> for Text {
    fn from(text: String) -> Self {
        Self::Raw(text)
    }
}

impl From<&String> for Text {
    fn from(text: &String) -> Self {
        Self::Raw(text.clone())
    }
}

impl From<&Text> for Text {
    fn from(text: &Text) -> Self {
        text.clone()
    }
}

impl From<CollectError> for Text {
    fn from(error: CollectError) -> Self {
        error.text()
    }
}

impl From<&CollectError> for Text {
    fn from(error: &CollectError) -> Self {
        error.text()
    }
}

macro_rules! text_from_number {
    ($($ty:ty)*) => {
        $(impl From<$ty> for Text {
            fn from(n: $ty) -> Self {
                Self::Raw(n.to_string())
            }
        })*
    };
}
text_from_number!(u8 u32 u64 u128 usize);

/// `t!("lido de {0}", origem)`: mensagem do catálogo com argumentos.
#[macro_export]
macro_rules! t {
    ($key:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::Text::Key($key, vec![$($crate::i18n::Text::from($arg)),*])
    };
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::*;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|s| s.split_once('}')).map(|(n, _)| n).collect()
    }

    #[test]
    fn catalog_is_consistent() {
        let mut seen = BTreeSet::new();
        for entry in catalog::ENTRIES {
            assert!(seen.insert(entry[0]), "chave repetida: {}", entry[0]);
            for text in entry {
                assert!(!text.is_empty(), "tradução vazia de {}", entry[0]);
                assert_eq!(placeholders(text), placeholders(entry[0]), "argumentos diferentes em {text}");
                // Tudo que for para o PDF precisa caber na codificação dele.
                assert!(text.chars().all(crate::report::pdf_supports), "caractere fora do PDF em {text}");
            }
        }
    }

    /// Procura no código cada `t!("...")` e `tr("...")` e exige que esteja no catálogo, e vice-versa.
    #[test]
    fn every_message_is_translated_and_used() {
        fn visit(dir: &Path, used: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(&path, used);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("i18n.rs")
                    && !path.ends_with("catalog.rs")
                {
                    let code = fs::read_to_string(&path).unwrap();
                    for marker in ["t!(", "tr("] {
                        for (at, _) in code.match_indices(marker) {
                            let previous = code[..at].chars().next_back().unwrap_or(' ');
                            let Some(rest) = code[at + marker.len()..].trim_start().strip_prefix('"') else {
                                continue;
                            };
                            if !previous.is_alphanumeric() && previous != '_' {
                                used.insert(rest[..rest.find('"').unwrap()].to_owned());
                            }
                        }
                    }
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut used = BTreeSet::new();
        // Todos os crates, para que dividir o projeto não esconda mensagens sem tradução.
        for member in fs::read_dir(crates).unwrap().flatten() {
            visit(&member.path().join("src"), &mut used);
        }
        let known: BTreeSet<String> = catalog::ENTRIES.iter().map(|e| e[0].to_owned()).collect();
        assert!(used.len() > 100, "a busca no código falhou");
        assert_eq!(used.difference(&known).collect::<Vec<_>>(), Vec::<&String>::new(), "sem tradução");
        assert_eq!(known.difference(&used).collect::<Vec<_>>(), Vec::<&String>::new(), "sem uso");
    }

    #[test]
    fn nested_messages_follow_the_language() {
        let text = t!("vem da tabela SMBIOS: {0}", CollectError::Permission { path: "/x".into() });
        assert!(text.render(Language::Portuguese).contains("sem permissão para ler /x"));
        assert!(text.render(Language::English).contains("no permission to read /x"));
        assert!(
            text.render(Language::German).contains("Keine Berechtigung")
                || text.render(Language::German).contains("keine Berechtigung")
        );
        // Chaves dentro de um argumento não são interpretadas.
        assert_eq!(t!("{0}: {1}", "{1}".to_owned(), 5_u32).render(Language::French), "{1} : 5");
    }

    #[test]
    fn locales() {
        assert_eq!(Language::parse("pt_BR.UTF-8"), Some(Language::Portuguese));
        assert_eq!(Language::parse("de-AT"), Some(Language::German));
        assert_eq!(Language::parse("C"), None);
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(Language::from_locales([some(""), None, some("fr_FR.UTF-8")]), Language::French);
        assert_eq!(Language::from_locales([some("ja_JP"), None, some("fr_FR")]), Language::English);
        assert_eq!(Language::from_locales([None, None, None]), Language::English);
    }
}
