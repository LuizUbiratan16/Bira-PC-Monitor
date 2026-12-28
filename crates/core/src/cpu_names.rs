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
