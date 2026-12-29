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
    pub tpm: Metric<String>,
    /// Rede, áudio, USB e o que mais vem na placa ou ligado a ela.
    pub devices: Vec<BoardDevice>,
    /// Slots de expansão e conectores externos que o firmware descreve no SMBIOS.
    pub slots: Vec<BoardSlot>,
    pub ports: Vec<String>,
}

/// Um dispositivo da placa. Endereços MAC e números de série ficam de fora de propósito.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardDevice {
    pub kind: DeviceKind,
    pub name: String,
    /// O padrão ou modelo que o nome não diz, como `Bluetooth 5.4`.
    pub detail: Option<String>,
    /// `PCI` ou `USB`.
    pub bus: &'static str,
    /// Fabricante e dispositivo, em hexadecimal.
    pub id: String,
    pub driver: Metric<String>,
    pub driver_version: Metric<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum DeviceKind {
    WiFi,
    Bluetooth,
    Ethernet,
    Audio,
    Usb,
    Storage,
    Npu,
}

impl DeviceKind {
    /// Pela classe PCI de 24 bits. `None` para o que a aba não lista, como pontes e GPUs.
    pub fn from_pci_class(class: u32) -> Option<Self> {
        Some(match (class >> 16, class >> 8 & 0xFF) {
            (0x02, 0x80) => Self::WiFi,
            (0x0D, 0x11) => Self::Bluetooth,
            (0x02, 0x00) => Self::Ethernet,
            (0x04, 0x01 | 0x03) => Self::Audio,
            (0x0C, 0x03) => Self::Usb,
            (0x01, _) => Self::Storage,
            (0x12, _) => Self::Npu,
            _ => return None,
        })
    }

