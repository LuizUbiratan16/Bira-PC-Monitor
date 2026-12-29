//! Uso de GPU por processo, publicado pelo DRM em `/proc/<pid>/fdinfo`.
//!
//! É a mesma fonte do `nvtop`. Sem root, só enxerga os processos do próprio usuário, o que
//! normalmente inclui o compositor.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{
    SysRoot,
    linux::parse::{Client, busiest_engine, parse_fdinfo},
};

pub struct Usage {
    /// Engine mais ocupada, em %.
    pub load: Option<f64>,
    pub clients: Vec<Client>,
}

pub struct Scanner {
    root: SysRoot,
    pci: String,
    files: Vec<PathBuf>,
    scanned: Option<Instant>,
    previous: Option<(Instant, HashMap<u64, Client>)>,
}

impl Scanner {
    /// Percorrer todos os processos é caro; a lista de descritores é reaproveitada.
    const RESCAN: Duration = Duration::from_secs(5);

    pub fn new(root: SysRoot, pci: String) -> Self {
        Self { root, pci, files: Vec::new(), scanned: None, previous: None }
    }

    fn rescan(&mut self) {
        self.files.clear();
        for proc in fs::read_dir(self.root.path("/proc")).into_iter().flatten().flatten() {
            if !proc.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit) {
                continue;
            }
            // Processos de outros usuários falham aqui e são ignorados.
            for fd in fs::read_dir(proc.path().join("fd")).into_iter().flatten().flatten() {
                if fs::read_link(fd.path()).is_ok_and(|t| t.starts_with("/dev/dri")) {
                    self.files.push(proc.path().join("fdinfo").join(fd.file_name()));
                }
            }
        }
    }

    pub fn sample(&mut self, now: Instant) -> Usage {
        if self.scanned.is_none_or(|t| now.duration_since(t) >= Self::RESCAN) {
            self.rescan();
            self.scanned = Some(now);
        }
        let mut seen = HashSet::new();
        let mut clients = HashMap::new();
        let read_at = Instant::now();
        for path in &self.files {
            // Um processo pode ter terminado desde a última varredura.
            let Some(c) = fs::read_to_string(path).ok().and_then(|t| parse_fdinfo(&t)) else { continue };
            // Descritores duplicados apontam para o mesmo cliente.
            if c.pci == self.pci && seen.insert(c.id) {
                clients.insert(c.id, c);
            }
        }
        let load = self
            .previous
            .as_ref()
            .and_then(|(t, before)| busiest_engine(before, &clients, read_at.duration_since(*t)));
        let list = clients.values().cloned().collect();
        self.previous = Some((read_at, clients));
        Usage { load, clients: list }
    }
}
