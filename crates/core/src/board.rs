use serde::Serialize;

use crate::{Metric, Result, i18n::Text, smbios};

/// Placa-mãe e firmware. Números de série e UUID ficam de fora de propósito.
#[derive(Debug, Clone, Serialize)]
pub struct BoardInfo {
    pub system_vendor: Metric<String>,
    pub system_name: Metric<String>,
    pub vendor: Metric<String>,
    pub model: Metric<String>,
    pub revision: Metric<String>,
    pub bios_vendor: Metric<String>,
    pub bios_version: Metric<String>,
    pub bios_date: Metric<String>,
    pub bios_release: Metric<String>,
    pub ec_release: Metric<String>,
    pub boot_mode: Metric<Text>,
    pub secure_boot: Metric<Text>,
    pub chassis: Metric<Text>,
    pub host_bridge: Metric<String>,
    pub chipset: Metric<String>,
}

impl BoardInfo {
    /// Todos os campos indisponíveis pelo mesmo motivo.
    pub fn unavailable(reason: impl Into<Text>) -> Self {
        let reason = reason.into();
        Self {
            system_vendor: Metric::na(&reason),
            system_name: Metric::na(&reason),
            vendor: Metric::na(&reason),
            model: Metric::na(&reason),
            revision: Metric::na(&reason),
            bios_vendor: Metric::na(&reason),
            bios_version: Metric::na(&reason),
            bios_date: Metric::na(&reason),
            bios_release: Metric::na(&reason),
            ec_release: Metric::na(&reason),
            boot_mode: Metric::na(&reason),
            secure_boot: Metric::na(&reason),
            chassis: Metric::na(&reason),
            host_bridge: Metric::na(&reason),
            chipset: Metric::na(&reason),
        }
    }

    /// O que a tabela SMBIOS diz. Boot, Secure Boot e chipset não estão nela: cabem à plataforma.
    pub fn from_smbios(table: &[u8]) -> Result<Self> {
        let mut board = Self::unavailable(t!("o firmware não preencheu este campo no SMBIOS"));
        // Só a primeira estrutura de cada tipo: uma dock pode trazer outra placa e outro gabinete.
        let mut seen = [false; 4];
        smbios::for_each(table, |kind, s| {
            match seen.get_mut(usize::from(kind)) {
                Some(seen) if !*seen => *seen = true,
                _ => return,
            }
            let text = |at, field| filled(s.string(at), field);
            // 0xFF significa que o firmware não informa a versão.
            let release = |major, minor, field: &str| match (s.byte(major), s.byte(minor)) {
                (Some(a), Some(b)) if (a, b) != (0xFF, 0xFF) => Metric::ok(format!("{a}.{b}")),
                _ => filled(String::new(), field),
            };
            match kind {
                0 => {
                    board.bios_vendor = text(0x04, "bios_vendor");
                    board.bios_version = text(0x05, "bios_version");
                    board.bios_date = text(0x08, "bios_date");
                    board.bios_release = release(0x14, 0x15, "bios_release");
                    board.ec_release = release(0x16, 0x17, "ec_firmware_release");
                }
                1 => {
                    board.system_vendor = text(0x04, "sys_vendor");
                    board.system_name = text(0x05, "product_name");
                }
                2 => {
                    board.vendor = text(0x04, "board_vendor");
                    board.model = text(0x05, "board_name");
                    board.revision = text(0x06, "board_version");
                }
                // O bit 7 indica apenas se há trava.
                _ => {
                    if let Some(code) = s.byte(0x05) {
                        board.chassis = Metric::ok(chassis_name(&(code & 0x7F).to_string()));
                    }
                }
            }
        })?;
        Ok(board)
    }
}

/// Um campo do SMBIOS, ou N/A se o fabricante deixou em branco ou com o texto de fábrica.
pub fn filled(value: String, field: &str) -> Metric<String> {
    const PLACEHOLDERS: [&str; 5] =
        ["", "To be filled by O.E.M.", "Default string", "System Product Name", "Not Specified"];
    if PLACEHOLDERS.contains(&value.as_str()) {
        Metric::na(t!("o fabricante não preencheu {0} no SMBIOS", field.to_owned()))
    } else {
        Metric::ok(value)
    }
}

/// Nome do tipo de gabinete, pelo código do SMBIOS.
pub fn chassis_name(code: &str) -> Text {
    match code {
        "3" => t!("Desktop"),
        "4" => t!("Desktop baixo perfil"),
        "6" => t!("Mini torre"),
        "7" => t!("Torre"),
        "8" => t!("Portátil"),
        "9" => Text::raw("Laptop"),
        "10" => t!("Notebook"),
        "13" => t!("All-in-one"),
        "14" => t!("Sub-notebook"),
        "17" => t!("Servidor"),
        "23" => Text::raw("Rack"),
        "30" => t!("Tablet"),
        "31" => t!("Conversível"),
        "32" => t!("Destacável"),
        "35" => t!("Mini PC"),
        _ => t!("Tipo SMBIOS {0}", code.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_from_the_smbios_table() {
        use crate::smbios::tests::structure;
        let bios = |ec: [u8; 2]| {
            let set: [(usize, &[u8]); 5] = [(4, &[1]), (5, &[2]), (8, &[3]), (0x14, &[1, 27]), (0x16, &ec)];
            structure(0, 0x18, &set, &["Dell Inc.", "1.27.1", "08/25/2026"])
        };
        let mut table = bios([0xFF, 0xFF]);
        table.extend(structure(1, 0x1B, &[(4, &[1]), (5, &[2])], &["Dell Inc.", "Latitude"]));
        table.extend(structure(2, 0x0F, &[(4, &[1]), (5, &[2])], &["Dell Inc.", "Default string"]));
        table.extend(structure(3, 0x16, &[(5, &[0x80 | 10])], &["Dell Inc."]));
        // A placa de uma dock não substitui a do computador.
        table.extend(structure(2, 0x0F, &[(4, &[1])], &["Dock"]));

        let b = BoardInfo::from_smbios(&table).unwrap();
        assert_eq!(b.bios_version.value.as_deref(), Some("1.27.1"));
        assert_eq!(b.bios_release.value.as_deref(), Some("1.27"));
        assert!(b.ec_release.note.unwrap().to_string().contains("ec_firmware_release"));
        assert_eq!(b.system_name.value.as_deref(), Some("Latitude"));
        assert_eq!(b.vendor.value.as_deref(), Some("Dell Inc."));
        assert!(!b.model.is_available() && !b.revision.is_available());
        assert_eq!(b.chassis.value, Some(chassis_name("10")));
        assert_eq!(BoardInfo::from_smbios(&bios([3, 9])).unwrap().ec_release.value.as_deref(), Some("3.9"));
        assert!(BoardInfo::from_smbios(&[]).is_err());
    }

    #[test]
    fn chassis_codes() {
        for code in ["3", "4", "6", "7", "8", "10", "13", "14", "17", "30", "31", "32", "35"] {
            assert!(matches!(chassis_name(code), Text::Key(_, ref args) if args.is_empty()), "{code}");
        }
        assert_eq!(chassis_name("9"), Text::raw("Laptop"));
        assert_eq!(chassis_name("23"), Text::raw("Rack"));
        assert!(chassis_name("99").to_string().contains("99"));
        let board = BoardInfo::unavailable(Text::raw("sem DMI"));
        assert!(!board.model.is_available() && !board.chassis.is_available());
    }
}
