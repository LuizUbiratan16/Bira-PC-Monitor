//! Chip, arquitetura e litografia das GPUs, e quem montou a placa.
//!
//! O sistema não informa estes dados. A Intel é reconhecida pela faixa do Device ID; AMD e NVIDIA,
//! pelo nome do chip no `pci.ids`, como `GA104 [GeForce RTX 3070]`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    pub codename: &'static str,
    pub architecture: &'static str,
    pub lithography: &'static str,
}

const fn chip(codename: &'static str, architecture: &'static str, lithography: &'static str) -> Chip {
    Chip { codename, architecture, lithography }
}

fn intel(device: u32) -> Option<Chip> {
    Some(match (device >> 8, device & 0xFF) {
        (0x16, _) => chip("Broadwell", "Gen8", "14 nm"),
        (0x19, _) => chip("Skylake", "Gen9", "14 nm"),
        (0x59, _) => chip("Kaby Lake", "Gen9.5", "14 nm"),
        (0x3E, _) => chip("Coffee Lake", "Gen9.5", "14 nm"),
        (0x9B, _) => chip("Comet Lake", "Gen9.5", "14 nm"),
        (0x8A, _) => chip("Ice Lake", "Gen11", "10 nm"),
        (0x9A, _) => chip("Tiger Lake", "Xe-LP (Gen12)", "10 nm SuperFin"),
        (0x4C, _) => chip("Rocket Lake", "Xe-LP (Gen12)", "14 nm"),
        (0x49, _) => chip("DG1", "Xe-LP (Gen12)", "10 nm SuperFin"),
        (0x46, _) => chip("Alder Lake", "Xe-LP (Gen12)", "Intel 7"),
        (0xA7, _) => chip("Raptor Lake", "Xe-LP (Gen12)", "Intel 7"),
        (0x56, _) => chip("Alchemist", "Xe-HPG", "TSMC N6"),
        (0x7D, 0x40 | 0x45 | 0x55 | 0xD5) => chip("Meteor Lake", "Xe-LPG", "TSMC N5"),
        (0x7D, 0x41 | 0x51 | 0x67 | 0xD1) => chip("Arrow Lake", "Xe-LPG", "TSMC N5"),
        (0x64, _) => chip("Lunar Lake", "Xe2-LPG", "TSMC N3B"),
        (0xE2, _) => chip("Battlemage", "Xe2-HPG", "TSMC N5"),
        _ => return None,
    })
}

/// Começo do nome no `pci.ids`, a arquitetura e a litografia.
const NVIDIA: &[(&str, &str, &str)] = &[
    ("GB20", "Blackwell", "TSMC 4N"),
    ("AD10", "Ada Lovelace", "TSMC 4N"),
    ("GA100", "Ampere", "TSMC N7"),
    ("GA10", "Ampere", "Samsung 8N"),
    ("TU1", "Turing", "TSMC 12FFN"),
    ("GV100", "Volta", "TSMC 12FFN"),
    ("GP107", "Pascal", "Samsung 14LPP"),
    ("GP108", "Pascal", "Samsung 14LPP"),
    ("GP10", "Pascal", "TSMC 16FF"),
    ("GM", "Maxwell", "28 nm"),
    ("GK", "Kepler", "28 nm"),
    ("GF", "Fermi", "40 nm"),
];

