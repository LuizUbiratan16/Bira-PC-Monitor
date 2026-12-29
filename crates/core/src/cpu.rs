//! Modelos do processador e o que se deduz deles em qualquer sistema.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::{
    Metric,
    i18n::{Text, number},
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
