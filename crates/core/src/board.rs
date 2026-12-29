use serde::Serialize;

use crate::{Metric, i18n::Text};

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
