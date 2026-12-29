//! O que só a instrução CPUID informa. Em ARM64 ela não existe.

use std::collections::BTreeSet;

use crate::parse::Topology;

#[derive(Debug, Default)]
pub struct CpuId {
    pub family: Option<u32>,
    pub model: Option<u32>,
    pub stepping: Option<u32>,
    pub max_mhz: Option<f64>,
    pub bus_mhz: Option<f64>,
    /// Com os nomes que o kernel Linux usa, que são os da tabela do core.
    pub flags: BTreeSet<String>,
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
pub fn read(_: &Topology) -> CpuId {
    CpuId::default()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub fn read(topology: &Topology) -> CpuId {
    let id = raw_cpuid::CpuId::new();
    let version = id.get_feature_info();
    let version = version.as_ref();
    let clocks = clocks(topology);
    let highest = |of: fn(&(f64, f64)) -> f64| clocks.iter().map(of).filter(|v| *v > 0.0).reduce(f64::max);
    CpuId {
        family: version.map(|v| v.family_id().into()),
        model: version.map(|v| v.model_id().into()),
        stepping: version.map(|v| v.stepping_id().into()),
        max_mhz: highest(|c| c.0),
        bus_mhz: highest(|c| c.1),
        flags: flags(&id),
    }
}

/// Clock máximo e bus de cada CPU, pela folha 0x16. Em CPUs híbridas a resposta depende do núcleo em
/// que a instrução roda, então uma thread passa por todos.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn clocks(topology: &Topology) -> Vec<(f64, f64)> {
    use windows_sys::Win32::System::{
        SystemInformation::GROUP_AFFINITY,
        Threading::{GetCurrentThread, SetThreadGroupAffinity},
    };
    let visit = || {
        let read = |(_, group, number): (usize, u16, usize)| {
            let affinity = GROUP_AFFINITY { Mask: 1 << number, Group: group, Reserved: [0; 3] };
            // SAFETY: a estrutura está completa e o handle da própria thread é sempre válido.
            let moved =
                unsafe { SetThreadGroupAffinity(GetCurrentThread(), &affinity, std::ptr::null_mut()) };
            let info = raw_cpuid::CpuId::new().get_processor_frequency_info().filter(|_| moved != 0)?;
            Some((info.processor_max_frequency().into(), info.bus_frequency().into()))
        };
        topology.locations().filter_map(read).collect()
    };
    // A afinidade morre com a thread auxiliar.
    std::thread::scope(|s| s.spawn(visit).join()).unwrap_or_default()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn flags(id: &raw_cpuid::CpuId<raw_cpuid::CpuIdReaderNative>) -> BTreeSet<String> {
    let mut flags = BTreeSet::new();
    let mut set = |present: bool, name: &str| {
        if present {
            flags.insert(name.to_owned());
        }
    };
    // A macro da biblioteca padrão também confere se o sistema salva os registradores AVX.
    macro_rules! detect {
        ($($feature:tt => $name:literal),* $(,)?) => {
            $(set(std::arch::is_x86_feature_detected!($feature), $name);)*
        };
    }
    detect! {
        "mmx" => "mmx", "sse" => "sse", "sse2" => "sse2", "sse3" => "pni", "ssse3" => "ssse3",
        "sse4.1" => "sse4_1", "sse4.2" => "sse4_2", "sse4a" => "sse4a", "aes" => "aes",
        "pclmulqdq" => "pclmulqdq", "sha" => "sha_ni", "f16c" => "f16c", "fma" => "fma",
        "bmi1" => "bmi1", "bmi2" => "bmi2", "avx" => "avx", "avx2" => "avx2", "avxvnni" => "avx_vnni",
        "vaes" => "vaes", "gfni" => "gfni", "avx512f" => "avx512f", "avx512dq" => "avx512dq",
        "avx512bw" => "avx512bw", "avx512vl" => "avx512vl", "avx512cd" => "avx512cd",
        "avx512ifma" => "avx512ifma", "avx512vbmi" => "avx512vbmi", "avx512vbmi2" => "avx512_vbmi2",
        "avx512vnni" => "avx512_vnni", "avx512bitalg" => "avx512_bitalg",
        "avx512vpopcntdq" => "avx512_vpopcntdq", "avx512vp2intersect" => "avx512_vp2intersect",
        "avx512bf16" => "avx512_bf16", "avx512fp16" => "avx512_fp16", "cmpxchg16b" => "cx16",
        "popcnt" => "popcnt", "lzcnt" => "abm", "movbe" => "movbe", "xsave" => "xsave", "fxsr" => "fxsr",
    }
    if let Some(f) = id.get_feature_info() {
        set(f.has_vmx(), "vmx");
        set(f.has_cmov(), "cmov");
        set(f.has_cmpxchg8b(), "cx8");
        set(f.has_fpu(), "fpu");
    }
    if let Some(f) = id.get_extended_processor_and_feature_identifiers() {
        set(f.has_svm(), "svm");
        set(f.has_64bit_mode(), "lm");
        set(f.has_lahf_sahf(), "lahf_lm");
        set(f.has_syscall_sysret(), "syscall");
    }
    if let Some(f) = id.get_extended_feature_info() {
        let avx512 = std::arch::is_x86_feature_detected!("avx512f");
        set(f.has_avx10() && avx512, "avx10");
        set(f.has_amx_tile(), "amx_tile");
    }
    flags
}
