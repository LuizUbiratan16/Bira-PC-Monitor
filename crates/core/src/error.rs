use std::{io, path::Path};

pub type Result<T, E = CollectError> = std::result::Result<T, E>;

/// Motivo de uma leitura ter falhado. O texto vai direto para o tooltip do "N/A".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CollectError {
    #[error("{path} não existe: o kernel ou o driver atual não expõe este dado")]
    NotFound { path: String },
    #[error("sem permissão para ler {path} (restrito ao root)")]
    Permission { path: String },
    #[error("o driver recusou a leitura de {path}: {detail}")]
    Io { path: String, detail: String },
    #[error("conteúdo inesperado em {origin}: {detail}")]
    Parse { origin: String, detail: String },
    #[error("{0}")]
    Unsupported(String),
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

    pub fn parse(origin: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::Parse { origin: origin.into(), detail: detail.into() }
    }

    pub fn is_permission(&self) -> bool {
        matches!(self, Self::Permission { .. })
    }
}
