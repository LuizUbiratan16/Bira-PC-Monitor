//! Parser da tabela SMBIOS (a mesma fonte do `dmidecode`): memória aqui, placa em [`crate::board`].
//!
//! No Linux o arquivo só é legível pelo root; a UI pode pedir autorização e entregar os bytes aqui.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{CollectError, Result, i18n::Text};

pub const TABLE_PATH: &str = "/sys/firmware/dmi/tables/DMI";

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SmbiosMemory {
    pub slots: u32,
    pub max_capacity_mib: Option<u64>,
    pub ecc: Option<Text>,
    pub modules: Vec<MemoryDevice>,
}

/// Estrutura do tipo 17. O número de série é descartado.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MemoryDevice {
    pub locator: String,
    pub bank: String,
    /// `None` em slot vazio.
    pub size_mib: Option<u64>,
    /// `None` se o firmware não informar.
    pub form_factor: Option<&'static str>,
    pub kind: Option<&'static str>,
    pub rated_mts: Option<u32>,
    pub configured_mts: Option<u32>,
    pub configured_volts: Option<f64>,
    pub ranks: Option<u8>,
    /// Largura de dados do módulo, sem os bits de ECC.
    pub data_bits: Option<u16>,
    pub manufacturer: String,
    pub part_number: String,
}

impl MemoryDevice {
    /// Tipo e formato, como `DDR4 SODIMM`.
    pub fn description(&self) -> String {
        [self.kind, self.form_factor].into_iter().flatten().collect::<Vec<_>>().join(" ")
    }
}

impl SmbiosMemory {
    pub fn populated(&self) -> impl Iterator<Item = &MemoryDevice> {
        self.modules.iter().filter(|m| m.size_mib.is_some())
    }

    /// Um módulo de cada canal, pelo nome que o firmware dá ao canal nos locators.
    fn by_channel(&self) -> BTreeMap<String, &MemoryDevice> {
        self.populated()
            .filter_map(|m| Some((channel_name(&m.locator).or_else(|| channel_name(&m.bank))?, m)))
            .collect()
    }

    /// Canais com módulo instalado, quando o firmware os nomeia nos locators.
    pub fn channels(&self) -> Option<usize> {
        Some(self.by_channel().len()).filter(|n| *n > 0)
    }

    /// Soma da largura de dados dos canais em uso.
    pub fn bus_width_bits(&self) -> Option<u32> {
        self.by_channel().values().map(|m| m.data_bits.map(u32::from)).sum::<Option<u32>>().filter(|w| *w > 0)
    }
}

/// Extrai o identificador que vem depois de "channel": `Controller0-ChannelA` vira `CONTROLLER0-A`.
fn channel_name(text: &str) -> Option<String> {
    let upper = text.to_ascii_uppercase();
    let at = upper.find("CHANNEL")?;
    let id: String = upper[at + 7..]
        .trim_start_matches([' ', '-', '_'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let id = id.split("DIMM").next().unwrap_or_default();
    (!id.is_empty()).then(|| format!("{}{id}", &upper[..at]))
}

pub fn parse(table: &[u8]) -> Result<SmbiosMemory> {
    let mut memory = SmbiosMemory::default();
    for_each(table, |kind, s| match kind {
        16 if s.byte(5) == Some(3) => {
            memory.slots += u32::from(s.word(0x0D).unwrap_or(0));
            memory.ecc = s.byte(6).and_then(ecc_name);
            let kib = match s.dword(0x07) {
                Some(0x8000_0000) => s.qword(0x0F).map(|bytes| bytes / 1024),
                other => other.map(u64::from),
            };
            if let Some(kib) = kib {
                *memory.max_capacity_mib.get_or_insert(0) += kib / 1024;
            }
        }
        17 => memory.modules.push(memory_device(s)),
        _ => {}
    })?;
    Ok(memory)
}

/// Clocks do processador segundo o firmware, em MHz. `None` se ele não os preencheu.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProcessorClocks {
    pub bus: Option<u16>,
    /// Máximo que a placa declara para o processador instalado.
    pub max: Option<u16>,
}

/// Lê a primeira estrutura do tipo 4.
pub fn processor_clocks(table: &[u8]) -> Result<ProcessorClocks> {
    let mut clocks = None;
    for_each(table, |kind, s| {
        if kind == 4 && clocks.is_none() {
            let mhz = |at| s.word(at).filter(|v| *v != 0);
            clocks = Some(ProcessorClocks { bus: mhz(0x12), max: mhz(0x14) });
        }
    })?;
    Ok(clocks.unwrap_or_default())
}

/// Encaixe e tensão do processador. `None` no que o firmware não preencheu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessorSocket {
    pub package: Option<String>,
    pub volts: Option<f64>,
}