const AMD: &[(&str, &str, &str)] = &[
    ("Navi 48", "RDNA 4", "TSMC N4P"),
    ("Navi 44", "RDNA 4", "TSMC N4P"),
    ("Navi 33", "RDNA 3", "TSMC N6"),
    ("Navi 3", "RDNA 3", "TSMC N5 + N6"),
    ("Navi 24", "RDNA 2", "TSMC N6"),
    ("Navi 2", "RDNA 2", "TSMC N7"),
    ("Navi 1", "RDNA", "TSMC N7"),
    ("Vega 20", "GCN 5.1", "TSMC N7"),
    ("Vega 1", "GCN 5", "GF 14LPP"),
    ("Ellesmere", "GCN 4", "GF 14LPP"),
    ("Baffin", "GCN 4", "GF 14LPP"),
    ("Lexa", "GCN 4", "GF 14LPP"),
    ("Strix", "RDNA 3.5", "TSMC N4P"),
    ("Phoenix", "RDNA 3", "TSMC N4"),
    ("Rembrandt", "RDNA 2", "TSMC N6"),
    ("Raphael", "RDNA 2", "TSMC N6"),
    ("Cezanne", "GCN 5.1", "TSMC N7"),
    ("Lucienne", "GCN 5.1", "TSMC N7"),
    ("Renoir", "GCN 5.1", "TSMC N7"),
    ("Picasso", "GCN 5", "GF 12LP"),
    ("Raven Ridge", "GCN 5", "GF 14LPP"),
];

/// O chip como `(codinome, arquitetura, litografia)`. `pci_name` é o nome do `pci.ids`, se houver.
pub fn lookup(vendor: u32, device: u32, pci_name: Option<&str>) -> Option<(String, String, String)> {
    let table = match vendor {
        0x8086 => {
            let c = intel(device)?;
            return Some((c.codename.into(), c.architecture.into(), c.lithography.into()));
        }
        0x10DE => NVIDIA,
        0x1002 => AMD,
        _ => return None,
    };
    let codename = pci_name?.split(['[', '/']).next()?.trim();
    let (_, architecture, lithography) = table.iter().find(|(prefix, ..)| codename.starts_with(prefix))?;
    Some((codename.to_owned(), (*architecture).to_owned(), (*lithography).to_owned()))
}

/// Marca da placa ou do computador, pelo Subsystem Vendor ID.
pub fn board_maker(id: u32) -> Option<&'static str> {
    Some(match id {
        0x1002 => "AMD",
        0x1025 => "Acer",
        0x1028 => "Dell",
        0x103C => "HP",
        0x1043 => "ASUS",
        0x106B => "Apple",
        0x10B0 => "Gainward",
        0x10DE => "NVIDIA",
        0x1414 => "Microsoft",
        0x144D => "Samsung",
        0x1458 => "Gigabyte",
        0x1462 => "MSI",
        0x148C => "PowerColor",
        0x1558 => "Clevo",
        0x1569 => "Palit",
        0x1682 | 0x1EAE => "XFX",
        0x174B | 0x1DA2 => "Sapphire",
        0x17AA => "Lenovo",
        0x1849 => "ASRock",
        0x196E => "PNY",
        0x19DA => "Zotac",
        0x1B4C => "GALAX",
        0x3842 => "EVGA",
        0x7377 => "Colorful",
        0x8086 => "Intel",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips() {
        let name = |vendor, device, pci| lookup(vendor, device, pci).map(|c| (c.0, c.1));
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(name(0x8086, 0x9A78, None), pair("Tiger Lake", "Xe-LP (Gen12)"));
        assert_eq!(name(0x8086, 0x7D45, None), pair("Meteor Lake", "Xe-LPG"));
        assert_eq!(name(0x10DE, 0x2504, Some("GA106 [GeForce RTX 3060]")), pair("GA106", "Ampere"));
        // O prefixo mais específico precisa vir antes.
        assert_eq!(lookup(0x10DE, 0, Some("GP107 [GeForce GTX 1050 Ti]")).unwrap().2, "Samsung 14LPP");
        assert_eq!(lookup(0x1002, 0, Some("Navi 33 [Radeon RX 7600]")).unwrap().2, "TSMC N6");
        assert_eq!(name(0x1002, 0x73BF, Some("Navi 21 [Radeon RX 6900 XT]")), pair("Navi 21", "RDNA 2"));
        assert_eq!(name(0x10DE, 0x2504, None), None);
        assert_eq!(name(0x1234, 0x1111, Some("QEMU")), None);
    }
}
