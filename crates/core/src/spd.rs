//! Leitura somente leitura da EEPROM SPD pelos drivers `ee1004` (DDR4), `spd5118` (DDR5) e
//! `at24` (DDR3). O Bira PC Monitor nunca acessa o SMBus diretamente: um acesso errado pode corromper o SPD.

use serde::Serialize;

use crate::{CollectError, Result, i18n::Text};

#[derive(Debug, Clone, Default, Serialize)]
pub struct SpdReport {
    pub modules: Vec<SpdModule>,
    /// Por que não há módulos, ou por que algum falhou.
    pub notes: Vec<Text>,
    /// Preenchido pelas plataformas que nunca dão acesso ao SPD nem aos timings ativos.
    #[serde(skip)]
    pub unsupported: Option<Text>,
}

/// O número de série do módulo é descartado.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpdModule {
    pub bus_address: String,
    pub kind: String,
    pub module_type: String,
    pub size_mib: Option<u64>,
    pub ranks: Option<u32>,
    pub device_width: Option<u32>,
    pub max_mts: u32,
    pub manufacturer: String,
    pub dram_manufacturer: String,
    pub part_number: String,
    /// Ano e semana de fabricação.
    pub manufactured: Option<Text>,
    pub crc_ok: bool,
    /// Perfil além do JEDEC encontrado (XMP ou EXPO).
    pub overclock_profile: Option<String>,
    pub timings_ns: TimingsNs,
    pub jedec: Vec<JedecProfile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TimingsNs {
    pub tck_min: f64,
    pub taa: f64,
    pub trcd: f64,
    pub trp: f64,
    pub tras: f64,
    pub trc: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JedecProfile {
    pub mts: u32,
    pub cl: u32,
    pub trcd: u32,
    pub trp: u32,
    pub tras: u32,
    pub trc: u32,
}

pub fn decode(address: &str, b: &[u8]) -> Result<SpdModule> {
    let need = |len: usize| {
        if b.len() < len {
            Err(CollectError::parse("SPD", t!("{0} bytes lidos, mínimo de {1}", b.len(), len)))
        } else {
            Ok(())
        }
    };
    need(3)?;
    match b[2] {
        0x0B => need(150).and_then(|()| ddr3(address, b)),
        0x0C => need(352).and_then(|()| ddr4(address, b)),
        0x12 => need(554).and_then(|()| ddr5(address, b)),
        other => {
            Err(CollectError::parse("SPD", t!("tipo de memória {0} sem suporte", format!("0x{other:02X}"))))
        }
    }
}

/// Soma o ajuste fino (complemento de dois, em ps) ao valor na base de tempo média.
fn time_ns(units: u32, mtb_ns: f64, fine: u8) -> f64 {
    f64::from(units) * mtb_ns + f64::from(fine as i8) / 1000.0
}

/// Ciclos necessários para `ns`, com a folga de arredondamento prevista pelo JEDEC.
fn cycles(ns: f64, tck: f64) -> u32 {
    (ns / tck - 0.025).ceil().max(0.0) as u32
}

fn profiles(speeds: &[u32], cas: &[u32], t: &TimingsNs) -> Vec<JedecProfile> {
    speeds
        .iter()
        .filter_map(|&mts| {
            let tck = 2000.0 / f64::from(mts);
            // Tolerância de 1 ps: 2933 MT/s é declarado como 0,682 ns.
            if tck < t.tck_min - 0.001 {
                return None;
            }
            let wanted = cycles(t.taa, tck);
            let cl = cas.iter().copied().filter(|c| *c >= wanted).min()?;
            Some(JedecProfile {
                mts,
                cl,
                trcd: cycles(t.trcd, tck),
                trp: cycles(t.trp, tck),
                tras: cycles(t.tras, tck),
                trc: cycles(t.trc, tck),
            })
        })
        .collect()
}

/// Taxa padrão mais próxima, porque o tCK do SPD é arredondado para picossegundos.
fn nominal_mts(tck_ns: f64, speeds: &[u32]) -> u32 {
    let raw = 2000.0 / tck_ns;
    speeds.iter().copied().find(|s| (f64::from(*s) - raw).abs() / raw < 0.01).unwrap_or(raw.round() as u32)
}

fn cas_list(bytes: &[u8], first: u32, step: u32) -> Vec<u32> {
    (0..bytes.len() * 8)
        .filter(|i| bytes[i / 8] >> (i % 8) & 1 == 1)
        .map(|i| first + step * i as u32)
        .collect()
}

fn text(bytes: &[u8]) -> String {
    let s: String = bytes.iter().filter(|b| (0x20..0x7F).contains(*b)).map(|b| *b as char).collect();
    let s = s.trim();
    if s.is_empty() { "N/A".into() } else { s.into() }
}

fn date(year: u8, week: u8) -> Option<Text> {
    let bcd = |b: u8| (b >> 4 <= 9 && b & 0xF <= 9).then(|| (b >> 4) * 10 + (b & 0xF));
    let (y, w) = (bcd(year)?, bcd(week)?);
    (1..=53).contains(&w).then(|| t!("{0}, semana {1}", format!("20{y:02}"), w))
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |crc, b| {
        (0..8).fold(crc ^ u16::from(*b) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 })
    })
}

