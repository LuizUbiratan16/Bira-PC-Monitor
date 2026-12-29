//! Processador: `/proc/cpuinfo`, `/proc/stat`, cpufreq, caches e limites do RAPL.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

use bira_core::{
    CollectError, Metric, Result,
    cpu::{
        CacheInfo, CacheKind, CoreLive, CpuInfo, CpuLive, LogicalCpu, instruction_sets, mark_core_kinds,
        x86_level,
    },
    cpu_names, t,
};
use bira_hardware_hal::CpuProvider;

use crate::{
    SysRoot,
    parse::{ArmCore, CpuTimes, ProcCpuInfo, parse_cache_size, parse_cpu_list, parse_cpuinfo, parse_stat},
    sysfs::{self, file_name, list, read, read_num},
};

fn cpu_dirs(root: &SysRoot) -> Vec<(usize, std::path::PathBuf)> {
    list(&root.path("/sys/devices/system/cpu"))
        .into_iter()
        .filter_map(|p| Some((file_name(&p).strip_prefix("cpu")?.parse().ok()?, p)))
        .collect()
}

/// CPUs dos cores eficientes: a PMU `cpu_atom` da Intel ou, no ARM, a menor capacidade.
fn efficient_cpus(root: &SysRoot) -> BTreeSet<usize> {
    let atom: BTreeSet<usize> = ["cpu_atom", "cpu_lowpower"]
        .iter()
        .filter_map(|pmu| read(&root.path(&format!("/sys/devices/{pmu}/cpus"))).ok())
        .flat_map(|list| parse_cpu_list(&list))
        .collect();
    if !atom.is_empty() || !cfg!(target_arch = "aarch64") {
        return atom;
    }
    let capacity: Vec<(usize, u32)> = cpu_dirs(root)
        .into_iter()
        .filter_map(|(cpu, dir)| Some((cpu, read_num(&dir.join("cpu_capacity")).ok()?)))
        .collect();
    let lowest = capacity.iter().map(|c| c.1).min();
    capacity.into_iter().filter(|c| Some(c.1) == lowest).map(|c| c.0).collect()
}

fn read_topology(root: &SysRoot) -> Vec<LogicalCpu> {
    cpu_dirs(root)
        .into_iter()
        .filter_map(|(cpu, dir)| {
            // CPUs offline não têm o diretório topology.
            let core = read_num(&dir.join("topology/core_id")).ok()?;
            let package = read_num(&dir.join("topology/physical_package_id")).unwrap_or(0);
            Some(LogicalCpu { cpu, package, core, kind: None })
        })
        .collect()
}

