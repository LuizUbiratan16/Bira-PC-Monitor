//! Dispositivos PCI presentes, pelo gerenciador de configuração (o do Gerenciador de Dispositivos).

use std::ptr::null_mut;

use bira_core::{CollectError, Result, pci::PciDevice};
use bira_hardware_hal::PciProvider;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_ADDRESS, CM_DRP_BUSNUMBER, CM_DRP_DEVICEDESC, CM_DRP_HARDWAREID, CM_DRP_SERVICE,
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
    CONFIGRET, CR_SUCCESS,
};

use crate::{
    parse::parse_hardware_ids,
    win::{PCI_ENUMERATOR, narrow, narrow_list, wide},
};

pub struct WindowsPci;

impl PciProvider for WindowsPci {
    fn devices(&mut self) -> Result<Vec<PciDevice>> {
        Ok(enumerate()?.into_iter().map(|(device, _)| device).collect())
    }
}

fn check(name: &str, code: CONFIGRET) -> Result<()> {
    if code == CR_SUCCESS {
        return Ok(());
    }
    Err(CollectError::Api { name: name.to_owned(), detail: format!("CONFIGRET 0x{code:X}") })
}

/// Cada dispositivo com o nome que o driver lhe deu.
pub fn enumerate() -> Result<Vec<(PciDevice, Option<String>)>> {
    const FLAGS: u32 = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut length = 0;
    // SAFETY: o filtro é um texto estático com NUL.
    let code = unsafe { CM_Get_Device_ID_List_SizeW(&mut length, PCI_ENUMERATOR, FLAGS) };
    check("CM_Get_Device_ID_List_SizeW", code)?;
    let mut ids = vec![0_u16; length as usize];
    // SAFETY: o buffer tem `length` caracteres.
    let code = unsafe { CM_Get_Device_ID_ListW(PCI_ENUMERATOR, ids.as_mut_ptr(), length, FLAGS) };
    check("CM_Get_Device_ID_ListW", code)?;
    Ok(narrow_list(&ids).iter().filter_map(|id| read(id)).collect())
}

fn read(id: &str) -> Option<(PciDevice, Option<String>)> {
    let mut node = 0;
    // SAFETY: o id termina em NUL.
    let code = unsafe { CM_Locate_DevNodeW(&mut node, wide(id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    if code != CR_SUCCESS {
        return None;
    }
    let ids = parse_hardware_ids(&narrow_list(&property(node, CM_DRP_HARDWAREID)?))?;
    let number = |which| {
        let words = property(node, which)?;
        Some(u32::from(*words.first()?) | u32::from(*words.get(1)?) << 16)
    };
    // Os 8 bits baixos são o barramento e os demais o segmento.
    let bus = number(CM_DRP_BUSNUMBER)?;
    // Dispositivo na metade alta, função na baixa.
    let address = number(CM_DRP_ADDRESS)?;
    let device = PciDevice {
        address: format!("{:04x}:{:02x}:{:02x}.{}", bus >> 8, bus & 0xFF, address >> 16, address & 0xFFFF),
        class: ids.class,
        vendor: ids.vendor,
        device: ids.device,
        subsystem_vendor: ids.subsystem.map(|s| s.0),
        subsystem_device: ids.subsystem.map(|s| s.1),
        revision: ids.revision,
        driver: property(node, CM_DRP_SERVICE).map(|s| narrow(&s)),
    };
    Some((device, property(node, CM_DRP_DEVICEDESC).map(|s| narrow(&s))))
}

fn property(node: u32, which: u32) -> Option<Vec<u16>> {
    let mut size = 0;
    // SAFETY: com buffer nulo a função só informa o tamanho em bytes.
    unsafe {
        CM_Get_DevNode_Registry_PropertyW(node, which, null_mut(), null_mut(), &mut size, 0);
    }
    if size == 0 {
        return None;
    }
    let mut data = vec![0_u16; (size as usize).div_ceil(2)];
    // SAFETY: o buffer tem pelo menos `size` bytes.
    let code = unsafe {
        CM_Get_DevNode_Registry_PropertyW(node, which, null_mut(), data.as_mut_ptr().cast(), &mut size, 0)
    };
    (code == CR_SUCCESS).then_some(data)
}
