//! Codinomes por família/modelo/stepping. O kernel não expõe este dado, então é uma tabela.

/// Codinome e litografia. `None` se o modelo não estiver na tabela.
pub fn lookup(vendor: &str, family: u32, model: u32, stepping: u32) -> Option<(&'static str, &'static str)> {
    match vendor {
        "GenuineIntel" if family == 6 => intel(model, stepping),
        "AuthenticAMD" => amd(family, model),
        _ => None,
    }
}

fn intel(model: u32, stepping: u32) -> Option<(&'static str, &'static str)> {
    Some(match model {
        0x2A => ("Sandy Bridge", "32 nm"),
        0x2D => ("Sandy Bridge-E/EP", "32 nm"),
        0x3A => ("Ivy Bridge", "22 nm"),
        0x3E => ("Ivy Bridge-E/EP", "22 nm"),
        0x3C | 0x45 | 0x46 => ("Haswell", "22 nm"),
        0x3F => ("Haswell-E/EP", "22 nm"),
        0x3D | 0x47 => ("Broadwell", "14 nm"),
        0x4F | 0x56 => ("Broadwell-E/EP/DE", "14 nm"),
        0x4E | 0x5E => ("Skylake", "14 nm"),
        0x55 => match stepping {
            0..=4 => ("Skylake-X/SP", "14 nm"),
            5..=9 => ("Cascade Lake", "14 nm"),
            _ => ("Cooper Lake", "14 nm"),
        },
        0x8E => match stepping {
            0..=9 => ("Kaby Lake", "14 nm"),
            10 => ("Kaby Lake-R / Coffee Lake-U", "14 nm"),
            11 => ("Whiskey Lake", "14 nm"),
            _ => ("Whiskey Lake / Comet Lake", "14 nm"),
        },
        0x9E => match stepping {
            0..=9 => ("Kaby Lake", "14 nm"),
            _ => ("Coffee Lake", "14 nm"),
        },
        0xA5 | 0xA6 => ("Comet Lake", "14 nm"),
        0x66 => ("Cannon Lake", "10 nm"),
        0x7D | 0x7E => ("Ice Lake", "10 nm"),
        0x6A | 0x6C => ("Ice Lake-SP/D", "10 nm"),
        0x8C | 0x8D => ("Tiger Lake", "10 nm SuperFin"),
        0xA7 => ("Rocket Lake", "14 nm"),
        0x97 | 0x9A => ("Alder Lake", "Intel 7"),
        0xBE => ("Alder Lake-N", "Intel 7"),
        0xB7 | 0xBA | 0xBF => ("Raptor Lake", "Intel 7"),
        0x8F => ("Sapphire Rapids", "Intel 7"),
        0xCF => ("Emerald Rapids", "Intel 7"),
        0xAD | 0xAE => ("Granite Rapids", "Intel 3"),
        0xAF => ("Sierra Forest", "Intel 3"),
        0xAA | 0xAC => ("Meteor Lake", "Intel 4"),
        0xB5 => ("Arrow Lake-U", "Intel 3"),
        0xC5 | 0xC6 => ("Arrow Lake", "TSMC N3B"),
        0xBD => ("Lunar Lake", "TSMC N3B"),
        0xCC => ("Panther Lake", "Intel 18A"),
        0x5C => ("Apollo Lake", "14 nm"),
        0x7A => ("Gemini Lake", "14 nm"),
        0x96 => ("Elkhart Lake", "10 nm"),
        0x9C => ("Jasper Lake", "10 nm"),
        _ => return None,
    })
}

