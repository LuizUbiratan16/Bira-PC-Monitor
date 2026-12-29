//! Placa-mãe e firmware: tabela SMBIOS, modo de boot e pontes PCI.

use bira_core::{CollectError, Metric, Result, board::BoardInfo, i18n::Text, pci::PciDevice, t};
use bira_hardware_hal::FirmwareProvider;
use windows_sys::Win32::System::SystemInformation::{
    FirmwareTypeUefi, GetFirmwareType, GetSystemFirmwareTable, RSMB,
};

use crate::{
    devices,
    parse::smbios_table,
    pci,
    win::{last_error, registry_dword},
};

pub struct WindowsFirmware;

/// A tabela inteira, sem precisar de administrador.
pub fn raw_table() -> Result<Vec<u8>> {
    const NAME: &str = "GetSystemFirmwareTable";
    // SAFETY: com buffer nulo a função só informa o tamanho.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if size == 0 {
        return Err(last_error(NAME));
    }
    let mut raw = vec![0; size as usize];
    // SAFETY: o buffer tem `size` bytes.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, raw.as_mut_ptr(), size) };
    if written == 0 || written > size {
        return Err(last_error(NAME));
    }
    smbios_table(&raw).map(<[u8]>::to_vec).ok_or_else(|| CollectError::parse(NAME, t!("tabela vazia")))
}

/// `true` para UEFI.
fn is_uefi() -> Result<bool> {
    let mut kind = 0;
    // SAFETY: o ponteiro é de uma variável local.
    if unsafe { GetFirmwareType(&mut kind) } == 0 {
        return Err(last_error("GetFirmwareType"));
    }
    Ok(kind == FirmwareTypeUefi)
}

fn secure_boot() -> Metric<Text> {
    registry_dword(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled")
        .map(|on| if on == 1 { t!("Ativado") } else { t!("Desativado") })
        .into()
}

impl FirmwareProvider for WindowsFirmware {
    fn smbios_table(&mut self) -> Result<Vec<u8>> {
        raw_table()
    }

    fn board(&mut self, _: &[PciDevice]) -> BoardInfo {
        let mut board =
            raw_table().and_then(|t| BoardInfo::from_smbios(&t)).unwrap_or_else(BoardInfo::unavailable);
        match is_uefi() {
            Ok(uefi) => {
                board.boot_mode = Metric::ok(if uefi { Text::raw("UEFI") } else { t!("BIOS legado") });
                board.secure_boot =
                    if uefi { secure_boot() } else { Metric::na(t!("só existe em boot UEFI")) };
            }
            Err(e) => (board.boot_mode, board.secure_boot) = (Metric::na(&e), Metric::na(&e)),
        }
        // O Windows não traz o pci.ids; o nome é o que o driver do dispositivo registrou.
        let entries = pci::enumerate();
        let bridge = |class: u32, reason: Text| match &entries {
            Ok(list) => Metric::from_option(
                list.iter().find(|e| e.device.class >> 8 == class).map(|e| {
                    let (d, name) = (&e.device, e.name.as_deref().unwrap_or_default());
                    format!("{name} [{:04x}:{:04x}]", d.vendor, d.device).trim().to_owned()
                }),
                reason,
            ),
            Err(e) => Metric::na(e),
        };
        board.host_bridge = bridge(0x0600, t!("nenhuma host bridge no barramento PCI"));
        board.chipset = bridge(0x0601, t!("nenhuma ponte ISA/LPC/eSPI no barramento PCI"));
        board.devices = devices::onboard(entries.as_deref().unwrap_or_default());
        if !board.tpm.is_available() {
            board.tpm = Metric::from_option(devices::tpm(), t!("nenhum TPM encontrado"));
        }
        board
    }
}
