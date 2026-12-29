//! Formatos do Windows, interpretados a partir de bytes e textos já lidos.

use std::{collections::BTreeMap, time::Duration};

use bira_core::{
    Metric,
    cpu::{CacheInfo, CacheKind, LogicalCpu, mark_core_kinds},
    t,
};

/// O que se extrai de `GetLogicalProcessorInformationEx`.
#[derive(Debug, Default, PartialEq)]
pub struct Topology {
    pub cpus: Vec<LogicalCpu>,
    pub cores: usize,
    pub sockets: usize,
    pub caches: Vec<CacheInfo>,
    /// Número da primeira CPU de cada grupo de processadores.
    offsets: Vec<usize>,
}

/// Grupo de processadores e bits das CPUs dentro dele.
type Mask = (u16, u64);

const CORE: u32 = 0;
const CACHE: u32 = 2;
const PACKAGE: u32 = 3;

impl Topology {
    /// Número corrido da CPU, como o usado nos sensores.
    pub fn index(&self, group: u16, number: usize) -> Option<usize> {
        let index = self.offsets.get(usize::from(group))? + number;
        self.cpus.iter().any(|c| c.cpu == index).then_some(index)
    }

    /// Grupo e número dentro dele de cada CPU, na ordem de [`Self::cpus`].
    pub fn locations(&self) -> impl Iterator<Item = (usize, u16, usize)> {
        self.cpus.iter().map(|c| {
            let group = self.offsets.iter().rposition(|o| *o <= c.cpu).unwrap_or(0);
            (c.cpu, group as u16, c.cpu - self.offsets[group])
        })
    }

    /// Lê os registros `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX`, de tamanho variável.
    pub fn parse(mut data: &[u8]) -> Self {
        let (mut cores, mut packages, mut caches) = (Vec::new(), Vec::new(), Vec::new());
        let mut classes = Vec::new();
        while let (Some(kind), Some(size)) = (dword(data, 0), dword(data, 4)) {
            let Some(record) = data.get(..size as usize).filter(|r| r.len() >= 8) else { break };
            match kind {
                CORE => {
                    cores.push(masks(record, 30, 32));
                    classes.push(record.get(9).copied().unwrap_or(0));
                }
                PACKAGE => packages.push(masks(record, 30, 32)),
                CACHE => caches.extend(cache(record).map(|c| (c, masks(record, 38, 40)))),
                _ => {}
            }
            data = &data[size as usize..];
        }

        // O Windows dá a cada core uma classe de eficiência, maior nos cores de desempenho. No ARM pode
        // haver mais de uma classe de desempenho, então ali só a menor conta como eficiente.
        let (lowest, highest) = (classes.iter().min().copied(), classes.iter().max().copied());
        let is_efficient = |class: u8| {
            lowest != highest
                && if cfg!(target_arch = "aarch64") { Some(class) == lowest } else { Some(class) != highest }
        };

        let mut widths = BTreeMap::<u16, usize>::new();
        for (group, mask) in cores.iter().flatten() {
            let width = widths.entry(*group).or_default();
            *width = (*width).max(64 - mask.leading_zeros() as usize);
        }
        let mut offsets = Vec::new();
        let mut next = 0;
        for group in 0..=widths.keys().last().copied().unwrap_or(0) {
            offsets.push(next);
            next += widths.get(&group).copied().unwrap_or(0);
        }

        let mut cpus: Vec<LogicalCpu> = Vec::new();
        for (core, list) in cores.iter().enumerate() {
            for (group, mask) in list {
                let bits = (0..64).filter(|b| mask >> b & 1 == 1);
                cpus.extend(bits.map(|bit| {
                    LogicalCpu {
                        cpu: offsets[usize::from(*group)] + bit,
                        package: packages
                            .iter()
                            .position(|p| p.iter().any(|(g, m)| g == group && m >> bit & 1 == 1))
                            .unwrap_or(0) as i64,
                        core: core as i64,
                        kind: None,
                    }
                }));
            }
        }
        cpus.sort_by_key(|c| c.cpu);
        let numbered = caches.into_iter().map(|(mut cache, masks): (CacheInfo, Vec<Mask>)| {
            let list: Vec<usize> = masks
                .iter()
                .filter_map(|(group, mask)| Some((offsets.get(usize::from(*group))?, mask)))
                .flat_map(|(offset, mask)| {
                    (0..64).filter(move |b| mask >> b & 1 == 1).map(move |b| offset + b)
                })
                .collect();
            if !list.is_empty() {
                cache.groups = vec![list];
            }
            cache
        });
        let caches = merge(numbered.collect());
        let efficient =
            cpus.iter().filter(|c| is_efficient(classes[c.core as usize])).map(|c| c.cpu).collect();
        mark_core_kinds(&mut cpus, &caches, &efficient);
        Self { cpus, cores: cores.len(), sockets: packages.len(), caches, offsets }
    }
}

