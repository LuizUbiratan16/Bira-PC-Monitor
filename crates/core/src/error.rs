use std::{fmt, io, path::Path};

use crate::i18n::Text;

pub type Result<T, E = CollectError> = std::result::Result<T, E>;

/// Motivo de uma leitura ter falhado. O texto vai direto para o tooltip do "N/A".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectError {
    NotFound {
        path: String,
    },
    Permission {
        path: String,
    },
    Io {
        path: String,
        detail: String,
    },
    Parse {
        origin: String,
        detail: Text,
    },
    /// Uma API nativa, sem arquivo envolvido, devolveu erro.
    Api {
        name: String,
        detail: String,
    },
    Unsupported(Text),
}

impl CollectError {
    pub fn io(path: &Path, err: &io::Error) -> Self {
        let path = path.display().to_string();
        match err.kind() {
            io::ErrorKind::NotFound => Self::NotFound { path },
            io::ErrorKind::PermissionDenied => Self::Permission { path },
            _ => Self::Io { path, detail: err.to_string() },
        }
    }

    pub fn parse(origin: impl Into<String>, detail: impl Into<Text>) -> Self {
        Self::Parse { origin: origin.into(), detail: detail.into() }
    }

    pub fn is_permission(&self) -> bool {
        matches!(self, Self::Permission { .. })
    }

    /// Mensagem que acompanha o idioma escolhido.
    pub fn text(&self) -> Text {
        match self {
            Self::NotFound { path } => {
                t!("{0} não existe: o kernel ou o driver atual não expõe este dado", path)
            }
            Self::Permission { path } => t!("sem permissão para ler {0} (restrito ao root)", path),
            Self::Io { path, detail } => t!("o driver recusou a leitura de {0}: {1}", path, detail),
            Self::Parse { origin, detail } => t!("conteúdo inesperado em {0}: {1}", origin, detail),
            Self::Api { name, detail } => t!("a API {0} do sistema falhou: {1}", name, detail),
            Self::Unsupported(reason) => reason.clone(),
        }
    }
}

impl fmt::Display for CollectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.text().fmt(f)
    }
}

impl std::error::Error for CollectError {}
