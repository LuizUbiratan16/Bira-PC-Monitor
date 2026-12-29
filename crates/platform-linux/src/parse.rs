//! Parsers dos formatos de texto do Linux. Nada aqui acessa o sistema: recebem o conteúdo já lido.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Duration,
};

use bira_core::{CollectError, Metric, Result, memory::MemoryLive, pci::Bar, t};

/// Campos de `/proc/cpuinfo` usados aqui.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcCpuInfo {
    pub vendor: String,
    pub name: String,
    pub family: Option<u32>,
    pub model: Option<u32>,
    pub stepping: Option<u32>,
    pub microcode: Option<String>,
    pub flags: BTreeSet<String>,
    /// Número da CPU lógica e `cpu MHz`.
    pub mhz: BTreeMap<usize, f64>,
    pub threads: usize,
    /// Em ARM, os tipos de núcleo presentes. Vazio nas demais arquiteturas.
    pub arm_cores: Vec<ArmCore>,
}

/// Um tipo de núcleo ARM e quantas CPUs lógicas o têm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmCore {
    pub implementer: u32,
    pub part: u32,
    pub count: usize,
}

pub fn parse_cpuinfo(text: &str) -> Result<ProcCpuInfo> {
    let mut info = ProcCpuInfo::default();
    let mut current = None;
    let mut implementer = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if key == "processor" {
            current = value.parse().ok();
            info.threads += 1;
            continue;
        }
        if key == "cpu MHz" {
            if let (Some(cpu), Ok(mhz)) = (current, value.parse()) {
                info.mhz.insert(cpu, mhz);
            }
            continue;
        }
        // Em ARM os núcleos podem ser de tipos diferentes: cada bloco é contado.
        let hex = || u32::from_str_radix(value.trim_start_matches("0x"), 16).ok();
        match key {
            "CPU implementer" => implementer = hex(),
            "CPU part" => {
                if let (Some(implementer), Some(part)) = (implementer, hex()) {
                    match info.arm_cores.iter_mut().find(|c| (c.implementer, c.part) == (implementer, part)) {
                        Some(core) => core.count += 1,
                        None => info.arm_cores.push(ArmCore { implementer, part, count: 1 }),
                    }
                }
            }
            _ => {}
        }
        if info.threads > 1 {
            continue; // Os demais campos se repetem em cada CPU.
        }
        match key {
            "vendor_id" => info.vendor = value.to_owned(),
            "model name" | "Processor" => info.name = value.to_owned(),
            "cpu family" => info.family = value.parse().ok(),
            "model" => info.model = value.parse().ok(),
            "stepping" => info.stepping = value.parse().ok(),
            "microcode" => info.microcode = Some(value.to_owned()),
            "flags" | "Features" => info.flags = value.split_whitespace().map(str::to_owned).collect(),
            _ => {}
        }
    }
    if info.threads == 0 {
        return Err(CollectError::parse("/proc/cpuinfo", t!("nenhum processador listado")));
    }
    Ok(info)
}

/// Tempo ocupado e total de uma CPU em `/proc/stat`, em jiffies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

/// Devolve o agregado e os valores por CPU lógica.
pub fn parse_stat(text: &str) -> Result<(CpuTimes, BTreeMap<usize, CpuTimes>)> {
    let mut total = None;
    let mut cpus = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("cpu") else { continue };
        let mut fields = rest.split(' ');
        let id = fields.next().unwrap_or_default();
        // user nice system idle iowait irq softirq steal; guest já está incluído em user.
        let v: Vec<u64> = fields.filter_map(|f| f.parse().ok()).take(8).collect();
        if v.len() < 4 {
            return Err(CollectError::parse("/proc/stat", t!("linha curta: {0}", format!("{line:?}"))));
        }
        let sum: u64 = v.iter().sum();
        let idle = v[3] + v.get(4).copied().unwrap_or(0);
        let times = CpuTimes { busy: sum - idle, total: sum };
        match id.parse() {
            Ok(n) => {
                cpus.insert(n, times);
            }
            Err(_) => total = Some(times),
        }
    }
    total.map(|t| (t, cpus)).ok_or_else(|| CollectError::parse("/proc/stat", t!("sem a linha agregada")))
}