pub fn read_caches(root: &SysRoot) -> Vec<CacheInfo> {
    let mut seen = BTreeSet::new();
    let mut caches: Vec<CacheInfo> = Vec::new();
    for (_, dir) in cpu_dirs(root) {
        for index in list(&dir.join("cache")) {
            let Ok(mut cache) = read_cache(&index) else { continue };
            let shared = read(&index.join("shared_cpu_list")).unwrap_or_default();
            if !seen.insert((cache.level, cache.kind, shared)) {
                continue;
            }
            // Em CPUs híbridas, P-cores e E-cores geram linhas separadas.
            match caches.iter_mut().find(|c| {
                (c.level, c.kind, c.size_kib, &c.ways, c.shared_by)
                    == (cache.level, cache.kind, cache.size_kib, &cache.ways, cache.shared_by)
            }) {
                Some(same) => {
                    same.instances += 1;
                    same.groups.append(&mut cache.groups);
                }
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
    let cpus = read(&dir.join("shared_cpu_list")).map(|l| parse_cpu_list(&l)).unwrap_or_default();
    Ok(CacheInfo {
        level: read_num(&dir.join("level"))?,
        kind,
        size_kib,
        instances: 1,
        ways: read_num(&dir.join("ways_of_associativity")).into(),
        sets: read_num(&dir.join("number_of_sets")).into(),
        line_bytes: read_num(&dir.join("coherency_line_size")).into(),
        shared_by: cpus.len().max(1),
        groups: if cpus.is_empty() { Vec::new() } else { vec![cpus] },
    })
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

/// Nome e fabricante. O `/proc/cpuinfo` de ARM64 não os traz como texto: saem do `implementer` e
/// do `part`, como faz o `lscpu`.
fn identify(proc: &ProcCpuInfo) -> (String, String) {
    let known = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let Some(first) = proc.arm_cores.first() else {
        let na = || "N/A".to_owned();
        return (known(&proc.name).unwrap_or_else(na), known(&proc.vendor).unwrap_or_else(na));
    };
    let vendor = cpu_names::arm_vendor(first.implementer)
        .map_or_else(|| format!("0x{:02x}", first.implementer), str::to_owned);
    let name = |c: &ArmCore| {
        cpu_names::arm_core(c.implementer, c.part)
            .map_or_else(|| format!("ARM 0x{:02x}/0x{:03x}", c.implementer, c.part), str::to_owned)
    };
    let name = match proc.arm_cores.as_slice() {
        [only] => match cpu_names::arm_core(only.implementer, only.part) {
            Some(_) => name(only),
            None => known(&proc.name).unwrap_or_else(|| name(only)),
        },
        cores => cores.iter().map(|c| format!("{} × {}", c.count, name(c))).collect::<Vec<_>>().join(" + "),
    };
    (name, vendor)
}

pub fn read_info(root: &SysRoot) -> Result<CpuInfo> {
    let proc = parse_cpuinfo(&read(&root.path("/proc/cpuinfo"))?)?;
    let mut topology = read_topology(root);
    let caches = read_caches(root);
    mark_core_kinds(&mut topology, &caches, &efficient_cpus(root));
    let cores = topology.iter().map(|t| (t.package, t.core)).collect::<BTreeSet<_>>().len();
    let sockets = topology.iter().map(|t| t.package).collect::<BTreeSet<_>>().len();
    let (cpuid_base, cpuid_bus) = if root.is_host() { cpuid_frequencies() } else { (None, None) };

    let names = cpu_names::lookup(
        &proc.vendor,
        proc.family.unwrap_or(0),
        proc.model.unwrap_or(0),
        proc.stepping.unwrap_or(0),
    );
    let arm = !proc.arm_cores.is_empty();
    let unknown = if arm {
        t!("o Linux informa o tipo dos núcleos ARM, mas não o chip que os contém")
    } else {
        t!("este family/model não está na tabela de codinomes do Bira PC Monitor")
    };
    let missing = if arm { t!("não se aplica a esta arquitetura") } else { t!("ausente em /proc/cpuinfo") };
    let (name, vendor) = identify(&proc);

    // Em CPUs híbridas cada core tem limites próprios: vale o menor mínimo e o maior máximo.
    let khz = |file: &str| -> Vec<f64> {
        cpu_dirs(root)
            .iter()
            .filter_map(|(_, d)| read_num::<f64>(&d.join("cpufreq").join(file)).ok())
            .map(|k| k / 1000.0)
            .collect()
    };
    let uncore = |file: &str| {
        let dies = list(&root.path("/sys/devices/system/cpu/intel_uncore_frequency"));
        dies.iter()
            .filter_map(|die| read_num::<f64>(&die.join(file)).ok())
            .map(|khz| khz / 1000.0)
            .reduce(f64::max)
    };
    let no_uncore = t!("o módulo intel_uncore_frequency do kernel não está carregado ou não atende esta CPU");
    let no_cpufreq = t!("cpufreq indisponível (comum em máquinas virtuais)");
    let base = khz("base_frequency").into_iter().reduce(f64::max).or(cpuid_base);

    Ok(CpuInfo {
        name,
        vendor,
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
        base_mhz: Metric::from_option(
            base,
            if arm {
                t!("o cpufreq não informa o clock base")
            } else {
                t!("nem o cpufreq nem o CPUID 0x16 informam o clock base")
            },
        ),
        min_mhz: Metric::from_option(khz("cpuinfo_min_freq").into_iter().reduce(f64::min), &no_cpufreq),
        max_mhz: Metric::from_option(khz("cpuinfo_max_freq").into_iter().reduce(f64::max), no_cpufreq),
        bus_mhz: match cpuid_bus {
            Some(mhz) => Metric::noted(mhz, t!("valor nominal informado pelo CPUID 0x16, não uma medição")),
            None if arm => Metric::na(t!("não se aplica a esta arquitetura")),
            None => Metric::na(t!("a CPU não informa o bus pelo CPUID 0x16; medir exigiria acesso a MSR")),
        },
        uncore_min_mhz: Metric::from_option(uncore("min_freq_khz"), &no_uncore),
        uncore_max_mhz: Metric::from_option(uncore("max_freq_khz"), no_uncore),
        // O encaixe e a tensão vêm do SMBIOS, em `CpuInfo::add_smbios`.
        package: Metric::default(),
        firmware_volts: Metric::default(),
        scaling_driver: read(&root.path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver")).into(),
        x86_level: Metric::from_option(
            x86_level(&proc.flags).map(|l| format!("x86-64-v{l}")),
            t!("não se aplica a esta arquitetura"),
        ),
        instructions: instruction_sets(&proc.flags),
        caches,
        topology,
    })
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
    pub fn new(root: SysRoot) -> Self {
        Self { root, bus_mhz: Metric::default(), previous: None }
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

impl CpuProvider for CpuCollector {
    fn info(&mut self) -> Result<CpuInfo> {
        let info = read_info(&self.root)?;
        self.bus_mhz = info.bus_mhz.clone();
        Ok(info)
    }

    fn sample(&mut self, _now: Instant) -> Result<CpuLive> {
        let (total, cpus) = parse_stat(&read(&self.root.path("/proc/stat"))?)?;
        let clocks = self.clocks(cpus.keys().copied());
        let previous = self.previous.as_ref();

        let load = load_between(previous.map(|p| &p.0), &total);
        let mut cores = Vec::with_capacity(cpus.len());
        for (cpu, times) in &cpus {
            let load = load_between(previous.and_then(|p| p.1.get(cpu)), times);
            let mhz = clocks.get(cpu).cloned().unwrap_or_default();
            cores.push(CoreLive { cpu: *cpu, load_percent: load, mhz });
        }

        let fastest = cores.iter().filter_map(|c| c.mhz.value).reduce(f64::max);
        let policy = self.root.path("/sys/devices/system/cpu/cpu0/cpufreq");
        let live = CpuLive {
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
        Ok(live)
    }
}

/// Kernel em execução, para o relatório.
pub fn kernel_release(root: &SysRoot) -> String {
    sysfs::read(&root.path("/proc/sys/kernel/osrelease")).unwrap_or_else(|_| "N/A".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_needs_two_samples_and_elapsed_time() {
        let a = CpuTimes { busy: 20, total: 100 };
        let b = CpuTimes { busy: 70, total: 200 };
        assert_eq!(load_between(Some(&a), &b).value, Some(50.0));
        assert!(load_between(None, &b).value.is_none());
        assert!(load_between(Some(&b), &b).value.is_none());
    }
}