/// Lê a primeira estrutura do tipo 4.
pub fn processor_socket(table: &[u8]) -> Result<ProcessorSocket> {
    let mut found = None;
    for_each(table, |kind, s| {
        if kind == 4 && found.is_none() {
            // Sem um código conhecido vale o nome que a placa dá ao soquete, como `U3E1`.
            let package = match s.byte(0x19).and_then(socket_name) {
                Some(name) => Some(name.to_owned()),
                None => Some(s.string(0x04)).filter(|name| !name.is_empty()),
            };
            // Com o bit 7 ligado, os outros sete são a tensão em décimos de volt.
            let volts = s.byte(0x11).filter(|v| v & 0x80 != 0 && v & 0x7F != 0);
            let volts = volts.map(|v| f64::from(v & 0x7F) / 10.0);
            found = Some(ProcessorSocket { package, volts });
        }
    })?;
    Ok(found.unwrap_or_default())
}

/// Campo "Processor Upgrade" da especificação SMBIOS 3.7.
fn socket_name(code: u8) -> Option<&'static str> {
    const FIRST: u8 = 0x0D;
    const NAMES: [&str; 68] = [
        "Socket 423",
        "Socket 462",
        "Socket 478",
        "Socket 754",
        "Socket 940",
        "Socket 939",
        "mPGA604",
        "LGA771",
        "LGA775",
        "S1",
        "AM2",
        "Socket F",
        "LGA1366",
        "G34",
        "AM3",
        "C32",
        "LGA1156",
        "LGA1567",
        "PGA988A",
        "BGA1288",
        "rPGA988B",
        "BGA1023",
        "BGA1224",
        "LGA1155",
        "LGA1356",
        "LGA2011",
        "FS1",
        "FS2",
        "FM1",
        "FM2",
        "LGA2011-3",
        "LGA1356-3",
        "LGA1150",
        "BGA1168",
        "BGA1234",
        "BGA1364",
        "AM4",
        "LGA1151",
        "BGA1356",
        "BGA1440",
        "BGA1515",
        "LGA3647-1",
        "SP3",
        "SP3r2",
        "LGA2066",
        "BGA1392",
        "BGA1510",
        "BGA1528",
        "LGA4189",
        "LGA1200",
        "LGA4677",
        "LGA1700",
        "BGA1744",
        "BGA1781",
        "BGA1211",
        "BGA2422",
        "LGA1211",
        "LGA2422",
        "LGA5773",
        "BGA5773",
        "AM5",
        "SP5",
        "SP6",
        "BGA883",
        "BGA1190",
        "BGA4129",
        "LGA4710",
        "LGA7529",
    ];
    NAMES.get(usize::from(code.checked_sub(FIRST)?)).copied()
}

/// Percorre as estruturas da tabela, com o tipo de cada uma.
pub(crate) fn for_each(table: &[u8], mut visit: impl FnMut(u8, &Structure)) -> Result<()> {
    let mut rest = table;
    let mut structures = 0_u32;
    while rest.len() >= 4 {
        let (kind, len) = (rest[0], rest[1] as usize);
        if len < 4 || len > rest.len() {
            return Err(CollectError::parse("SMBIOS", t!("estrutura {0} com tamanho inválido", structures)));
        }
        let (body, tail) = rest.split_at(len);
        // A área de strings termina em dois NUL seguidos.
        let end = tail.windows(2).position(|w| w == [0, 0]).unwrap_or(tail.len());
        let strings: Vec<String> =
            tail[..end].split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).trim().to_owned()).collect();
        if kind == 127 {
            break;
        }
        visit(kind, &Structure { body, strings: &strings });
        structures += 1;
        rest = tail.get(end + 2..).unwrap_or_default();
    }
    if structures == 0 {
        return Err(CollectError::parse("SMBIOS", t!("tabela vazia")));
    }
    Ok(())
}

