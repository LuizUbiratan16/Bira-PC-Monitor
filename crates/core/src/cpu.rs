//! Modelos do processador e o que se deduz deles em qualquer sistema.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::{
    Metric, Result,
    i18n::{Text, number},
    smbios::{self, ProcessorSocket},
};

#[derive(Debug, Clone, Default, Serialize)]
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
    /// Encaixe do processador, como `LGA1700`.
    pub package: Metric<String>,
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
    /// Faixa de clock do anel e da L3, o `NB Frequency` do CPU-Z.
    pub uncore_min_mhz: Metric<f64>,
    pub uncore_max_mhz: Metric<f64>,
    /// Tensão que o firmware declara. Não é a do instante.
    pub firmware_volts: Metric<f64>,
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
    /// `None` se todos os cores forem iguais ou se o sistema não souber diferenciá-los.
    pub kind: Option<CoreKind>,
}

/// Tipo do core em processadores híbridos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum CoreKind {
    Performance,
    Efficiency,
    /// Core eficiente fora do alcance da L3, como os LP-E da Intel.
    LowPower,
}

impl CpuInfo {
    /// Preenche o que só a tabela SMBIOS tem, com o motivo se ela não pôde ser lida.
    pub fn add_smbios(&mut self, table: Result<&[u8]>) {
        match table.and_then(smbios::processor_socket) {
            Ok(ProcessorSocket { package, volts }) => {
                let empty = t!("o firmware não preencheu este campo no SMBIOS");
                self.package = Metric::from_option(package, &empty);
                self.firmware_volts = match volts {
                    Some(v) => {
                        Metric::noted(v, t!("valor fixo que o firmware declara no SMBIOS, não uma medição"))
                    }
                    None => Metric::na(empty),
                };
            }
            Err(e) => {
                let why = t!("vem da tabela SMBIOS: {0}", e);
                (self.package, self.firmware_volts) = (Metric::na(&why), Metric::na(why));
            }
        }
    }

    /// Multiplicadores mínimo e máximo, a partir dos clocks e do bus.
    pub fn multiplier_range(&self) -> Metric<(f64, f64)> {
        match (self.min_mhz.value, self.max_mhz.value, self.bus_mhz.value) {
            (Some(min), Some(max), Some(bus)) if bus > 0.0 => {
                Metric::noted((min / bus, max / bus), t!("clocks mínimo e máximo ÷ bus nominal"))
            }
            _ => Metric::na(t!("depende dos clocks mínimo e máximo e do bus")),
        }
    }
}

/// Classifica os cores a partir das CPUs que o sistema aponta como eficientes.
pub fn mark_core_kinds(topology: &mut [LogicalCpu], caches: &[CacheInfo], efficient: &BTreeSet<usize>) {
    let count = topology.iter().filter(|c| efficient.contains(&c.cpu)).count();
    if count == 0 || count == topology.len() {
        return;
    }
    let with_l3: BTreeSet<usize> =
        caches.iter().filter(|c| c.level == 3).flat_map(|c| c.groups.iter().flatten().copied()).collect();
    for c in topology {
        c.kind = Some(if !efficient.contains(&c.cpu) {
            CoreKind::Performance
        } else if with_l3.is_empty() || with_l3.contains(&c.cpu) {
            CoreKind::Efficiency
        } else {
            CoreKind::LowPower
        });
    }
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
    /// As CPUs lógicas de cada instância. Pode faltar se o sistema não informar.
    pub groups: Vec<Vec<usize>>,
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

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CpuLive {
    pub load_percent: Metric<f64>,
    pub fastest_mhz: Metric<f64>,
    /// Clock do core mais rápido dividido pelo bus.
    pub multiplier: Metric<f64>,
    pub governor: Metric<String>,
    pub energy_preference: Metric<String>,
    pub cores: Vec<CoreLive>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoreLive {
    pub cpu: usize,
    pub load_percent: Metric<f64>,
    pub mhz: Metric<f64>,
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
    ("pmull", "PMULL"),
    ("sha1", "SHA1"),
    ("sha2", "SHA2"),
    ("crc32", "CRC32"),
    ("atomics", "LSE"),
    ("asimddp", "DotProd"),
    ("i8mm", "I8MM"),
    ("bf16", "BF16"),
    ("sme", "SME"),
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

impl CpuLive {
    /// Os mesmos cores, sem nenhum valor.
    pub fn unavailable(&self, reason: &Text) -> Self {
        Self {
            load_percent: Metric::na(reason),
            fastest_mhz: Metric::na(reason),
            multiplier: Metric::na(reason),
            governor: Metric::na(reason),
            energy_preference: Metric::na(reason),
            cores: self
                .cores
                .iter()
                .map(|c| CoreLive { cpu: c.cpu, load_percent: Metric::na(reason), mhz: Metric::na(reason) })
                .collect(),
        }
    }
}

/// Resumo no formato do CPU-Z: `2 × 48 KiB, 12-way`.
pub fn cache_summary(cache: &CacheInfo) -> String {
    let size = cache_size(cache.size_kib);
    let ways = cache.ways.value.map_or(String::new(), |w| format!(", {w}-way"));
    if cache.instances > 1 { format!("{} × {size}{ways}", cache.instances) } else { format!("{size}{ways}") }
}

/// Tamanho de uma cache: `48 KiB`, `1,25 MiB`.
pub fn cache_size(kib: u64) -> String {
    if kib >= 1024 { format!("{} MiB", trim_float(kib as f64 / 1024.0)) } else { format!("{kib} KiB") }
}

fn trim_float(v: f64) -> String {
    number(v, 2).trim_end_matches('0').trim_end_matches(['.', ',']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_kinds_need_two_types_and_the_l3() {
        let l3 = CacheInfo {
            level: 3,
            kind: CacheKind::Unified,
            size_kib: 12288,
            instances: 1,
            ways: Metric::ok(12),
            sets: Metric::ok(16384),
            line_bytes: Metric::ok(64),
            shared_by: 2,
            groups: vec![vec![0, 1]],
        };
        let kinds = |efficient: &[usize]| {
            let mut cpus: Vec<_> =
                (0..3).map(|n| LogicalCpu { cpu: n, package: 0, core: n as i64, kind: None }).collect();
            mark_core_kinds(&mut cpus, std::slice::from_ref(&l3), &efficient.iter().copied().collect());
            cpus.iter().map(|c| c.kind).collect::<Vec<_>>()
        };
        use CoreKind::{Efficiency, LowPower, Performance};
        assert_eq!(kinds(&[1, 2]), [Some(Performance), Some(Efficiency), Some(LowPower)]);
        assert_eq!(kinds(&[]), [None; 3]);
        assert_eq!(kinds(&[0, 1, 2]), [None; 3]);
    }

    #[test]
    fn cache_sizes() {
        assert_eq!(
            (cache_size(48), cache_size(1280), cache_size(2048)),
            ("48 KiB".into(), "1,25 MiB".into(), "2 MiB".into())
        );
    }
}