    pub fn label(self) -> Text {
        match self {
            Self::WiFi => Text::raw("Wi-Fi"),
            Self::Bluetooth => Text::raw("Bluetooth"),
            Self::Ethernet => Text::raw("Ethernet"),
            Self::Audio => t!("Áudio"),
            Self::Usb => t!("Controlador USB"),
            Self::Storage => t!("Controlador de armazenamento"),
            Self::Npu => Text::raw("NPU"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardSlot {
    pub name: String,
    /// Como `PCIe 3.0 x4`. `None` se o código não é conhecido.
    pub kind: Option<String>,
    /// `None` se o firmware não informa.
    pub in_use: Option<bool>,
}

impl BoardSlot {
    /// Tipo e ocupação, como `PCIe 4.0 x16, em uso`.
    pub fn summary(&self) -> String {
        let state = self.in_use.map(|used| if used { t!("em uso") } else { t!("livre") }.to_string());
        let parts: Vec<_> = self.kind.clone().into_iter().chain(state).collect();
        if parts.is_empty() { "N/A".into() } else { parts.join(", ") }
    }
}

/// Tipo de slot do SMBIOS, dos que existem em placas atuais.
fn slot_kind(code: u8) -> Option<String> {
    let m2 = match code {
        0x06 => return Some("PCI".into()),
        0x14 => "M.2 (key A)",
        0x15 => "M.2 (key E)",
        0x16 => "M.2 (key B)",
        0x17 => "M.2 (key M)",
        _ => "",
    };
    if !m2.is_empty() {
        return Some(m2.into());
    }
    // Cada geração ocupa seis códigos: sem largura, x1, x2, x4, x8 e x16.
    let (first, name) =
        [(0xBE, "PCIe 5.0"), (0xB8, "PCIe 4.0"), (0xB1, "PCIe 3.0"), (0xAB, "PCIe 2.0"), (0xA5, "PCIe")]
            .into_iter()
            .find(|(first, _)| (*first..first + 6).contains(&code))?;
    let width = ["", " x1", " x2", " x4", " x8", " x16"][usize::from(code - first)];
    Some(format!("{name}{width}"))
}

/// Nome comercial de um codec de áudio, quando os códigos do fabricante o revelam.
pub fn audio_codec(vendor: u32, device: u32) -> Option<String> {
    if vendor != 0x10EC {
        return None;
    }
    // A Realtek usa o número do modelo como código, com algumas exceções.
    let model = match device {
        0x0899 => "898".into(),
        0x0900 => "1150".into(),
        0x0B00 => "1200".into(),
        0x1168 => "1220".into(),
        0x0200..0x0900 => format!("{device:X}"),
        _ => return None,
    };
    model.bytes().all(|b| b.is_ascii_digit()).then(|| format!("Realtek ALC{model}"))
}

/// Versão do Bluetooth pelo código LMP do rádio.
pub fn bluetooth_version(lmp: u8) -> Option<&'static str> {
    const VERSIONS: [&str; 15] = [
        "1.0b", "1.1", "1.2", "2.0", "2.1", "3.0", "4.0", "4.1", "4.2", "5.0", "5.1", "5.2", "5.3", "5.4",
        "6.0",
    ];
    VERSIONS.get(usize::from(lmp)).copied()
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
            tpm: Metric::na(&reason),
            devices: Vec::new(),
            slots: Vec::new(),
            ports: Vec::new(),
        }
    }

    /// Completa o que só a tabela SMBIOS tem, quando ela chega depois, como na leitura autorizada
    /// no Linux. O resto já veio do sistema.
    pub fn add_smbios(&mut self, table: &[u8]) {
        let Ok(found) = Self::from_smbios(table) else { return };
        (self.slots, self.ports) = (found.slots, found.ports);
        if !self.tpm.is_available() && found.tpm.is_available() {
            self.tpm = found.tpm;
        }
    }

    /// O que a tabela SMBIOS diz. Boot, Secure Boot e chipset não estão nela: cabem à plataforma.
    pub fn from_smbios(table: &[u8]) -> Result<Self> {
        let mut board = Self::unavailable(t!("o firmware não preencheu este campo no SMBIOS"));
        // Só a primeira estrutura de cada tipo: uma dock pode trazer outra placa e outro gabinete.
        let mut seen = [false; 4];
        smbios::for_each(table, |kind, s| {
            match kind {
                // Conector sem tipo externo fica dentro do gabinete.
                8 if s.byte(0x07).is_some_and(|external| external != 0) => {
                    let name = [s.string(0x06), s.string(0x04)].into_iter().find(|n| !n.is_empty());
                    board.ports.extend(name);
                }
                9 => board.slots.push(BoardSlot {
                    name: s.string(0x04),
                    kind: s.byte(0x05).and_then(slot_kind),
                    in_use: match s.byte(0x07) {
                        Some(3) => Some(false),
                        Some(4) => Some(true),
                        _ => None,
                    },
                }),
                43 => board.tpm = tpm(s),
                _ => {}
            }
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

fn tpm(s: &smbios::Structure) -> Metric<String> {
    let vendor: String =
        (4..8).filter_map(|i| s.byte(i)).filter(u8::is_ascii_graphic).map(char::from).collect();
    match (s.byte(8), s.byte(9)) {
        (Some(major), Some(minor)) if major != 0 => {
            Metric::ok(format!("TPM {major}.{minor} ({vendor})").replace(" ()", ""))
        }
        _ => filled(String::new(), "TPM"),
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
    fn slots_ports_and_tpm() {
        use crate::smbios::tests::structure;
        let mut table = structure(8, 9, &[(4, &[1]), (6, &[2]), (7, &[0xFF, 0x1C])], &["JHDMI1", "HDMI"]);
        table.extend(structure(8, 9, &[(4, &[1]), (6, &[2])], &["JFAN1", "None"]));
        table.extend(structure(9, 0x18, &[(4, &[1, 0xA6, 8, 3])], &["WWAN"]));
        table.extend(structure(9, 0x18, &[(4, &[1, 0xC3, 13, 4])], &["PCIEX16"]));
        table.extend(structure(9, 0x18, &[(4, &[1, 0x01, 0, 2])], &["?"]));
        table.extend(structure(43, 0x1F, &[(4, b"STM\0\x02\0")], &["TPM 2.0"]));
        let b = BoardInfo::from_smbios(&table).unwrap();
        assert_eq!(b.ports, ["HDMI"]);
        let slot = |name: &str, kind: Option<&str>, in_use| BoardSlot {
            name: name.into(),
            kind: kind.map(Into::into),
            in_use,
        };
        assert_eq!(
            b.slots,
            [
                slot("WWAN", Some("PCIe x1"), Some(false)),
                slot("PCIEX16", Some("PCIe 5.0 x16"), Some(true)),
                slot("?", None, None)
            ]
        );
        assert_eq!(b.tpm.value.as_deref(), Some("TPM 2.0 (STM)"));

        let mut late = BoardInfo::unavailable(Text::raw("sysfs"));
        late.model = Metric::ok("881D".into());
        late.add_smbios(&[]);
        assert!(late.slots.is_empty());
        late.add_smbios(&table);
        assert_eq!(
            (late.ports, late.slots, late.tpm.value),
            (b.ports.clone(), b.slots.clone(), b.tpm.value.clone())
        );
        assert_eq!(late.model.value.as_deref(), Some("881D"));
        assert_eq!(slot_kind(0xB7), None);
        assert_eq!(slot_kind(0xBC).as_deref(), Some("PCIe 4.0 x8"));
    }

    #[test]
    fn device_kinds_and_names() {
        assert_eq!(DeviceKind::from_pci_class(0x02_80_00), Some(DeviceKind::WiFi));
        assert_eq!(DeviceKind::from_pci_class(0x0C_03_30), Some(DeviceKind::Usb));
        assert_eq!(DeviceKind::from_pci_class(0x0C_05_00), None);
        assert_eq!(DeviceKind::from_pci_class(0x01_08_02), Some(DeviceKind::Storage));
        assert_eq!(audio_codec(0x10EC, 0x0236).as_deref(), Some("Realtek ALC236"));
        assert_eq!(audio_codec(0x10EC, 0x1168).as_deref(), Some("Realtek ALC1220"));
        assert_eq!((audio_codec(0x10EC, 0x02AF), audio_codec(0x8086, 0x0236)), (None, None));
        assert_eq!((bluetooth_version(13), bluetooth_version(99)), (Some("5.4"), None));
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
