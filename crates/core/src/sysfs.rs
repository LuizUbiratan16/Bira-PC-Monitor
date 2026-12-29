use std::{
    fs,
    path::{Path, PathBuf},
    str::FromStr,
};

use crate::{CollectError, Result};

/// Raiz de `/proc` e `/sys`. Os testes apontam para um diretório de fixtures.
#[derive(Debug, Clone)]
pub struct SysRoot {
    path: PathBuf,
    host: bool,
}

impl Default for SysRoot {
    fn default() -> Self {
        Self::new("/")
    }
}

impl SysRoot {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { path: root.into(), host: true }
    }

    /// Lê só o que está sob `root`: sem CPUID, Vulkan nem NVML da máquina, e com o `nvidia-smi`
    /// em `root/usr/bin`. É o que torna um teste com fixtures reproduzível.
    #[doc(hidden)]
    pub fn isolated(root: impl Into<PathBuf>) -> Self {
        Self { path: root.into(), host: false }
    }

    /// Se as consultas que não passam por arquivos (CPUID, Vulkan, NVML) valem para esta raiz.
    pub(crate) fn is_host(&self) -> bool {
        self.host
    }

    pub fn path(&self, absolute: &str) -> PathBuf {
        self.path.join(absolute.trim_start_matches('/'))
    }
}

/// Lê um arquivo de texto, sem espaços nem NUL nas pontas.
pub fn read(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|e| CollectError::io(path, &e))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_matches(|c: char| c.is_whitespace() || c == '\0').to_owned())
}

pub fn read_num<T: FromStr>(path: &Path) -> Result<T> {
    let text = read(path)?;
    text.parse().map_err(|_| {
        CollectError::parse(path.display().to_string(), t!("{0} não é um número", format!("{text:?}")))
    })
}

/// Lê um hexadecimal com prefixo `0x`, como os IDs PCI.
pub fn read_hex(path: &Path) -> Result<u32> {
    let text = read(path)?;
    u32::from_str_radix(text.trim_start_matches("0x"), 16).map_err(|_| {
        CollectError::parse(path.display().to_string(), t!("{0} não é hexadecimal", format!("{text:?}")))
    })
}

/// Entradas de um diretório em ordem natural (`cpu2` antes de `cpu10`). Vazio se não existir.
pub fn list(path: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> =
        fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort_by_key(|p| natural_key(&file_name(p)));
    entries
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Nome do alvo de um link simbólico, como o driver de um dispositivo.
pub fn link_name(path: &Path) -> Option<String> {
    fs::read_link(path).ok().map(|p| file_name(&p))
}

fn natural_key(name: &str) -> (String, u64, String) {
    let start = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let end = name[start..].find(|c: char| !c.is_ascii_digit()).map_or(name.len(), |i| start + i);
    (name[..start].to_owned(), name[start..end].parse().unwrap_or(0), name[end..].to_owned())
}

/// Expande listas do kernel como `0-3,8`.
pub fn parse_cpu_list(text: &str) -> Vec<usize> {
    text.trim()
        .split(',')
        .filter_map(|part| match part.split_once('-') {
            Some((a, b)) => Some(a.trim().parse().ok()?..=b.trim().parse().ok()?),
            None => part.trim().parse().ok().map(|n| n..=n),
        })
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_lists() {
        assert_eq!(parse_cpu_list("0-3,8\n"), [0, 1, 2, 3, 8]);
        assert_eq!(parse_cpu_list("5"), [5]);
        assert!(parse_cpu_list("").is_empty());
    }

    #[test]
    fn natural_order() {
        assert!(natural_key("cpu2") < natural_key("cpu10"));
        assert!(natural_key("temp1_input") < natural_key("temp10_input"));
    }

    #[test]
    fn missing_file_explains_itself() {
        let err = read(Path::new("/nao/existe")).unwrap_err();
        assert!(matches!(err, CollectError::NotFound { .. }));
        assert!(err.to_string().contains("/nao/existe"));
    }
}
