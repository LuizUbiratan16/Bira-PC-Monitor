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

use crate::SysRoot;

/// Contadores de um cliente DRM.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Client {
    pub pci: String,
    pub id: u64,
    /// Tempo ocupado por engine, em ns (i915, amdgpu).
    pub busy_ns: HashMap<String, u64>,
    /// Ciclos ocupados e totais por engine (xe).
    pub cycles: HashMap<String, (u64, u64)>,
    pub capacity: HashMap<String, u64>,
    /// Memória residente por região, em KiB.
    pub resident_kib: HashMap<String, u64>,
}

pub fn parse(text: &str) -> Option<Client> {
    let mut c = Client::default();
    let mut id = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let Some(key) = key.strip_prefix("drm-") else { continue };
        let value = value.trim();
        let number = || value.split_whitespace().next().and_then(|n| n.parse::<u64>().ok());
        if key == "client-id" {
            id = number();
        } else if key == "pdev" {
            c.pci = value.to_owned();
        } else if let Some(e) = key.strip_prefix("engine-capacity-") {
            c.capacity.insert(e.to_owned(), number().unwrap_or(1).max(1));
        } else if let Some(e) = key.strip_prefix("engine-") {
            c.busy_ns.insert(e.to_owned(), number()?);
        } else if let Some(e) = key.strip_prefix("total-cycles-") {
            c.cycles.entry(e.to_owned()).or_default().1 = number()?;
        } else if let Some(e) = key.strip_prefix("cycles-") {
            c.cycles.entry(e.to_owned()).or_default().0 = number()?;
        } else if let Some(region) = key.strip_prefix("resident-") {
            let factor = match value.split_whitespace().nth(1) {
                Some("KiB") => 1.0,
                Some("MiB") => 1024.0,
                _ => 1.0 / 1024.0,
            };
            c.resident_kib.insert(region.to_owned(), (number()? as f64 * factor) as u64);
        }
    }
    c.id = id?;
    Some(c)
}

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
            let Some(c) = fs::read_to_string(path).ok().and_then(|t| parse(&t)) else { continue };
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

/// Soma o avanço de cada cliente por engine e devolve a mais ocupada.
fn busiest_engine(
    before: &HashMap<u64, Client>,
    after: &HashMap<u64, Client>,
    elapsed: Duration,
) -> Option<f64> {
    let elapsed = elapsed.as_nanos() as f64;
    if elapsed <= 0.0 {
        return None;
    }
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (id, now) in after {
        // Um cliente novo só conta a partir da próxima amostra.
        let Some(old) = before.get(id) else { continue };
        for (engine, ns) in &now.busy_ns {
            let delta = ns.saturating_sub(old.busy_ns.get(engine).copied().unwrap_or(*ns));
            let capacity = now.capacity.get(engine).copied().unwrap_or(1) as f64;
            *engines.entry(engine).or_default() += delta as f64 / elapsed / capacity;
        }
        for (engine, (busy, total)) in &now.cycles {
            let (b0, t0) = old.cycles.get(engine).copied().unwrap_or((*busy, *total));
            let total = total.saturating_sub(t0);
            let capacity = now.capacity.get(engine).copied().unwrap_or(1) as f64;
            let share = if total == 0 { 0.0 } else { busy.saturating_sub(b0) as f64 / total as f64 };
            *engines.entry(engine).or_default() += share / capacity;
        }
    }
    if after.is_empty() {
        return None;
    }
    Some((100.0 * engines.into_values().fold(0.0, f64::max)).min(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const I915: &str = include_str!("../../tests/fixtures/fdinfo-i915.txt");

    #[test]
    fn i915_fdinfo() {
        let c = parse(I915).unwrap();
        assert_eq!((c.pci.as_str(), c.id), ("0000:00:02.0", 7));
        assert_eq!(c.busy_ns["render"], 3_385_249_636_236);
        assert!(c.resident_kib["system0"] > 0);
        assert!(parse("pos:\t0\nflags:\t02\n").is_none());
    }

    #[test]
    fn load_from_two_samples() {
        let client = |id: u64, ns: u64| {
            let c = parse(&format!("drm-client-id:\t{id}\ndrm-engine-render:\t{ns} ns\n")).unwrap();
            (id, c)
        };
        let before = HashMap::from([client(1, 0), client(2, 100)]);
        // O cliente 3 surgiu agora e o seu acumulado não pode virar um pico.
        let after = HashMap::from([client(1, 200_000_000), client(2, 50_000_100), client(3, 9_000_000_000)]);
        let load = busiest_engine(&before, &after, Duration::from_secs(1)).unwrap();
        assert!((load - 25.0).abs() < 1e-9);
    }

    #[test]
    fn xe_cycles() {
        let client = |busy, total| {
            let text = format!("drm-client-id: 1\ndrm-cycles-rcs: {busy}\ndrm-total-cycles-rcs: {total}\n");
            HashMap::from([(1, parse(&text).unwrap())])
        };
        let load = busiest_engine(&client(10, 1000), &client(510, 2000), Duration::from_secs(1));
        assert_eq!(load, Some(50.0));
    }
}
