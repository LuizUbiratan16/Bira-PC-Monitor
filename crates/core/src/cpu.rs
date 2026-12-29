use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

use serde::Serialize;

use crate::{
    CollectError, Collector, Live, Metric, Result, SysRoot, cpu_names,
    i18n::{Text, number},
    sensors::{Kind, Reading},
    sysfs::{self, file_name, list, parse_cpu_list, read, read_num},
};

#[derive(Debug, Clone, Serialize)]
pub struct CpuInfo {
    pub name: String,
    pub vendor: String,
    pub architecture: String,
    pub codename: Metric<String>,
    pub lithography: Metric<String>,
    pub family: Metric<u32>,
    pub model: Metric<u32>,
    pub stepping: Metric<u32>,
    pub microcode: Metric<String>,
    pub sockets: usize,
    pub cores: usize,
    pub threads: usize,
    pub tdp_w: Metric<f64>,
    pub power_limit_long_w: Metric<f64>,
    pub power_limit_short_w: Metric<f64>,
    pub base_mhz: Metric<f64>,
    pub min_mhz: Metric<f64>,
    pub max_mhz: Metric<f64>,
    pub bus_mhz: Metric<f64>,
    pub scaling_driver: Metric<String>,
    pub x86_level: Metric<String>,
    pub instructions: Vec<String>,
    pub caches: Vec<CacheInfo>,
    pub topology: Vec<LogicalCpu>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogicalCpu {
    pub cpu: usize,
    pub package: i64,
    pub core: i64,
}

/// Um tipo de cache, com quantas instâncias existem no processador.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CacheInfo {
    pub level: u32,
    pub kind: CacheKind,
    pub size_kib: u64,
    pub instances: usize,
    pub ways: Metric<u32>,
    pub sets: Metric<u32>,
    pub line_bytes: Metric<u32>,
    /// CPUs lógicas que dividem cada instância.
    pub shared_by: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum CacheKind {
    Data,
    Instruction,
    Unified,
}

impl CacheInfo {
    pub fn label(&self) -> String {
        let suffix = match self.kind {
            CacheKind::Data => "d",
            CacheKind::Instruction => "i",
            CacheKind::Unified => "",
        };
        format!("L{}{suffix}", self.level)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CpuLive {
    pub load_percent: Metric<f64>,
    pub fastest_mhz: Metric<f64>,
    /// Clock do core mais rápido dividido pelo bus.
    pub multiplier: Metric<f64>,
    pub governor: Metric<String>,
    pub energy_preference: Metric<String>,
    pub cores: Vec<CoreLive>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoreLive {
    pub cpu: usize,
    pub load_percent: Metric<f64>,
    pub mhz: Metric<f64>,
}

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
}

pub fn parse_cpuinfo(text: &str) -> Result<ProcCpuInfo> {
    let mut info = ProcCpuInfo::default();
    let mut current = None;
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

/// Flag do kernel e o nome exibido, na ordem de exibição.
const ISA: &[(&str, &str)] = &[
    ("mmx", "MMX"),
    ("sse", "SSE"),
    ("sse2", "SSE2"),
    ("pni", "SSE3"),
    ("ssse3", "SSSE3"),
    ("sse4_1", "SSE4.1"),
    ("sse4_2", "SSE4.2"),
    ("sse4a", "SSE4a"),
    ("lm", "x86-64"),
    ("vmx", "VT-x"),
    ("svm", "AMD-V"),
    ("aes", "AES"),
    ("pclmulqdq", "CLMUL"),
    ("sha_ni", "SHA"),
    ("f16c", "F16C"),
    ("fma", "FMA3"),
    ("bmi1", "BMI1"),
    ("bmi2", "BMI2"),
    ("avx", "AVX"),
    ("avx2", "AVX2"),
    ("avx_vnni", "AVX-VNNI"),
    ("vaes", "VAES"),
    ("gfni", "GFNI"),
    ("avx512f", "AVX-512F"),
    ("avx512dq", "AVX-512DQ"),
    ("avx512bw", "AVX-512BW"),
    ("avx512vl", "AVX-512VL"),
    ("avx512cd", "AVX-512CD"),
    ("avx512ifma", "AVX-512IFMA"),
    ("avx512vbmi", "AVX-512VBMI"),
    ("avx512_vbmi2", "AVX-512VBMI2"),
    ("avx512_vnni", "AVX-512VNNI"),
    ("avx512_bitalg", "AVX-512BITALG"),
    ("avx512_vpopcntdq", "AVX-512VPOPCNTDQ"),
    ("avx512_vp2intersect", "AVX-512VP2INTERSECT"),
    ("avx512_bf16", "AVX-512BF16"),
    ("avx512_fp16", "AVX-512FP16"),
    ("avx10", "AVX10"),
    ("amx_tile", "AMX"),
    // ARM
    ("asimd", "NEON"),
    ("sve", "SVE"),
    ("sve2", "SVE2"),
];

pub fn instruction_sets(flags: &BTreeSet<String>) -> Vec<String> {
    ISA.iter().filter(|(f, _)| flags.contains(*f)).map(|(_, n)| (*n).to_owned()).collect()
}

/// Nível de microarquitetura do psABI (x86-64-v1 a v4).
pub fn x86_level(flags: &BTreeSet<String>) -> Option<u8> {
    const LEVELS: [&[&str]; 4] = [
        &["lm", "cmov", "cx8", "fpu", "fxsr", "mmx", "syscall", "sse", "sse2"],
        &["cx16", "lahf_lm", "popcnt", "pni", "sse4_1", "sse4_2", "ssse3"],
        &["avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe", "xsave"],
        &["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"],
    ];
    let reached = LEVELS.iter().take_while(|level| level.iter().all(|f| flags.contains(*f))).count();
    (reached > 0).then_some(reached as u8)
}

fn cpu_dirs(root: &SysRoot) -> Vec<(usize, std::path::PathBuf)> {
    list(&root.path("/sys/devices/system/cpu"))
        .into_iter()
        .filter_map(|p| Some((file_name(&p).strip_prefix("cpu")?.parse().ok()?, p)))
        .collect()
}

fn read_topology(root: &SysRoot) -> Vec<LogicalCpu> {
    cpu_dirs(root)
        .into_iter()
        .filter_map(|(cpu, dir)| {
            // CPUs offline não têm o diretório topology.
            let core = read_num(&dir.join("topology/core_id")).ok()?;
            let package = read_num(&dir.join("topology/physical_package_id")).unwrap_or(0);
            Some(LogicalCpu { cpu, package, core })
        })
        .collect()
}

pub fn read_caches(root: &SysRoot) -> Vec<CacheInfo> {
    let mut seen = BTreeSet::new();
    let mut caches: Vec<CacheInfo> = Vec::new();
    for (_, dir) in cpu_dirs(root) {
        for index in list(&dir.join("cache")) {
            let Ok(cache) = read_cache(&index) else { continue };
            let shared = read(&index.join("shared_cpu_list")).unwrap_or_default();
            if !seen.insert((cache.level, cache.kind, shared)) {
                continue;
            }
            // Em CPUs híbridas, P-cores e E-cores geram linhas separadas.
            match caches.iter_mut().find(|c| {
                (c.level, c.kind, c.size_kib, &c.ways, c.shared_by)
                    == (cache.level, cache.kind, cache.size_kib, &cache.ways, cache.shared_by)
            }) {
                Some(same) => same.instances += 1,
                None => caches.push(cache),
            }
        }
    }
    caches.sort_by_key(|c| (c.level, c.kind, std::cmp::Reverse(c.size_kib)));
    caches
}

fn read_cache(dir: &Path) -> Result<CacheInfo> {
    let size = read(&dir.join("size"))?;
    let size_kib = parse_cache_size(&size)
        .ok_or_else(|| CollectError::parse(dir.join("size").display().to_string(), size))?;
    let kind = match read(&dir.join("type"))?.as_str() {
        "Data" => CacheKind::Data,
        "Instruction" => CacheKind::Instruction,
        _ => CacheKind::Unified,
    };
    Ok(CacheInfo {
        level: read_num(&dir.join("level"))?,
        kind,
        size_kib,
        instances: 1,
        ways: read_num(&dir.join("ways_of_associativity")).into(),
        sets: read_num(&dir.join("number_of_sets")).into(),
        line_bytes: read_num(&dir.join("coherency_line_size")).into(),
        shared_by: read(&dir.join("shared_cpu_list")).map_or(1, |l| parse_cpu_list(&l).len().max(1)),
    })
}

fn parse_cache_size(text: &str) -> Option<u64> {
    if let Some(k) = text.strip_suffix('K') {
        k.parse().ok()
    } else if let Some(m) = text.strip_suffix('M') {
        m.parse::<u64>().ok().map(|m| m * 1024)
    } else {
        text.parse::<u64>().ok().map(|b| b / 1024)
    }
}

/// Domínio RAPL do pacote, de onde saem TDP e limites de potência (legíveis sem root).
fn rapl_constraint(root: &SysRoot, constraint: &str, field: &str) -> Metric<f64> {
    let dir = root.path("/sys/class/powercap/intel-rapl:0");
    for i in 0..4 {
        if read(&dir.join(format!("constraint_{i}_name"))).is_ok_and(|n| n == constraint) {
            return match read_num::<f64>(&dir.join(format!("constraint_{i}_{field}"))) {
                Ok(0.0) => Metric::na(t!("o processador informa 0 W neste campo do RAPL")),
                other => Metric::from(other).map(|uw| uw / 1e6),
            };
        }
    }
    Metric::na(t!("o RAPL (/sys/class/powercap/intel-rapl:0) não expõe este limite nesta CPU"))
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn cpuid_frequencies() -> (Option<f64>, Option<f64>) {
    let info = raw_cpuid::CpuId::new().get_processor_frequency_info();
    let positive = |mhz: u16| (mhz > 0).then_some(f64::from(mhz));
    info.map_or((None, None), |f| (positive(f.processor_base_frequency()), positive(f.bus_frequency())))
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn cpuid_frequencies() -> (Option<f64>, Option<f64>) {
    (None, None)
}

pub fn read_info(root: &SysRoot) -> Result<CpuInfo> {
    let proc = parse_cpuinfo(&read(&root.path("/proc/cpuinfo"))?)?;
    let topology = read_topology(root);
    let cores = topology.iter().map(|t| (t.package, t.core)).collect::<BTreeSet<_>>().len();
    let sockets = topology.iter().map(|t| t.package).collect::<BTreeSet<_>>().len();
    let (cpuid_base, cpuid_bus) = if root.is_host() { cpuid_frequencies() } else { (None, None) };

    let names = cpu_names::lookup(
        &proc.vendor,
        proc.family.unwrap_or(0),
        proc.model.unwrap_or(0),
        proc.stepping.unwrap_or(0),
    );
    let unknown = t!("este family/model não está na tabela de codinomes do Bira PC Monitor");
    let missing = t!("ausente em /proc/cpuinfo");

    // Em CPUs híbridas cada core tem limites próprios: vale o menor mínimo e o maior máximo.
    let khz = |file: &str| -> Vec<f64> {
        cpu_dirs(root)
            .iter()
            .filter_map(|(_, d)| read_num::<f64>(&d.join("cpufreq").join(file)).ok())
            .map(|k| k / 1000.0)
            .collect()
    };
    let no_cpufreq = t!("cpufreq indisponível (comum em máquinas virtuais)");
    let base = khz("base_frequency").into_iter().reduce(f64::max).or(cpuid_base);

    Ok(CpuInfo {
        name: proc.name.clone(),
        vendor: proc.vendor.clone(),
        architecture: std::env::consts::ARCH.to_owned(),
        codename: Metric::from_option(names.map(|n| n.0.to_owned()), &unknown),
        lithography: Metric::from_option(names.map(|n| n.1.to_owned()), unknown),
        family: Metric::from_option(proc.family, &missing),
        model: Metric::from_option(proc.model, &missing),
        stepping: Metric::from_option(proc.stepping, &missing),
        microcode: Metric::from_option(proc.microcode, missing),
        sockets: sockets.max(1),
        cores: if cores == 0 { proc.threads } else { cores },
        threads: proc.threads,
        tdp_w: rapl_constraint(root, "long_term", "max_power_uw"),
        power_limit_long_w: rapl_constraint(root, "long_term", "power_limit_uw"),
        power_limit_short_w: rapl_constraint(root, "short_term", "power_limit_uw"),
        base_mhz: Metric::from_option(base, t!("nem o cpufreq nem o CPUID 0x16 informam o clock base")),
        min_mhz: Metric::from_option(khz("cpuinfo_min_freq").into_iter().reduce(f64::min), &no_cpufreq),
        max_mhz: Metric::from_option(khz("cpuinfo_max_freq").into_iter().reduce(f64::max), no_cpufreq),
        bus_mhz: match cpuid_bus {
            Some(mhz) => Metric::noted(mhz, t!("valor nominal informado pelo CPUID 0x16, não uma medição")),
            None => Metric::na(t!("a CPU não informa o bus pelo CPUID 0x16; medir exigiria acesso a MSR")),
        },
        scaling_driver: read(&root.path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver")).into(),
        x86_level: Metric::from_option(
            x86_level(&proc.flags).map(|l| format!("x86-64-v{l}")),
            t!("não se aplica a esta arquitetura"),
        ),
        instructions: instruction_sets(&proc.flags),
        caches: read_caches(root),
        topology,
    })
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

fn load_between(before: Option<&CpuTimes>, after: &CpuTimes) -> Metric<f64> {
    let Some(before) = before else {
        return Metric::na(t!("aguardando a segunda amostra para calcular o uso"));
    };
    let total = after.total.saturating_sub(before.total);
    if total == 0 {
        return Metric::na(t!("nenhum jiffy decorrido desde a última amostra"));
    }
    // iowait pode diminuir entre leituras; o limite evita valores fora de 0 a 100.
    let busy = after.busy.saturating_sub(before.busy).min(total);
    Metric::ok(100.0 * busy as f64 / total as f64)
}

pub struct CpuCollector {
    root: SysRoot,
    bus_mhz: Metric<f64>,
    previous: Option<(CpuTimes, BTreeMap<usize, CpuTimes>)>,
}

impl CpuCollector {
    pub fn new(root: SysRoot, info: &CpuInfo) -> Self {
        Self { root, bus_mhz: info.bus_mhz.clone(), previous: None }
    }

    fn clocks(&self, cpus: impl Iterator<Item = usize>) -> BTreeMap<usize, Metric<f64>> {
        let mut fallback: Option<BTreeMap<usize, f64>> = None;
        cpus.map(|cpu| {
            let path = self.root.path(&format!("/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_cur_freq"));
            let mhz = match read_num::<f64>(&path) {
                Ok(khz) => Metric::ok(khz / 1000.0),
                Err(e) => {
                    let table = fallback.get_or_insert_with(|| {
                        read(&self.root.path("/proc/cpuinfo"))
                            .and_then(|t| parse_cpuinfo(&t))
                            .map(|i| i.mhz)
                            .unwrap_or_default()
                    });
                    match table.get(&cpu) {
                        Some(mhz) => Metric::noted(*mhz, t!("lido de /proc/cpuinfo")),
                        None => Metric::na(e),
                    }
                }
            };
            (cpu, mhz)
        })
        .collect()
    }
}

impl Collector for CpuCollector {
    fn name(&self) -> Text {
        Text::raw("CPU")
    }

    fn collect(&mut self, _now: Instant, out: &mut Live) -> Result<()> {
        let (total, cpus) = parse_stat(&read(&self.root.path("/proc/stat"))?)?;
        let clocks = self.clocks(cpus.keys().copied());
        let previous = self.previous.as_ref();

        let load = load_between(previous.map(|p| &p.0), &total);
        out.readings.push(Reading::new(
            "cpu.load",
            Text::raw("CPU"),
            t!("Uso total"),
            Kind::Load,
            load.clone(),
        ));

        let mut cores = Vec::with_capacity(cpus.len());
        for (cpu, times) in &cpus {
            let load = load_between(previous.and_then(|p| p.1.get(cpu)), times);
            let mhz = clocks.get(cpu).cloned().unwrap_or_default();
            out.readings.push(Reading::new(
                format!("cpu.{cpu}.load"),
                Text::raw("CPU"),
                t!("Uso CPU {0}", *cpu),
                Kind::Load,
                load.clone(),
            ));
            out.readings.push(Reading::new(
                format!("cpu.{cpu}.clock"),
                Text::raw("CPU"),
                t!("Clock CPU {0}", *cpu),
                Kind::Clock,
                mhz.clone(),
            ));
            cores.push(CoreLive { cpu: *cpu, load_percent: load, mhz });
        }

        let fastest = cores.iter().filter_map(|c| c.mhz.value).reduce(f64::max);
        let policy = self.root.path("/sys/devices/system/cpu/cpu0/cpufreq");
        out.cpu = CpuLive {
            load_percent: load,
            fastest_mhz: Metric::from_option(fastest, t!("nenhum core informa o clock atual")),
            multiplier: match (fastest, self.bus_mhz.value) {
                (Some(mhz), Some(bus)) => Metric::noted(mhz / bus, t!("clock atual ÷ bus nominal")),
                (None, _) => Metric::na(t!("nenhum core informa o clock atual")),
                (_, None) => Metric::na(t!("depende do bus, que esta CPU não informa")),
            },
            governor: read(&policy.join("scaling_governor")).into(),
            energy_preference: read(&policy.join("energy_performance_preference")).into(),
            cores,
        };
        self.previous = Some((total, cpus));
        Ok(())
    }
}

/// Resumo no formato do CPU-Z: `2 × 48 KiB, 12-way`.
pub fn cache_summary(cache: &CacheInfo) -> String {
    let size = if cache.size_kib >= 1024 {
        format!("{} MiB", trim_float(cache.size_kib as f64 / 1024.0))
    } else {
        format!("{} KiB", cache.size_kib)
    };
    let ways = cache.ways.value.map_or(String::new(), |w| format!(", {w}-way"));
    if cache.instances > 1 { format!("{} × {size}{ways}", cache.instances) } else { format!("{size}{ways}") }
}

fn trim_float(v: f64) -> String {
    number(v, 2).trim_end_matches('0').trim_end_matches(['.', ',']).to_owned()
}

/// Kernel em execução, para o relatório.
pub fn kernel_release(root: &SysRoot) -> String {
    sysfs::read(&root.path("/proc/sys/kernel/osrelease")).unwrap_or_else(|_| "N/A".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIGER_LAKE: &str = include_str!("../tests/fixtures/cpuinfo-tigerlake.txt");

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
    fn parses_arm64_cpuinfo() {
        let info = parse_cpuinfo(include_str!("../tests/fixtures/cpuinfo-arm64-cortex-a76.txt")).unwrap();
        assert_eq!(info.threads, 4);
        assert!(instruction_sets(&info.flags).iter().any(|i| i == "NEON"));
        assert_eq!(x86_level(&info.flags), None);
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
        let b = CpuTimes { busy: 70, total: 200 };
        assert_eq!(load_between(Some(&a), &b).value, Some(50.0));
        assert!(load_between(None, &b).value.is_none());
        assert!(load_between(Some(&b), &b).value.is_none());
        assert!(parse_stat("cpu 1 2").is_err());
    }

    #[test]
    fn cache_sizes() {
        assert_eq!(parse_cache_size("1280K"), Some(1280));
        assert_eq!(parse_cache_size("32M"), Some(32768));
        assert_eq!(parse_cache_size("x"), None);
    }
}