pub(crate) struct Structure<'a> {
    body: &'a [u8],
    strings: &'a [String],
}

impl Structure<'_> {
    pub(crate) fn byte(&self, at: usize) -> Option<u8> {
        self.body.get(at).copied()
    }
    fn word(&self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.body.get(at..at + 2)?.try_into().ok()?))
    }
    fn dword(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.body.get(at..at + 4)?.try_into().ok()?))
    }
    fn qword(&self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(self.body.get(at..at + 8)?.try_into().ok()?))
    }
    pub(crate) fn string(&self, at: usize) -> String {
        let index = self.byte(at).unwrap_or(0) as usize;
        index.checked_sub(1).and_then(|i| self.strings.get(i)).cloned().unwrap_or_default()
    }
}

fn memory_device(s: &Structure) -> MemoryDevice {
    let size_mib = match s.word(0x0C) {
        None | Some(0 | 0xFFFF) => None,
        Some(0x7FFF) => s.dword(0x1C).map(|v| u64::from(v & 0x7FFF_FFFF)),
        // Bit 15 ligado: valor em KiB.
        Some(v) if v & 0x8000 != 0 => Some(u64::from(v & 0x7FFF) / 1024),
        Some(v) => Some(u64::from(v)),
    };
    let speed = |at| s.word(at).filter(|v| *v != 0 && *v != 0xFFFF).map(u32::from);
    MemoryDevice {
        locator: s.string(0x10),
        bank: s.string(0x11),
        size_mib,
        form_factor: s.byte(0x0E).and_then(form_factor),
        kind: s.byte(0x12).and_then(memory_type),
        rated_mts: speed(0x15),
        configured_mts: speed(0x20),
        configured_volts: s.word(0x26).filter(|v| *v != 0).map(|mv| f64::from(mv) / 1000.0),
        ranks: s.byte(0x1B).map(|a| a & 0x0F).filter(|r| *r != 0),
        data_bits: s.word(0x0A).filter(|v| *v != 0 && *v != 0xFFFF),
        manufacturer: s.string(0x17),
        part_number: s.string(0x1A),
    }
}

fn ecc_name(code: u8) -> Option<Text> {
    Some(match code {
        3 => t!("Sem ECC"),
        4 => t!("Paridade"),
        5 => t!("ECC de 1 bit"),
        6 => t!("ECC de múltiplos bits"),
        7 => Text::raw("CRC"),
        _ => return None,
    })
}

fn form_factor(code: u8) -> Option<&'static str> {
    Some(match code {
        0x05 => "Chip",
        0x09 => "DIMM",
        0x0B => "Row of chips",
        0x0D => "SODIMM",
        0x10 => "Die",
        0x11 => "CAMM",
        _ => return None,
    })
}