fn crc_ok(b: &[u8], covered: usize, at: usize) -> bool {
    crc16(&b[..covered]) == u16::from_le_bytes([b[at], b[at + 1]])
}

fn module_type(code: u8) -> String {
    match code & 0x0F {
        1 => "RDIMM",
        2 => "UDIMM",
        3 => "SO-DIMM",
        4 => "LRDIMM",
        _ => return format!("0x{:02X}", code & 0x0F),
    }
    .to_owned()
}

/// Fabricantes do JEP106 mais comuns em memória. Os demais aparecem pelo código.
fn jedec_vendor(bank: u8, id: u8) -> String {
    let name = match (bank & 0x7F, id & 0x7F) {
        (0, 0x2C) => "Micron",
        (0, 0x2D) => "SK Hynix",
        (0, 0x4E) => "Samsung",
        (0, 0x5A) => "Winbond",
        (1, 0x14) => "Smart Modular",
        (1, 0x18) => "Kingston",
        (1, 0x3A) => "PNY",
        (1, 0x4F) => "Transcend",
        (1, 0x7A) => "Apacer",
        (2, 0x1E) => "Corsair",
        (2, 0x7E) => "Elpida",
        (3, 0x0B) => "Nanya",
        (3, 0x13) => "GeIL",
        (3, 0x25) => "Kingmax",
        (4, 0x43) => "Ramaxel",
        (4, 0x48) => "Powerchip",
        (4, 0x4B) => "ADATA",
        (4, 0x4D) => "G.Skill",
        (4, 0x6F) => "Team Group",
        (5, 0x02) => "Patriot",
        (5, 0x1B) => "Crucial",
        (6, 0x53) => "Silicon Power",
        (6, 0x5E) | (10, 0x76) => "Lexar",
        (6, 0x6D) => "V-Color",
        (7, 0x5D) => "Wilk Elektronik (GOODRAM)",
        (8, 0x18) => "Essencore (KLEVV)",
        (8, 0x71) => "Asgard",
        (9, 0x4D) | (10, 0x56) => "Longsys",
        (9, 0x77) => "Netac",
        (10, 0x11) => "CXMT",
        (10, 0x31) => "Biwin",
        (_, 0) => return "N/A".into(),
        _ => return format!("JEDEC 0x{bank:02X}{id:02X}"),
    };
    name.to_owned()
}

const DDR3_SPEEDS: [u32; 6] = [2133, 1866, 1600, 1333, 1066, 800];
const DDR4_SPEEDS: [u32; 7] = [3200, 2933, 2666, 2400, 2133, 1866, 1600];
const DDR5_SPEEDS: [u32; 13] = [8800, 8400, 8000, 7600, 7200, 6800, 6400, 6000, 5600, 5200, 4800, 4400, 4000];

