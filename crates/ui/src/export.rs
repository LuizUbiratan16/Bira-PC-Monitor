use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result};
use bira_pc_monitor_core::{
    Snapshot,
    bench::BenchResult,
    i18n::tr,
    report::{self, Document},
    t,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Pdf,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::Pdf, Self::Json];

    pub fn label(self) -> &'static str {
        match self {
            Self::Json => tr("Exportar JSON"),
            Self::Pdf => tr("Exportar PDF"),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Pdf => "pdf",
        }
    }
}

pub fn default_dir() -> String {
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_else(|_| ".".into())
}

/// Abre o arquivo no aplicativo padrão.
pub fn open(path: &Path) -> Result<()> {
    let mut child = if cfg!(windows) {
        // O Explorer só entende caminhos completos; relativo, abriria a pasta Documentos.
        Command::new("explorer.exe")
            .arg(std::path::absolute(path)?)
            .spawn()
            .context(tr("não foi possível executar o Explorador de Arquivos"))?
    } else {
        Command::new("xdg-open").arg(path).spawn().context(tr("não foi possível executar o xdg-open"))?
    };
    // Espera em outra thread, para não deixar um processo zumbi.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Grava com nome datado na pasta e devolve o caminho.
pub fn save(dir: &str, format: Format, snapshot: &Snapshot, bench: Option<&BenchResult>) -> Result<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path =
        PathBuf::from(dir.trim()).join(format!("bira-pc-monitor-report-{stamp}.{}", format.extension()));
    write_new(&path, format, snapshot, bench)?;
    Ok(path)
}

/// Grava o relatório sem nunca sobrescrever um arquivo existente.
pub fn write_new(
    path: &Path,
    format: Format,
    snapshot: &Snapshot,
    bench: Option<&BenchResult>,
) -> Result<()> {
    let content = match format {
        Format::Json => report::to_json(snapshot, bench)?.into_bytes(),
        Format::Pdf => report::to_pdf(&Document::new(snapshot, bench)),
    };
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(&content))
        .with_context(|| t!("não foi possível gravar {0}", path.display().to_string()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bira_pc_monitor_core::{Platform, collect_once};

    use super::*;

    /// Usa o hardware da máquina que roda o teste, sem supor quais métricas existem.
    #[test]
    fn exports_every_format_without_overwriting() {
        let snapshot = collect_once(Platform::default(), 2, Duration::from_millis(50)).unwrap();
        let dir = std::env::temp_dir().join(format!("bira-pc-monitor-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_text = dir.to_str().unwrap();
        for format in Format::ALL {
            let path = save(dir_text, format, &snapshot, None).unwrap();
            let content = std::fs::read(path).unwrap();
            if format == Format::Json {
                let json: serde_json::Value = serde_json::from_slice(&content).unwrap();
                assert_eq!(json["static"]["cpu"]["threads"], snapshot.info.cpu.threads);
            } else {
                assert!(content.starts_with(b"%PDF-"));
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(save(dir_text, Format::Json, &snapshot, None).is_err());
    }
}