pub fn parse_cache_size(text: &str) -> Option<u64> {
    if let Some(k) = text.strip_suffix('K') {
        k.parse().ok()
    } else if let Some(m) = text.strip_suffix('M') {
        m.parse::<u64>().ok().map(|m| m * 1024)
    } else {
        text.parse::<u64>().ok().map(|b| b / 1024)
    }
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

/// Campos de `/proc/meminfo` em KiB.
pub fn parse_meminfo(text: &str) -> Result<HashMap<&str, u64>> {
    let map: HashMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (key, rest) = l.split_once(':')?;
            Some((key, rest.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    if map.contains_key("MemTotal") {
        Ok(map)
    } else {
        Err(CollectError::parse("/proc/meminfo", t!("{0} ausente em /proc/meminfo", "MemTotal".to_owned())))
    }
}

pub fn live_from(m: &HashMap<&str, u64>) -> MemoryLive {
    let mib = |key: &str| {
        Metric::from_option(
            m.get(key).map(|k| *k as f64 / 1024.0),
            t!("{0} ausente em /proc/meminfo", key.to_owned()),
        )
    };
    let diff = |a: &str, b: &str| match (m.get(a), m.get(b)) {
        (Some(x), Some(y)) => Metric::ok(x.saturating_sub(*y) as f64 / 1024.0),
        _ => Metric::na(t!("{0} ou {1} ausente em /proc/meminfo", a.to_owned(), b.to_owned())),
    };
    let total = mib("MemTotal");
    let used = diff("MemTotal", "MemAvailable");
    MemoryLive {
        used_percent: match (used.value, total.value) {
            (Some(u), Some(t)) if t > 0.0 => Metric::ok(100.0 * u / t),
            _ => Metric::na(t!("{0} ausente em /proc/meminfo", "MemAvailable".to_owned())),
        },
        total_mib: total,
        used_mib: used,
        available_mib: mib("MemAvailable"),
        cached_mib: mib("Cached"),
        swap_total_mib: mib("SwapTotal"),
        swap_used_mib: diff("SwapTotal", "SwapFree"),
    }
}

/// Lê as seis primeiras linhas de `resource` (`início fim flags`).
pub fn parse_bars(text: &str) -> Vec<Bar> {
    const IO: u64 = 0x100;
    const PREFETCH: u64 = 0x2000;
    text.lines()
        .take(6)
        .enumerate()
        .filter_map(|(index, line)| {
            let mut n = line.split_whitespace().map(|h| u64::from_str_radix(h.trim_start_matches("0x"), 16));
            let (start, end, flags) = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
            (end > start && flags & IO == 0).then(|| Bar {
                index,
                size: end - start + 1,
                prefetchable: flags & PREFETCH != 0,
            })
        })
        .collect()
}

/// Estados de clock em MHz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dpm {
    /// Estado marcado com `*`. A GPU pode não marcar nenhum quando está ociosa.
    pub current: Option<f64>,
    pub max: f64,
}

/// Interpreta `pp_dpm_sclk` e `pp_dpm_mclk`, como `1: 2400Mhz *`.
pub fn parse_dpm(text: &str) -> Option<Dpm> {
    let mut dpm: Option<Dpm> = None;
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(':') else { continue };
        let rest = rest.trim();
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let Ok(mhz) = rest[..digits].parse::<f64>() else { continue };
        let d = dpm.get_or_insert(Dpm { current: None, max: mhz });
        d.max = d.max.max(mhz);
        if rest.ends_with('*') {
            d.current = Some(mhz);
        }
    }
    dpm
}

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

pub fn parse_fdinfo(text: &str) -> Option<Client> {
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

/// Soma o avanço de cada cliente por engine e devolve a mais ocupada.
pub fn busiest_engine(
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
    use bira_core::{
        cpu::{instruction_sets, x86_level},
        cpu_names,
    };

    const TIGER_LAKE: &str = include_str!("../tests/fixtures/cpuinfo-tigerlake.txt");

    #[test]
    fn parses_arm64_cpuinfo() {
        let info = parse_cpuinfo(include_str!("../tests/fixtures/cpuinfo-arm64-cortex-a76.txt")).unwrap();
        assert_eq!(info.threads, 4);
        assert!(instruction_sets(&info.flags).iter().any(|i| i == "NEON"));
        assert_eq!(x86_level(&info.flags), None);
    }

    #[test]
    fn parses_real_cpuinfo() {
        let info = parse_cpuinfo(TIGER_LAKE).unwrap();
        assert_eq!(info.vendor, "GenuineIntel");
        assert_eq!((info.family, info.model, info.stepping), (Some(6), Some(140), Some(1)));
        assert_eq!(info.threads, 4);
        assert_eq!(info.mhz.len(), 4);
        assert_eq!(x86_level(&info.flags), Some(4));
        let isa = instruction_sets(&info.flags);
        for name in ["SSE4.2", "AVX2", "AVX-512F", "VT-x", "SHA"] {
            assert!(isa.iter().any(|i| i == name), "faltou {name}");
        }
        assert!(!isa.iter().any(|i| i == "AMD-V"));
        assert_eq!(cpu_names::lookup("GenuineIntel", 6, 140, 1).unwrap().0, "Tiger Lake");
    }

    #[test]
    fn rejects_empty_cpuinfo() {
        assert!(parse_cpuinfo("").is_err());
    }

    #[test]
    fn stat_load() {
        let (a, cpus) =
            parse_stat("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 10 0 10 70 10 0 0 0 0 0\nintr 1\n").unwrap();
        assert_eq!(a, CpuTimes { busy: 20, total: 100 });
        assert_eq!(cpus.len(), 1);
        assert!(parse_stat("cpu 1 2").is_err());
    }

    #[test]
    fn cache_sizes() {
        assert_eq!(parse_cache_size("1280K"), Some(1280));
        assert_eq!(parse_cache_size("32M"), Some(32768));
        assert_eq!(parse_cache_size("x"), None);
    }

    #[test]
    fn meminfo() {
        let text = include_str!("../tests/fixtures/meminfo.txt");
        let live = live_from(&parse_meminfo(text).unwrap());
        assert_eq!(live.total_mib.value.unwrap().round(), 23761.0);
        assert!((live.used_percent.value.unwrap() - 26.14).abs() < 0.01);
        assert_eq!(live.swap_used_mib.value, Some(0.0));
        assert!(parse_meminfo("nada").is_err());
    }

    #[test]
    fn cpu_lists() {
        assert_eq!(parse_cpu_list("0-3,8\n"), [0, 1, 2, 3, 8]);
        assert_eq!(parse_cpu_list("5"), [5]);
        assert!(parse_cpu_list("").is_empty());
    }

    #[test]
    fn bars_from_real_resource() {
        let bars = parse_bars(include_str!("../tests/fixtures/resource-tgl-igpu.txt"));
        // A BAR4 é de I/O e fica de fora.
        assert_eq!(
            bars,
            [
                Bar { index: 0, size: 16 << 20, prefetchable: false },
                Bar { index: 2, size: 256 << 20, prefetchable: true },
            ]
        );
    }

    #[test]
    fn dpm_states() {
        let d = parse_dpm("0: 500Mhz \n1: 1200Mhz *\n2: 2400Mhz \n").unwrap();
        assert_eq!(d, Dpm { current: Some(1200.0), max: 2400.0 });
        assert_eq!(parse_dpm("0: 500Mhz\n").unwrap().current, None);
        assert_eq!(parse_dpm("S: 19Mhz *\n").unwrap().current, Some(19.0));
        assert_eq!(parse_dpm(""), None);
    }

    const I915: &str = include_str!("../tests/fixtures/fdinfo-i915.txt");

    #[test]
    fn i915_fdinfo() {
        let c = parse_fdinfo(I915).unwrap();
        assert_eq!((c.pci.as_str(), c.id), ("0000:00:02.0", 7));
        assert_eq!(c.busy_ns["render"], 3_385_249_636_236);
        assert!(c.resident_kib["system0"] > 0);
        assert!(parse_fdinfo("pos:\t0\nflags:\t02\n").is_none());
    }

    #[test]
    fn load_from_two_samples() {
        let client = |id: u64, ns: u64| {
            let c = parse_fdinfo(&format!("drm-client-id:\t{id}\ndrm-engine-render:\t{ns} ns\n")).unwrap();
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
            HashMap::from([(1, parse_fdinfo(&text).unwrap())])
        };
        let load = busiest_engine(&client(10, 1000), &client(510, 2000), Duration::from_secs(1));
        assert_eq!(load, Some(50.0));
    }
}