fn ddr3(address: &str, b: &[u8]) -> Result<SpdModule> {
    if b[11] == 0 {
        return Err(CollectError::parse("SPD DDR3", t!("base de tempo zerada")));
    }
    let mtb = f64::from(b[10]) / f64::from(b[11]);
    let timings = TimingsNs {
        tck_min: time_ns(b[12].into(), mtb, b[34]),
        taa: time_ns(b[16].into(), mtb, b[35]),
        trcd: time_ns(b[18].into(), mtb, b[36]),
        trp: time_ns(b[20].into(), mtb, b[37]),
        tras: time_ns(u32::from(b[21] & 0xF) << 8 | u32::from(b[22]), mtb, 0),
        trc: time_ns(u32::from(b[21] >> 4) << 8 | u32::from(b[23]), mtb, b[38]),
    };
    check_tck(&timings)?;
    let density_mbit = (b[4] & 0xF <= 6).then(|| 256u64 << (b[4] & 0xF));
    let width = 4u32 << (b[7] & 7);
    let ranks = u32::from(b[7] >> 3 & 7) + 1;
    let bus = 8u64 << (b[8] & 7);
    let covered = if b[0] & 0x80 != 0 { 117 } else { 126 };
    Ok(SpdModule {
        bus_address: address.into(),
        kind: "DDR3".into(),
        module_type: module_type(b[3]),
        size_mib: density_mbit.map(|d| d / 8 * bus / u64::from(width) * u64::from(ranks)),
        ranks: Some(ranks),
        device_width: Some(width),
        max_mts: nominal_mts(timings.tck_min, &DDR3_SPEEDS),
        manufacturer: jedec_vendor(b[117], b[118]),
        dram_manufacturer: jedec_vendor(b[148], b[149]),
        part_number: text(&b[128..146]),
        manufactured: date(b[120], b[121]),
        crc_ok: crc_ok(b, covered, 126),
        overclock_profile: (b.len() > 177 && b[176..178] == [0x0C, 0x4A]).then(|| "XMP 1.x".into()),
        jedec: profiles(&DDR3_SPEEDS, &cas_list(&b[14..16], 4, 1), &timings),
        timings_ns: timings,
    })
}

fn ddr4(address: &str, b: &[u8]) -> Result<SpdModule> {
    const MTB: f64 = 0.125;
    let timings = TimingsNs {
        tck_min: time_ns(b[18].into(), MTB, b[125]),
        taa: time_ns(b[24].into(), MTB, b[123]),
        trcd: time_ns(b[25].into(), MTB, b[122]),
        trp: time_ns(b[26].into(), MTB, b[121]),
        tras: time_ns(u32::from(b[27] & 0xF) << 8 | u32::from(b[28]), MTB, 0),
        trc: time_ns(u32::from(b[27] >> 4) << 8 | u32::from(b[29]), MTB, b[120]),
    };
    check_tck(&timings)?;
    let density_mbit = match b[4] & 0xF {
        n @ 0..=7 => Some(256u64 << n),
        8 => Some(12 * 1024),
        9 => Some(24 * 1024),
        _ => None,
    };
    let width = 4u32 << (b[12] & 7);
    let ranks = u32::from(b[12] >> 3 & 7) + 1;
    // Em pacotes 3DS cada die empilhado conta como um rank lógico.
    let dies = if b[6] & 3 == 2 { u64::from(b[6] >> 4 & 7) + 1 } else { 1 };
    let bus = 8u64 << (b[13] & 7);
    Ok(SpdModule {
        bus_address: address.into(),
        kind: "DDR4".into(),
        module_type: module_type(b[3]),
        size_mib: density_mbit.map(|d| d / 8 * bus / u64::from(width) * u64::from(ranks) * dies),
        ranks: Some(ranks),
        device_width: Some(width),
        max_mts: nominal_mts(timings.tck_min, &DDR4_SPEEDS),
        manufacturer: jedec_vendor(b[320], b[321]),
        dram_manufacturer: jedec_vendor(b[350], b[351]),
        part_number: text(&b[329..349]),
        manufactured: date(b[323], b[324]),
        crc_ok: crc_ok(b, 126, 126),
        overclock_profile: (b.len() > 385 && b[384..386] == [0x0C, 0x4A]).then(|| "XMP 2.0".into()),
        jedec: profiles(
            &DDR4_SPEEDS,
            // Bit 7 do último byte: a lista começa em CL23 em vez de CL7.
            &cas_list(&[b[20], b[21], b[22], b[23] & 0x3F], if b[23] & 0x80 != 0 { 23 } else { 7 }, 1),
            &timings,
        ),
        timings_ns: timings,
    })
}