fn amd(family: u32, model: u32) -> Option<(&'static str, &'static str)> {
    Some(match (family, model) {
        (0x17, 0x01) => ("Zen (Summit Ridge / Naples)", "14 nm"),
        (0x17, 0x08) => ("Zen+ (Pinnacle Ridge)", "12 nm"),
        (0x17, 0x11) => ("Zen (Raven Ridge)", "14 nm"),
        (0x17, 0x18) => ("Zen+ (Picasso)", "12 nm"),
        (0x17, 0x20) => ("Zen (Dali)", "14 nm"),
        (0x17, 0x31) => ("Zen 2 (Rome / Castle Peak)", "7 nm"),
        (0x17, 0x60) => ("Zen 2 (Renoir)", "7 nm"),
        (0x17, 0x68) => ("Zen 2 (Lucienne)", "7 nm"),
        (0x17, 0x71) => ("Zen 2 (Matisse)", "7 nm"),
        (0x17, 0x90 | 0x91) => ("Zen 2 (Van Gogh)", "7 nm / 6 nm"),
        (0x17, 0xA0) => ("Zen 2 (Mendocino)", "6 nm"),
        (0x19, 0x01) => ("Zen 3 (Milan)", "7 nm"),
        (0x19, 0x08) => ("Zen 3 (Chagall)", "7 nm"),
        (0x19, 0x21) => ("Zen 3 (Vermeer)", "7 nm"),
        (0x19, 0x50) => ("Zen 3 (Cezanne / Barceló)", "7 nm"),
        (0x19, 0x40..=0x4F) => ("Zen 3+ (Rembrandt)", "6 nm"),
        (0x19, 0x10..=0x1F) => ("Zen 4 (Genoa)", "5 nm"),
        (0x19, 0x60..=0x6F) => ("Zen 4 (Raphael / Dragon Range)", "5 nm"),
        (0x19, 0x70..=0x7F) => ("Zen 4 (Phoenix / Hawk Point)", "4 nm"),
        (0x19, 0xA0..=0xAF) => ("Zen 4c (Bergamo / Siena)", "5 nm"),
        (0x1A, 0x00..=0x0F) => ("Zen 5 (Turin)", "4 nm"),
        (0x1A, 0x10..=0x1F) => ("Zen 5c (Turin Dense)", "3 nm"),
        (0x1A, 0x20..=0x2F) => ("Zen 5 (Strix Point)", "4 nm"),
        (0x1A, 0x40..=0x4F) => ("Zen 5 (Granite Ridge / Fire Range)", "4 nm"),
        (0x1A, 0x60..=0x6F) => ("Zen 5 (Krackan Point)", "4 nm"),
        (0x1A, 0x70..=0x7F) => ("Zen 5 (Strix Halo)", "4 nm"),
        _ => return None,
    })
}

/// Fabricante do núcleo ARM, pelo campo `implementer` do registrador MIDR.
pub fn arm_vendor(implementer: u32) -> Option<&'static str> {
    Some(match implementer {
        0x41 => "ARM",
        0x42 => "Broadcom",
        0x43 => "Cavium",
        0x46 => "Fujitsu",
        0x48 => "HiSilicon",
        0x4E => "NVIDIA",
        0x50 => "APM",
        0x51 => "Qualcomm",
        0x53 => "Samsung",
        0x56 => "Marvell",
        0x61 => "Apple",
        0x69 => "Intel",
        0x6D => "Microsoft",
        0xC0 => "Ampere",
        _ => return None,
    })
}