fn memory_type(code: u8) -> Option<&'static str> {
    Some(match code {
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn structure(kind: u8, len: usize, set: &[(usize, &[u8])], strings: &[&str]) -> Vec<u8> {
        let mut body = vec![0u8; len];
        body[0] = kind;
        body[1] = len as u8;
        for (at, bytes) in set {
            body[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        for s in strings {
            body.extend(s.as_bytes());
            body.push(0);
        }
        if strings.is_empty() {
            body.push(0);
        }
        body.push(0);
        body
    }

    fn module(locator: &str, size: u16) -> Vec<u8> {
        structure(
            17,
            0x28,
            &[
                (0x0A, &64u16.to_le_bytes()),
                (0x0C, &size.to_le_bytes()),
                (0x0E, &[0x0D]),
                (0x10, &[1]),
                (0x12, &[0x1A]),
                (0x15, &3200u16.to_le_bytes()),
                (0x17, &[2]),
                (0x1B, &[1]),
                (0x20, &2667u16.to_le_bytes()),
                (0x26, &1200u16.to_le_bytes()),
            ],
            &[locator, "ACME"],
        )
    }

    #[test]
    fn memory_structures() {
        let mut table = structure(0, 0x18, &[], &["BIOS"]);
        table.extend(structure(
            16,
            0x17,
            &[(5, &[3]), (6, &[3]), (7, &(64u32 << 20).to_le_bytes()), (0x0D, &[2, 0])],
            &[],
        ));
        table.extend(module("Controller0-ChannelA-DIMM0", 8192));
        table.extend(module("Controller1-ChannelA-DIMM0", 0));
        table.extend(structure(127, 4, &[], &[]));

        let m = parse(&table).unwrap();
        assert_eq!((m.slots, m.max_capacity_mib), (2, Some(65536)));
        assert_eq!(m.modules.len(), 2);
        assert_eq!((m.channels(), m.bus_width_bits()), (Some(1), Some(64)));
        let first = &m.modules[0];
        assert_eq!(first.size_mib, Some(8192));
        assert_eq!((first.kind, first.manufacturer.as_str()), (Some("DDR4"), "ACME"));
        assert_eq!((first.rated_mts, first.configured_mts), (Some(3200), Some(2667)));
        assert_eq!(first.configured_volts, Some(1.2));
        assert_eq!(m.modules[1].size_mib, None);
    }

    #[test]
    fn processor_clocks_from_the_firmware() {
        let cpu = |bus: u16, max: u16| {
            structure(4, 0x30, &[(0x12, &bus.to_le_bytes()), (0x14, &max.to_le_bytes())], &["U3E1"])
        };
        let mut table = cpu(100, 4900);
        table.extend(cpu(133, 3000));
        let first = ProcessorClocks { bus: Some(100), max: Some(4900) };
        assert_eq!(processor_clocks(&table).unwrap(), first);
        assert_eq!(processor_clocks(&cpu(0, 0)).unwrap(), ProcessorClocks::default());
        assert_eq!(processor_clocks(&module("A", 1)).unwrap(), ProcessorClocks::default());
        assert!(processor_clocks(&[]).is_err());
    }

    #[test]
    fn processor_socket_from_the_firmware() {
        let cpu = |upgrade: u8, volts: u8| {
            structure(4, 0x30, &[(0x04, &[1]), (0x11, &[volts]), (0x19, &[upgrade])], &["U3E1"])
        };
        let socket = |table: &[u8]| {
            let s = processor_socket(table).unwrap();
            (s.package, s.volts)
        };
        let named = |name: &str| Some(name.to_owned());
        // Os dois extremos da tabela e um valor do meio prendem a ordem dela.
        assert_eq!(socket(&cpu(0x0D, 0)), (named("Socket 423"), None));
        assert_eq!(socket(&cpu(0x31, 0x80 | 12)), (named("AM4"), Some(1.2)));
        assert_eq!(socket(&cpu(0x40, 0x02)), (named("LGA1700"), None));
        assert_eq!(socket(&cpu(0x50, 0)), (named("LGA7529"), None));
        // Notebooks costumam responder "Other".
        assert_eq!(socket(&cpu(0x01, 0)), (named("U3E1"), None));
        assert_eq!(socket(&module("A", 1)), (None, None));
    }

    #[test]
    fn channel_names() {
        assert_ne!(channel_name("Controller0-ChannelA"), channel_name("Controller1-ChannelA"));
        assert_eq!(channel_name("P0 CHANNEL B").as_deref(), Some("P0 B"));
        assert_eq!(channel_name("DIMM 0"), None);
    }

    #[test]
    fn damaged_table_is_an_error() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[17, 200, 0, 0, 1]).is_err());
        assert!(parse(&[17, 1, 0, 0, 1]).is_err());
    }
}