fn ddr5(address: &str, b: &[u8]) -> Result<SpdModule> {
    let ps = |at: usize| f64::from(u16::from_le_bytes([b[at], b[at + 1]])) / 1000.0;
    let timings =
        TimingsNs { tck_min: ps(20), taa: ps(30), trcd: ps(32), trp: ps(34), tras: ps(36), trc: ps(38) };
    check_tck(&timings)?;
    let density_gbit = match b[4] & 0x1F {
        1 => Some(4u64),
        2 => Some(8),
        3 => Some(12),
        4 => Some(16),
        5 => Some(24),
        6 => Some(32),
        7 => Some(48),
        8 => Some(64),
        _ => None,
    };
    let dies = match b[4] >> 5 {
        2 => 2,
        3 => 4,
        4 => 8,
        5 => 16,
        _ => 1,
    };
    let width = 4u32 << (b[6] >> 5);
    let ranks = u32::from(b[234] >> 3 & 7) + 1;
    let channels = if b[235] >> 5 == 0 { 1 } else { 2 };
    let bus = (8u64 << (b[235] & 7)) * channels;
    let profile = if b.len() > 641 && b[640..642] == [0x0C, 0x4A] {
        Some("XMP 3.0")
    } else if b.len() > 835 && &b[832..836] == b"EXPO" {
        Some("EXPO")
    } else {
        None
    };
    Ok(SpdModule {
        bus_address: address.into(),
        kind: "DDR5".into(),
        module_type: module_type(b[3]),
        size_mib: density_gbit.map(|d| d * 1024 / 8 * bus / u64::from(width) * u64::from(ranks) * dies),
        ranks: Some(ranks),
        device_width: Some(width),
        max_mts: nominal_mts(timings.tck_min, &DDR5_SPEEDS),
        manufacturer: jedec_vendor(b[512], b[513]),
        dram_manufacturer: jedec_vendor(b[552], b[553]),
        part_number: text(&b[521..551]),
        manufactured: date(b[515], b[516]),
        crc_ok: crc_ok(b, 510, 510),
        overclock_profile: profile.map(str::to_owned),
        jedec: profiles(&DDR5_SPEEDS, &cas_list(&b[24..29], 20, 2), &timings),
        timings_ns: timings,
    })
}

