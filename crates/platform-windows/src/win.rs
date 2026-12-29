//! Invólucros seguros das chamadas usadas em mais de um módulo: textos, erros e registro.

use std::{io, path::Path, ptr::null_mut};

use bira_core::{CollectError, Result};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
        Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
        System::Registry::{
            HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
            RegGetValueW,
        },
    },
    core::w,
};

/// Texto UTF-16 com o NUL final.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Até o primeiro NUL.
pub fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end]).trim().to_owned()
}

/// Lista de textos separados por NUL (`REG_MULTI_SZ`).
pub fn narrow_list(text: &[u16]) -> Vec<String> {
    text.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Erro de uma API que devolve o código Win32.
pub fn error(name: &str, code: u32) -> CollectError {
    let detail = io::Error::from_raw_os_error(code as i32).to_string();
    CollectError::Api { name: name.to_owned(), detail }
}

/// Erro de uma API que usa `GetLastError`.
pub fn last_error(name: &str) -> CollectError {
    CollectError::Api { name: name.to_owned(), detail: io::Error::last_os_error().to_string() }
}

/// Valor de `HKEY_LOCAL_MACHINE`.
fn registry(key: &str, value: &str, flags: REG_ROUTINE_FLAGS) -> Result<Vec<u8>> {
    let (key_w, value_w) = (wide(key), wide(value));
    let mut data = vec![0_u8; 256];
    loop {
        let mut size = data.len() as u32;
        // SAFETY: os textos terminam em NUL e `size` é o tamanho do buffer.
        let code = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key_w.as_ptr(),
                value_w.as_ptr(),
                flags,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match code {
            ERROR_SUCCESS => {
                data.truncate(size as usize);
                return Ok(data);
            }
            ERROR_MORE_DATA => data.resize(data.len().max(size as usize) * 2, 0),
            code => return Err(error(&format!(r"RegGetValueW (HKLM\{key}\{value})"), code)),
        }
    }
}

pub fn registry_text(key: &str, value: &str) -> Result<String> {
    let bytes = registry(key, value, RRF_RT_REG_SZ)?;
    let text: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    Ok(narrow(&text))
}

pub fn registry_dword(key: &str, value: &str) -> Result<u32> {
    let bytes = registry(key, value, RRF_RT_REG_DWORD)?;
    Ok(bytes.first_chunk().map_or(0, |b| u32::from_le_bytes(*b)))
}

pub fn registry_binary(key: &str, value: &str) -> Result<Vec<u8>> {
    registry(key, value, RRF_RT_REG_BINARY)
}

/// Se uma biblioteca do sistema está instalada.
pub fn in_system32(name: &str) -> bool {
    std::env::var_os("SystemRoot").is_some_and(|root| Path::new(&root).join("System32").join(name).exists())
}

/// Versão do kernel, como `10.0.26100.4061`.
///
/// Vem do registro porque `GetVersionEx` responde uma versão antiga a programas sem manifesto.
pub fn version() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let number = |name| registry_dword(KEY, name);
    let read = || -> Result<String> {
        let (major, minor) = (number("CurrentMajorVersionNumber")?, number("CurrentMinorVersionNumber")?);
        let build = registry_text(KEY, "CurrentBuildNumber")?;
        let update = number("UBR").map(|n| format!(".{n}")).unwrap_or_default();
        Ok(format!("Windows NT {major}.{minor}.{build}{update}"))
    };
    read().unwrap_or_else(|_| "N/A".into())
}

/// Idioma de exibição preferido do usuário, como `pt-BR`.
pub fn ui_language() -> Option<String> {
    let mut count = 0;
    let mut buffer = [0_u16; 512];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` é o tamanho do buffer em caracteres.
    let ok = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buffer.as_mut_ptr(), &mut length)
    };
    (ok != 0).then(|| narrow(&buffer)).filter(|name| !name.is_empty())
}

/// Nome do plano de energia ativo.
pub fn power_plan() -> Result<String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        System::Power::{PowerGetActiveScheme, PowerReadFriendlyName},
    };
    let mut scheme = null_mut();
    // SAFETY: em caso de sucesso `scheme` aponta para um GUID que precisa ser liberado com LocalFree.
    let code = unsafe { PowerGetActiveScheme(null_mut(), &mut scheme) };
    if code != ERROR_SUCCESS {
        return Err(error("PowerGetActiveScheme", code));
    }
    let mut name = [0_u16; 256];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: `scheme` é válido até o LocalFree e `size` é o tamanho do buffer em bytes.
    let code = unsafe {
        let null = std::ptr::null();
        let code = PowerReadFriendlyName(null_mut(), scheme, null, null, name.as_mut_ptr().cast(), &mut size);
        LocalFree(scheme.cast());
        code
    };
    if code == ERROR_SUCCESS { Ok(narrow(&name)) } else { Err(error("PowerReadFriendlyName", code)) }
}

/// Filtro do Gerenciador de Dispositivos para o barramento PCI.
pub const PCI_ENUMERATOR: windows_sys::core::PCWSTR = w!("PCI");