/// Tipo de núcleo, pelos campos `implementer` e `part` do MIDR. Os códigos são os publicados pelos
/// fabricantes; é identificação do núcleo, não do chip que o contém.
pub fn arm_core(implementer: u32, part: u32) -> Option<&'static str> {
    Some(match (implementer, part) {
        (0x41, 0xB76) => "ARM1176",
        (0x41, 0xC07) => "Cortex-A7",
        (0x41, 0xC08) => "Cortex-A8",
        (0x41, 0xC09) => "Cortex-A9",
        (0x41, 0xC0F) => "Cortex-A15",
        (0x41, 0xD03) => "Cortex-A53",
        (0x41, 0xD04) => "Cortex-A35",
        (0x41, 0xD05) => "Cortex-A55",
        (0x41, 0xD07) => "Cortex-A57",
        (0x41, 0xD08) => "Cortex-A72",
        (0x41, 0xD09) => "Cortex-A73",
        (0x41, 0xD0A) => "Cortex-A75",
        (0x41, 0xD0B) => "Cortex-A76",
        (0x41, 0xD0C) => "Neoverse-N1",
        (0x41, 0xD0D) => "Cortex-A77",
        (0x41, 0xD40) => "Neoverse-V1",
        (0x41, 0xD41) => "Cortex-A78",
        (0x41, 0xD44) => "Cortex-X1",
        (0x41, 0xD46) => "Cortex-A510",
        (0x41, 0xD47) => "Cortex-A710",
        (0x41, 0xD48) => "Cortex-X2",
        (0x41, 0xD49) => "Neoverse-N2",
        (0x41, 0xD4B) => "Cortex-A78C",
        (0x41, 0xD4D) => "Cortex-A715",
        (0x41, 0xD4E) => "Cortex-X3",
        (0x41, 0xD4F) => "Neoverse-V2",
        (0x41, 0xD80) => "Cortex-A520",
        (0x41, 0xD81) => "Cortex-A720",
        (0x41, 0xD82) => "Cortex-X4",
        (0x41, 0xD84) => "Neoverse-V3",
        (0x41, 0xD85) => "Cortex-X925",
        (0x41, 0xD87) => "Cortex-A725",
        (0x41, 0xD8E) => "Neoverse-N3",
        (0x43, 0x0AF) => "ThunderX2",
        (0x46, 0x001) => "A64FX",
        (0x4E, 0x004) => "Carmel",
        (0x51, 0x001) => "Oryon",
        (0x51, 0x800) => "Falkor-V1/Kryo",
        (0x51, 0x804) => "Kryo-4XX-Gold",
        (0x51, 0x805) => "Kryo-4XX-Silver",
        (0x61, 0x022) => "Icestorm (M1)",
        (0x61, 0x023) => "Firestorm (M1)",
        (0x61, 0x024) => "Icestorm (M1 Pro)",
        (0x61, 0x025) => "Firestorm (M1 Pro)",
        (0x61, 0x028) => "Icestorm (M1 Max)",
        (0x61, 0x029) => "Firestorm (M1 Max)",
        (0x61, 0x032) => "Blizzard (M2)",
        (0x61, 0x033) => "Avalanche (M2)",
        (0x61, 0x034) => "Blizzard (M2 Pro)",
        (0x61, 0x035) => "Avalanche (M2 Pro)",
        (0x61, 0x038) => "Blizzard (M2 Max)",
        (0x61, 0x039) => "Avalanche (M2 Max)",
        (0x6D, 0xD49) => "Azure Cobalt 100",
        (0xC0, 0xAC3) => "Ampere-1",
        (0xC0, 0xAC4) => "Ampere-1a",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Varre todo o espaço de códigos: nenhuma entrada das tabelas pode ficar em branco.
    #[test]
    fn every_table_entry_is_filled_in() {
        let mut found = 0;
        for model in 0..=0xFF {
            for stepping in 0..=15 {
                if let Some((name, node)) = lookup("GenuineIntel", 6, model, stepping) {
                    assert!(!name.is_empty() && !node.is_empty());
                }
            }
            for family in [0x10, 0x15, 0x16, 0x17, 0x19, 0x1A] {
                if let Some((name, node)) = lookup("AuthenticAMD", family, model, 0) {
                    assert!(!name.is_empty() && !node.is_empty());
                    found += 1;
                }
            }
        }
        for implementer in 0..=0xFF {
            for part in 0..=0xFFF {
                if let Some(name) = arm_core(implementer, part) {
                    assert!(arm_vendor(implementer).is_some(), "{name} sem fabricante");
                    found += 1;
                }
            }
        }
        assert!(found > 100);
    }

    #[test]
    fn known_and_unknown_models() {
        let name = |v, f, m, s| lookup(v, f, m, s).map(|n| n.0);
        assert_eq!(name("GenuineIntel", 6, 0x55, 7), Some("Cascade Lake"));
        assert_eq!(name("GenuineIntel", 6, 0x8E, 10), Some("Kaby Lake-R / Coffee Lake-U"));
        assert_eq!(name("GenuineIntel", 6, 0x9E, 12), Some("Coffee Lake"));
        assert_eq!(name("AuthenticAMD", 0x19, 0x21, 0), Some("Zen 3 (Vermeer)"));
        assert_eq!(name("AuthenticAMD", 0x99, 0, 0), None);
        assert_eq!(name("GenuineIntel", 6, 0xFF, 0), None);
        assert_eq!(name("ARM", 8, 0, 0), None);
        assert_eq!((arm_vendor(0x61), arm_core(0x61, 0x023)), (Some("Apple"), Some("Firestorm (M1)")));
        assert_eq!((arm_vendor(0x99), arm_core(0x41, 0xFFF)), (None, None));
    }
}
