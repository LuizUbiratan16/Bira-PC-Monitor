use std::{fs::OpenOptions, io::Write, path::PathBuf};

use anyhow::{Context, Result};
use corez_core::{Snapshot, bench::BenchResult, report};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Markdown,
    Text,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Json, Self::Markdown, Self::Text];

    pub fn label(self) -> &'static str {
        match self {
            Self::Json => "JSON (.json)",
            Self::Markdown => "Markdown (.md)",
            Self::Text => "Texto (.txt)",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Markdown => "md",
            Self::Text => "txt",
        }
    }
}

pub fn default_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| ".".into())
}

/// Grava o relatório sem nunca sobrescrever um arquivo existente.
pub fn save(dir: &str, format: Format, snapshot: &Snapshot, bench: Option<&BenchResult>) -> Result<PathBuf> {
    let content = match format {
        Format::Json => report::to_json(snapshot, bench)?,
        Format::Markdown | Format::Text => report::to_markdown(snapshot, bench),
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = PathBuf::from(dir.trim()).join(format!("corez-report-{stamp}.{}", format.extension()));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut f| f.write_all(content.as_bytes()))
        .with_context(|| format!("não foi possível gravar {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use corez_core::{SysRoot, collect_once};

    use super::*;

    /// Usa o hardware da máquina que roda o teste, sem supor quais métricas existem.
    #[test]
    fn exports_every_format_without_overwriting() {
        let snapshot = collect_once(SysRoot::default(), 2, Duration::from_millis(50)).unwrap();
        let dir = std::env::temp_dir().join(format!("corez-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_text = dir.to_str().unwrap();
        for format in Format::ALL {
            let path = save(dir_text, format, &snapshot, None).unwrap();
            let content = std::fs::read_to_string(path).unwrap();
            if format == Format::Json {
                let json: serde_json::Value = serde_json::from_str(&content).unwrap();
                assert_eq!(json["static"]["cpu"]["threads"], snapshot.info.cpu.threads);
            } else {
                assert!(content.contains(&snapshot.info.cpu.name));
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(save(dir_text, Format::Json, &snapshot, None).is_err());
    }
}
