//! Dispositivos PCI presentes, pelo gerenciador de configuração (o do Gerenciador de Dispositivos).

use std::ptr::null_mut;

use bira_core::{CollectError, Result, pci::PciDevice};
use bira_hardware_hal::PciProvider;
use windows_sys::Win32::{
    Devices::{
        DeviceAndDriverInstallation::{
            CM_DRP_ADDRESS, CM_DRP_BUSNUMBER, CM_DRP_DEVICE_POWER_DATA, CM_DRP_DEVICEDESC, CM_DRP_DRIVER,
            CM_DRP_HARDWAREID, CM_DRP_SERVICE, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
            CM_Get_DevNode_PropertyW, CM_Get_DevNode_Registry_PropertyW, CM_Get_Device_ID_List_SizeW,
            CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CONFIGRET, CR_SUCCESS,
        },
        Properties::DEVPROP_TYPE_UINT32,
    },
    NetworkManagement::WiFi::{
        DEVPKEY_PciDevice_CurrentLinkSpeed, DEVPKEY_PciDevice_CurrentLinkWidth,
        DEVPKEY_PciDevice_MaxLinkSpeed, DEVPKEY_PciDevice_MaxLinkWidth,
    },
    System::Power::PowerDeviceD3,
};

use crate::{
    parse::parse_hardware_ids,
    win::{PCI_ENUMERATOR, narrow, narrow_list, wide},
};

pub struct WindowsPci;

impl PciProvider for WindowsPci {
    fn devices(&mut self) -> Result<Vec<PciDevice>> {
        Ok(enumerate()?.into_iter().map(|e| e.device).collect())
    }
}

fn check(name: &str, code: CONFIGRET) -> Result<()> {
    if code == CR_SUCCESS {
        return Ok(());
    }
    Err(CollectError::Api { name: name.to_owned(), detail: format!("CONFIGRET 0x{code:X}") })
}

/// Um dispositivo com o que o Windows sabe além do espaço de configuração.
pub struct Entry {
    pub device: PciDevice,
    /// Nome que o driver lhe deu.
    pub name: Option<String>,
    node: u32,
}

/// Velocidade e largura do link PCIe: a que está em uso ou a maior possível.
#[derive(Clone, Copy)]
pub enum Link {
    Current,
    Max,
}

impl Entry {
    /// Geração e largura do link PCIe.
    pub fn link(&self, which: Link) -> Option<(u32, u32)> {
        let (speed, width) = match which {
            Link::Current => (&DEVPKEY_PciDevice_CurrentLinkSpeed, &DEVPKEY_PciDevice_CurrentLinkWidth),
            Link::Max => (&DEVPKEY_PciDevice_MaxLinkSpeed, &DEVPKEY_PciDevice_MaxLinkWidth),
        };
        let read = |key| {
            let (mut kind, mut value, mut size) = (0, 0_u32, 4);
            // SAFETY: o buffer é um `u32`, com o tamanho em `size`.
            let code = unsafe {
                CM_Get_DevNode_PropertyW(self.node, key, &mut kind, (&raw mut value).cast(), &mut size, 0)
            };
            (code == CR_SUCCESS && kind == DEVPROP_TYPE_UINT32).then_some(value)
        };
        read(speed).zip(read(width))
    }

    /// Chave do driver abaixo de `Control\\Class`, como `{4d36e968-…}\\0000`.
    pub fn driver_key(&self) -> Option<String> {
        property(self.node, CM_DRP_DRIVER).map(|s| narrow(&s))
    }

    /// Se o dispositivo está em D3, desligado para economizar energia.
    pub fn is_suspended(&self) -> bool {
        // `CM_POWER_DATA`: o tamanho e depois o estado atual, ambos de 32 bits.
        property(self.node, CM_DRP_DEVICE_POWER_DATA).and_then(|data| data.get(2).copied())
            == Some(PowerDeviceD3 as u16)
    }
}

/// Endereço no formato do Linux. Os 8 bits baixos de `bus` são o barramento e os demais o segmento.
pub fn address(bus: u32, device: u32, function: u32) -> String {
    format!("{:04x}:{:02x}:{device:02x}.{function}", bus >> 8, bus & 0xFF)
}

pub fn enumerate() -> Result<Vec<Entry>> {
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

fn read(id: &str) -> Option<Entry> {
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
    let bus = number(CM_DRP_BUSNUMBER)?;
    // Dispositivo na metade alta, função na baixa.
    let location = number(CM_DRP_ADDRESS)?;
    let device = PciDevice {
        address: address(bus, location >> 16, location & 0xFFFF),
        class: ids.class,
        vendor: ids.vendor,
        device: ids.device,
        subsystem_vendor: ids.subsystem.map(|s| s.0),
        subsystem_device: ids.subsystem.map(|s| s.1),
        revision: ids.revision,
        driver: property(node, CM_DRP_SERVICE).map(|s| narrow(&s)),
    };
    Some(Entry { device, name: property(node, CM_DRP_DEVICEDESC).map(|s| narrow(&s)), node })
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