fn word(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn dword(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Lista de `GROUP_AFFINITY`: a máscara tem o tamanho de um ponteiro, seguida do grupo e de reserva.
fn masks(record: &[u8], count_at: usize, at: usize) -> Vec<Mask> {
    const POINTER: usize = size_of::<usize>();
    // Antes do Windows 10 20H2 o contador da cache era reservado, com zero, e havia uma só máscara.
    let count = usize::from(word(record, count_at).unwrap_or(0)).max(1);
    let list = record.get(at..).unwrap_or_default().as_chunks::<{ POINTER + 8 }>().0.iter().take(count);
    list.map(|c| {
        let mut mask = [0; 8];
        mask[..POINTER].copy_from_slice(&c[..POINTER]);
        (word(c, POINTER).unwrap_or(0), u64::from_le_bytes(mask))
    })
    .collect()
}

fn cache(r: &[u8]) -> Option<CacheInfo> {
    let kind = match dword(r, 16)? {
        0 => CacheKind::Unified,
        1 => CacheKind::Instruction,
        2 => CacheKind::Data,
        _ => return None,
    };
    let (ways, line, size) = (r[9], u32::from(word(r, 10)?), dword(r, 12)?);
    // 0xFF indica uma cache totalmente associativa.
    let ways = (ways != 0 && ways != 0xFF).then_some(u32::from(ways));
    let unknown = t!("o Windows não informa este dado da cache");
    Some(CacheInfo {
        level: u32::from(r[8]),
        kind,
        size_kib: u64::from(size) / 1024,
        instances: 1,
        ways: Metric::from_option(ways, &unknown),
        sets: Metric::from_option(ways.and_then(|w| size.checked_div(w * line)), &unknown),
        line_bytes: Metric::from_option((line > 0).then_some(line), unknown),
        shared_by: masks(r, 38, 40).iter().map(|(_, m)| m.count_ones() as usize).sum::<usize>().max(1),
        groups: Vec::new(),
    })
}

/// Junta as iguais. Em CPUs híbridas, P-cores e E-cores geram linhas separadas.
fn merge(all: Vec<CacheInfo>) -> Vec<CacheInfo> {
    let mut caches: Vec<CacheInfo> = Vec::new();
    for mut cache in all {
        let same = |c: &&mut CacheInfo| {
            CacheInfo { instances: 1, groups: Vec::new(), ..(**c).clone() }
                == CacheInfo { groups: Vec::new(), ..cache.clone() }
        };
        match caches.iter_mut().find(same) {
            Some(same) => {
                same.instances += 1;
                same.groups.append(&mut cache.groups);
            }
            None => caches.push(cache),
        }
    }
    caches.sort_by_key(|c| (c.level, c.kind, std::cmp::Reverse(c.size_kib)));
    caches
}

/// Instância do contador `Processor Information`: `0,3` é a CPU 3 do grupo 0. Totais dão `None`.
pub fn parse_instance(name: &str) -> Option<(u16, usize)> {
    let (group, number) = name.split_once(',')?;
    Some((group.parse().ok()?, number.parse().ok()?))
}

/// Revisão do microcode no registro. Conforme a versão do Windows são 4 bytes, ou 8 com o valor
/// em uma das metades.
pub fn parse_microcode(raw: &[u8]) -> Option<String> {
    let revision = [dword(raw, 4), dword(raw, 0)].into_iter().flatten().find(|v| *v != 0)?;
    Some(format!("0x{revision:x}"))
}

/// Ids de um dispositivo PCI, tirados de textos como `PCI\VEN_8086&DEV_7D01&CC_060000`.
#[derive(Debug, Default, PartialEq)]
pub struct HardwareIds {
    pub vendor: u32,
    pub device: u32,
    pub class: u32,
    pub subsystem: Option<(u32, u32)>,
    pub revision: Option<u32>,
}

pub fn parse_hardware_ids(ids: &[String]) -> Option<HardwareIds> {
    let field = |name: &str, digits: usize| {
        ids.iter().find_map(|id| {
            let value = id.split(['\\', '&']).find_map(|part| part.strip_prefix(name))?;
            (value.len() == digits).then(|| u32::from_str_radix(value, 16).ok())?
        })
    };
    Some(HardwareIds {
        vendor: field("VEN_", 4)?,
        device: field("DEV_", 4)?,
        class: field("CC_", 6).or_else(|| Some(field("CC_", 4)? << 8))?,
        // O dispositivo vem nos 16 bits altos e o fabricante nos baixos.
        subsystem: field("SUBSYS_", 8).map(|s| (s & 0xFFFF, s >> 16)),
        revision: field("REV_", 2),
    })
}

/// Tira o cabeçalho `RawSMBIOSData` e devolve só a tabela.
pub fn smbios_table(raw: &[u8]) -> Option<&[u8]> {
    let length = dword(raw, 4)? as usize;
    raw.get(8..8 + length)
}

/// Uso entre duas leituras de `GetSystemTimes`, em (ocioso, kernel, usuário). O kernel inclui o ocioso.
pub fn busy_percent(before: (u64, u64, u64), after: (u64, u64, u64)) -> Option<f64> {
    let total = (after.1 + after.2).checked_sub(before.1 + before.2).filter(|t| *t > 0)?;
    let idle = after.0.saturating_sub(before.0).min(total);
    Some(100.0 * (total - idle) as f64 / total as f64)
}

/// Uso da engine mais ocupada, a partir do tempo ocupado de cada uma em unidades de 100 ns.
///
/// `None` se o driver reiniciou entre as leituras, quando os contadores recomeçam.
pub fn busiest(before: &[i64], now: &[i64], elapsed: Duration) -> Option<f64> {
    let elapsed = elapsed.as_secs_f64() * 1e7;
    if elapsed <= 0.0 || before.len() != now.len() || before.iter().zip(now).any(|(b, n)| n < b) {
        return None;
    }
    before
        .iter()
        .zip(now)
        .map(|(b, n)| (n - b) as f64 / elapsed * 100.0)
        .reduce(f64::max)
        .map(|l| l.min(100.0))
}

/// Potência média entre duas leituras de `(segundos, joules)`.
pub fn watts(before: (f64, f64), now: (f64, f64)) -> Option<f64> {
    let (seconds, joules) = (now.0 - before.0, now.1 - before.1);
    (seconds > 0.0 && joules >= 0.0).then_some(joules / seconds)
}

/// Link PCIe em texto, no mesmo formato do Linux. `speed` é a geração.
pub fn pcie_link(speed: u32, width: u32) -> Option<String> {
    let rate = match speed {
        1 => "2.5",
        2 => "5.0",
        3 => "8.0",
        4 => "16.0",
        5 => "32.0",
        6 => "64.0",
        _ => return None,
    };
    (1..=32).contains(&width).then(|| format!("x{width} @ {rate} GT/s"))
}

/// Os quatro dígitos hexadecimais depois de `prefix` em um id de dispositivo.
pub fn hex_after(id: &str, prefix: &str) -> Option<u32> {
    let id = id.to_ascii_uppercase();
    let at = id.find(prefix)? + prefix.len();
    u32::from_str_radix(id.get(at..at + 4)?, 16).ok()
}

/// O padrão mais novo entre os tipos `DOT11_PHY_TYPE` que o adaptador aceita.
pub fn wifi_standard(phys: &[i32]) -> Option<&'static str> {
    match phys.iter().max()? {
        11 => Some("Wi-Fi 7 (802.11be)"),
        10 => Some("Wi-Fi 6 (802.11ax)"),
        8 => Some("Wi-Fi 5 (802.11ac)"),
        7 => Some("Wi-Fi 4 (802.11n)"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn device_ids_and_wifi_standards() {
        assert_eq!(hex_after(r"USB\VID_8087&PID_0033\5&290E2439", "PID_"), Some(0x0033));
        assert_eq!(hex_after(r"INTELAUDIO\FUNC_01&VEN_10EC&DEV_0236", "VEN_"), Some(0x10EC));
        assert_eq!((hex_after("ACPI", "VEN_"), hex_after("VEN_1", "VEN_")), (None, None));
        assert_eq!(wifi_standard(&[5, 6, 7, 4, 8, 10]), Some("Wi-Fi 6 (802.11ax)"));
        assert_eq!((wifi_standard(&[]), wifi_standard(&[4])), (None, None));
    }

    use super::*;

    fn affinity(group: u16, mask: usize) -> Vec<u8> {
        let mut b = mask.to_le_bytes().to_vec();
        b.extend(group.to_le_bytes());
        b.extend([0; 6]);
        b
    }

    fn record(kind: u32, body: &[u8], mask: Vec<u8>) -> Vec<u8> {
        let mut b = kind.to_le_bytes().to_vec();
        b.extend(((8 + body.len() + mask.len()) as u32).to_le_bytes());
        b.extend(body);
        b.extend(mask);
        b
    }

    fn processor(kind: u32, group: u16, mask: usize) -> Vec<u8> {
        let mut body = [0; 24];
        body[22] = 1;
        record(kind, &body, affinity(group, mask))
    }

    fn cache(level: u8, ways: u8, kib: u32, kind: u32, mask: usize) -> Vec<u8> {
        let mut body = vec![level, ways, 64, 0];
        body.extend((kib * 1024).to_le_bytes());
        body.extend(kind.to_le_bytes());
        body.extend([0; 20]);
        record(CACHE, &body, affinity(0, mask))
    }

    #[test]
    fn hybrid_topology_and_caches() {
        // Um P-core com duas threads e dois E-cores que dividem a L2.
        let data = [
            processor(CORE, 0, 0b0011),
            cache(1, 12, 48, 2, 0b0011),
            cache(2, 16, 2048, 0, 0b0011),
            processor(CORE, 0, 0b0100),
            cache(1, 8, 32, 2, 0b0100),
            processor(CORE, 0, 0b1000),
            cache(1, 8, 32, 2, 0b1000),
            cache(2, 16, 2048, 0, 0b1100),
            cache(3, 0xFF, 12288, 0, 0b1111),
            cache(1, 8, 32, 3, 1),
            processor(PACKAGE, 0, 0b1111),
        ]
        .concat();
        let t = Topology::parse(&data);
        assert_eq!((t.cpus.len(), t.cores, t.sockets), (4, 3, 1));
        assert_eq!(t.cpus.iter().map(|c| c.core).collect::<Vec<_>>(), [0, 0, 1, 2]);
        let summary: Vec<_> =
            t.caches.iter().map(|c| (c.level, c.size_kib, c.instances, c.shared_by)).collect();
        assert_eq!(summary, [(1, 48, 1, 2), (1, 32, 2, 1), (2, 2048, 2, 2), (3, 12288, 1, 4)]);
        assert_eq!(t.caches[2].groups, [vec![0, 1], vec![2, 3]]);
        assert!(t.cpus.iter().all(|c| c.kind.is_none()), "as classes são iguais");
        assert_eq!(t.caches[0].sets.value, Some(64));
        assert!(!t.caches[3].ways.is_available() && !t.caches[3].sets.is_available());
    }

    #[cfg(not(target_arch = "aarch64"))]
    #[test]
    fn efficiency_class_and_l3_separate_the_core_types() {
        use bira_core::cpu::CoreKind::{Efficiency, LowPower, Performance};
        let core = |class: u8, mask| {
            let mut r = processor(CORE, 0, mask);
            r[9] = class;
            r
        };
        let data = [
            core(1, 0b0011),
            core(0, 0b0100),
            core(0, 0b1000),
            cache(3, 12, 12288, 0, 0b0111),
            processor(PACKAGE, 0, 0b1111),
        ]
        .concat();
        let kinds: Vec<_> = Topology::parse(&data).cpus.iter().map(|c| c.kind.unwrap()).collect();
        assert_eq!(kinds, [Performance, Performance, Efficiency, LowPower]);
    }

    #[test]
    fn processor_groups_are_numbered_in_sequence() {
        let data = [
            processor(CORE, 0, 0b01),
            processor(CORE, 0, 0b10),
            processor(CORE, 1, 0b11),
            processor(PACKAGE, 0, 0b11),
            processor(PACKAGE, 1, 0b11),
        ]
        .concat();
        let t = Topology::parse(&data);
        assert_eq!((t.cores, t.sockets), (3, 2));
        assert_eq!((t.index(0, 1), t.index(1, 0), t.index(1, 1)), (Some(1), Some(2), Some(3)));
        assert_eq!((t.index(1, 2), t.index(2, 0)), (None, None));
        assert_eq!(t.locations().collect::<Vec<_>>(), [(0, 0, 0), (1, 0, 1), (2, 1, 0), (3, 1, 1)]);
        assert_eq!(t.cpus[3].package, 1);
    }

    #[test]
    fn damaged_topology_does_not_panic() {
        assert_eq!(Topology::parse(&[]).cpus.len(), 0);
        assert_eq!(Topology::parse(&[0; 40]).cpus.len(), 0);
        let whole = processor(CORE, 0, 1);
        for cut in 0..whole.len() {
            assert_eq!(Topology::parse(&whole[..cut]).cores, 0);
        }
        // Registros curtos, com o tamanho declarado certo.
        for kind in [CORE, CACHE, PACKAGE] {
            Topology::parse(&record(kind, &[], Vec::new()));
        }
    }

    #[test]
    fn counter_instances() {
        assert_eq!(parse_instance("1,12"), Some((1, 12)));
        assert_eq!(parse_instance("0,_Total"), None);
        assert_eq!(parse_instance("_Total"), None);
    }

    #[test]
    fn microcode_layouts() {
        assert_eq!(parse_microcode(&[0x2A, 0, 0, 0]).as_deref(), Some("0x2a"));
        assert_eq!(parse_microcode(&[0, 0, 0, 0, 0x2A, 0, 0, 0]).as_deref(), Some("0x2a"));
        assert_eq!(parse_microcode(&[0x2A, 0, 0, 0, 0, 0, 0, 0]).as_deref(), Some("0x2a"));
        assert_eq!(parse_microcode(&[0; 8]), None);
        assert_eq!(parse_microcode(&[]), None);
    }

    #[test]
    fn pci_ids() {
        let list = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let ids = parse_hardware_ids(&list(&[
            r"PCI\VEN_8086&DEV_7D01&SUBSYS_0CB01028&REV_04",
            r"PCI\VEN_8086&DEV_7D01&CC_060000",
            r"PCI\VEN_8086&DEV_7D01&CC_0600",
        ]))
        .unwrap();
        assert_eq!((ids.vendor, ids.device, ids.class), (0x8086, 0x7D01, 0x0006_0000));
        assert_eq!((ids.subsystem, ids.revision), (Some((0x1028, 0x0CB0)), Some(4)));
        assert_eq!(parse_hardware_ids(&list(&[r"PCI\VEN_8086&DEV_7D01&CC_0601"])).unwrap().class, 0x060100);
        assert_eq!(parse_hardware_ids(&list(&["ACPI\\PNP0A08"])), None);
    }

    #[test]
    fn smbios_header() {
        assert_eq!(smbios_table(&[0, 3, 4, 0, 2, 0, 0, 0, 7, 8]), Some(&[7, 8][..]));
        assert_eq!(smbios_table(&[0, 3, 4, 0, 9, 0, 0, 0, 7, 8]), None);
        assert_eq!(smbios_table(&[0, 3]), None);
    }

    #[test]
    fn kernel_time_includes_idle() {
        assert_eq!(busy_percent((100, 150, 50), (170, 230, 70)), Some(30.0));
        assert_eq!(busy_percent((100, 150, 50), (100, 150, 50)), None);
        assert_eq!(busy_percent((0, 10, 10), (500, 60, 60)), Some(0.0));
    }

    #[test]
    fn gpu_load_is_the_busiest_engine() {
        let second = Duration::from_secs(1);
        assert_eq!(busiest(&[0, 100], &[2_500_000, 1_000_100], second), Some(25.0));
        // O relógio do kernel e o do programa podem divergir um pouco.
        assert_eq!(busiest(&[0], &[10_100_000], second), Some(100.0));
        assert_eq!(busiest(&[500], &[10], second), None);
        assert_eq!(busiest(&[0], &[10], Duration::ZERO), None);
        assert_eq!(busiest(&[], &[], second), None);
    }

    #[test]
    fn gpu_power_comes_from_the_energy_counter() {
        assert_eq!(watts((10.0, 100.0), (12.0, 130.0)), Some(15.0));
        assert_eq!(watts((10.0, 100.0), (10.0, 130.0)), None);
        assert_eq!(watts((10.0, 100.0), (11.0, 2.0)), None);
    }

    #[test]
    fn pcie_link_matches_the_linux_text() {
        assert_eq!(pcie_link(4, 16).as_deref(), Some("x16 @ 16.0 GT/s"));
        assert_eq!(pcie_link(0, 0), None);
        assert_eq!(pcie_link(3, 0), None);
    }
}