fn check_tck(t: &TimingsNs) -> Result<()> {
    if t.tck_min > 0.1 { Ok(()) } else { Err(CollectError::parse("SPD", t!("tCK mínimo inválido"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EEPROM real de um SO-DIMM ADATA, com o número de série zerado.
    const DDR4: &[u8] = include_bytes!("../tests/fixtures/spd-ddr4-sodimm.bin");

    #[test]
    fn ddr4_matches_decode_dimms() {
        let m = decode("0-0050", DDR4).unwrap();
        assert!(m.crc_ok);
        assert_eq!((m.kind.as_str(), m.module_type.as_str()), ("DDR4", "SO-DIMM"));
        assert_eq!((m.size_mib, m.ranks, m.device_width), (Some(8192), Some(1), Some(8)));
        assert_eq!((m.manufacturer.as_str(), m.dram_manufacturer.as_str()), ("ADATA", "SK Hynix"));
        assert_eq!(m.part_number, "AD4S320038G22-BHYD");
        assert_eq!(m.manufactured.as_ref().unwrap().to_string(), "2022, semana 30");
        assert_eq!(m.max_mts, 3200);
        assert_eq!(m.timings_ns.trc, 45.75);
        // Mesmos ciclos que o decode-dimms 4.4 calcula para este módulo.
        let got: Vec<_> = m.jedec.iter().map(|p| (p.mts, p.cl, p.trcd, p.trp, p.tras)).collect();
        assert_eq!(
            got,
            [
                (3200, 22, 22, 22, 52),
                (2933, 22, 21, 21, 47),
                (2666, 19, 19, 19, 43),
                (2400, 17, 17, 17, 39),
                (2133, 15, 15, 15, 35),
                (1866, 13, 13, 13, 30),
                (1600, 11, 11, 11, 26),
            ]
        );
    }

    #[test]
    fn corruption_is_reported() {
        let mut bad = DDR4.to_vec();
        bad[30] ^= 1;
        assert!(!decode("x", &bad).unwrap().crc_ok);
        assert!(decode("x", &DDR4[..100]).is_err());
        assert!(decode("x", &[]).is_err());
        assert!(decode("x", &[0; 512]).is_err());
    }

    /// Bytes montados pela norma JESD400-5, sem módulo DDR5 real para conferir.
    #[test]
    fn ddr5_layout() {
        let mut b = vec![0u8; 1024];
        b[2] = 0x12;
        b[3] = 0x02;
        b[4] = 0x04; // 16 Gbit
        b[6] = 0x20; // x8
        b[24] = 0b0100_0000; // só CL32
        b[25] = 0b0000_0010; // e CL38
        b[25] |= 0b0000_0100; // e CL40
        for (at, ps) in [(20, 416u16), (30, 16000), (32, 16000), (34, 16000), (36, 32000), (38, 48000)] {
            b[at..at + 2].copy_from_slice(&ps.to_le_bytes());
        }
        b[235] = 0x22; // dois subcanais de 32 bits
        let crc = crc16(&b[..510]).to_le_bytes();
        b[510..512].copy_from_slice(&crc);
        let m = decode("x", &b).unwrap();
        assert!(m.crc_ok);
        assert_eq!((m.size_mib, m.max_mts), (Some(16384), 4800));
        assert_eq!(m.jedec[0], JedecProfile { mts: 4800, cl: 40, trcd: 39, trp: 39, tras: 77, trc: 116 });
    }

    /// DDR3 SO-DIMM sintético, pelo layout do JEDEC: não é a leitura de um módulo real.
    #[test]
    fn ddr3_synthetic_layout() {
        let mut b = [0u8; 256];
        // Tipo, formato, densidade de 4 Gbit, 1 rank x8 e barramento de 64 bits.
        (b[2], b[3], b[4], b[7], b[8]) = (0x0B, 3, 4, 0x01, 3);
        // MTB de 1/8 ns; tCK 1,25 ns, tAA/tRCD/tRP 13,75 ns, tRAS 35 ns, tRC 48,75 ns.
        (b[10], b[11], b[12]) = (1, 8, 10);
        (b[14], b[16], b[18], b[20]) = (0xFE, 110, 110, 110);
        (b[21], b[22], b[23]) = (0x11, 0x18, 0x86);
        (b[117], b[118]) = (0x80, 0x2C);
        let m = decode("0-0050", &b).unwrap();
        assert_eq!((m.kind.as_str(), m.max_mts, m.size_mib), ("DDR3", 1600, Some(4096)));
        assert_eq!((m.manufacturer.as_str(), m.part_number.as_str()), ("Micron", "N/A"));
        assert_eq!((m.jedec[0].cl, m.jedec[0].trcd, m.jedec[0].tras), (11, 11, 28));
        assert!(!m.crc_ok);
        assert!(m.overclock_profile.is_none());
    }

    /// DDR5 sintético, com a marca do EXPO: não é a leitura de um módulo real.
    #[test]
    fn ddr5_synthetic_layout() {
        let mut b = [0u8; 1024];
        // Tipo, SO-DIMM, die de 16 Gbit, x8, um rank e dois subcanais de 32 bits.
        (b[2], b[3], b[4], b[6], b[235]) = (0x12, 3, 4, 0x20, 0x22);
        for (at, ps) in [(20, 416u16), (30, 16640), (32, 16640), (34, 16640), (36, 32000), (38, 48640)] {
            b[at..at + 2].copy_from_slice(&ps.to_le_bytes());
        }
        // CL40 é o bit 10 da lista, que começa em CL20 e anda de 2 em 2.
        b[25] = 0x04;
        b[832..836].copy_from_slice(b"EXPO");
        let m = decode("0-0051", &b).unwrap();
        assert_eq!((m.kind.as_str(), m.max_mts, m.size_mib), ("DDR5", 4800, Some(16384)));
        assert_eq!(m.overclock_profile.as_deref(), Some("EXPO"));
        assert_eq!((m.jedec[0].mts, m.jedec[0].cl), (4800, 40));
        b[20..22].copy_from_slice(&[0, 0]);
        assert!(decode("0-0051", &b).is_err());
        assert!(decode("0-0051", &b[..100]).is_err());
    }
}
