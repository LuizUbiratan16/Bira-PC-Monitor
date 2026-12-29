//! Padrões que o adaptador Wi-Fi aceita, pela `wlanapi.dll`.
//!
//! A biblioteca é aberta em runtime porque o Windows Server sem o recurso de rede sem fio não a tem.

use std::{
    ffi::{CStr, c_void},
    mem::transmute,
    ptr::{null, null_mut},
};

use windows_sys::{
    Win32::{
        Foundation::{FARPROC, HANDLE},
        NetworkManagement::WiFi::{WLAN_INTERFACE_CAPABILITY, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{GUID, w},
};

use crate::parse::wifi_standard;

type Open = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
type Close = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type Free = unsafe extern "system" fn(*const c_void);
type Interfaces = unsafe extern "system" fn(HANDLE, *const c_void, *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32;
type Capability =
    unsafe extern "system" fn(HANDLE, *const GUID, *const c_void, *mut *mut WLAN_INTERFACE_CAPABILITY) -> u32;

/// O padrão mais novo da interface com o GUID dado, no formato do registro (`{…}`).
pub fn standard(guid: &str) -> Option<&'static str> {
    // SAFETY: o nome é estático, e a busca fica restrita ao System32.
    let module = unsafe { LoadLibraryExW(w!("wlanapi.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return None;
    }
    // SAFETY: o módulo está carregado e o nome termina em NUL.
    let function = |name: &CStr| -> FARPROC { unsafe { GetProcAddress(module, name.as_ptr().cast()) } };
    // SAFETY: assinaturas da documentação da Native Wifi API.
    let open: Open = unsafe { transmute(function(c"WlanOpenHandle")?) };
    // SAFETY: idem.
    let close: Close = unsafe { transmute(function(c"WlanCloseHandle")?) };
    // SAFETY: idem.
    let free: Free = unsafe { transmute(function(c"WlanFreeMemory")?) };
    // SAFETY: idem.
    let interfaces: Interfaces = unsafe { transmute(function(c"WlanEnumInterfaces")?) };
    // SAFETY: idem.
    let capability: Capability = unsafe { transmute(function(c"WlanGetInterfaceCapability")?) };
    let (mut version, mut client) = (0, null_mut());
    // SAFETY: a versão 2 é a do Windows Vista em diante; os ponteiros são de variáveis locais.
    if unsafe { open(2, null(), &mut version, &mut client) } != 0 {
        return None;
    }
    let mut phys = Vec::new();
    // SAFETY: as listas só são lidas se a chamada deu certo, dentro da contagem que trazem, e são
    // liberadas uma vez.
    unsafe {
        let mut list = null_mut();
        if interfaces(client, null(), &mut list) == 0 {
            let first = (&raw const (*list).InterfaceInfo).cast();
            let all =
                std::slice::from_raw_parts::<WLAN_INTERFACE_INFO>(first, (*list).dwNumberOfItems as usize);
            if let Some(interface) =
                all.iter().find(|i| guid_text(&i.InterfaceGuid).eq_ignore_ascii_case(guid))
            {
                let mut data = null_mut();
                if capability(client, &interface.InterfaceGuid, null(), &mut data) == 0 {
                    let count = ((*data).dwNumberOfSupportedPhys as usize).min(64);
                    phys.extend_from_slice(&(&(*data).dot11PhyTypes)[..count]);
                    free(data.cast());
                }
            }
            free(list.cast());
        }
        close(client, null());
    }
    wifi_standard(&phys)
}

/// Formato do registro: `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
fn guid_text(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}
