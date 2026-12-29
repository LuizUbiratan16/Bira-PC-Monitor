//! Contadores de desempenho por CPU (PDH).

use std::{mem::size_of, ptr::null_mut};

use bira_core::{CollectError, Result};
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};

use crate::win::wide;

/// Do `pdh.h`; a `windows-sys` não a traz.
const PDH_FMT_NOCAP100: u32 = 0x8000;

pub struct Query(PDH_HQUERY);

#[derive(Clone, Copy)]
pub struct Counter(PDH_HCOUNTER);

// SAFETY: a PDH sincroniza o acesso aos handles, que não pertencem à thread que os criou.
unsafe impl Send for Query {}
// SAFETY: idem.
unsafe impl Send for Counter {}

fn check(name: &str, status: u32) -> Result<()> {
    if status == 0 {
        return Ok(());
    }
    Err(CollectError::Api { name: name.to_owned(), detail: format!("0x{status:08X}") })
}

impl Query {
    pub fn open() -> Result<Self> {
        let mut query = null_mut();
        // SAFETY: fonte nula significa dados em tempo real; o handle é fechado no Drop.
        check("PdhOpenQueryW", unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) })?;
        Ok(Self(query))
    }

    /// `path` em inglês, que vale em qualquer idioma do Windows.
    pub fn add(&self, path: &str) -> Result<Counter> {
        let mut counter = null_mut();
        // SAFETY: a consulta está aberta e o texto termina em NUL.
        let status = unsafe { PdhAddEnglishCounterW(self.0, wide(path).as_ptr(), 0, &mut counter) };
        check(&format!("PdhAddEnglishCounterW ({path})"), status).map(|()| Counter(counter))
    }

    /// Lê todos os contadores. Os de taxa só têm valor a partir da segunda vez.
    pub fn collect(&self) -> Result<()> {
        // SAFETY: a consulta está aberta.
        check("PdhCollectQueryData", unsafe { PdhCollectQueryData(self.0) })
    }

    /// Valor de cada instância. As que não têm dado válido ficam de fora.
    pub fn values(&self, counter: Counter) -> Result<Vec<(String, f64)>> {
        const NAME: &str = "PdhGetFormattedCounterArrayW";
        const ITEM: usize = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // Sem NOCAP100, o turbo apareceria limitado a 100 % do clock nominal.
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        let (mut size, mut count) = (0, 0);
        // SAFETY: com tamanho zero a função só informa quanto precisa.
        let status =
            unsafe { PdhGetFormattedCounterArrayW(counter.0, format, &mut size, &mut count, null_mut()) };
        if status != PDH_MORE_DATA {
            check(NAME, status)?;
            return Ok(Vec::new());
        }
        // Os nomes ficam no mesmo buffer, depois dos itens. Alocar como itens garante o alinhamento.
        let mut items = Vec::<PDH_FMT_COUNTERVALUE_ITEM_W>::with_capacity((size as usize).div_ceil(ITEM));
        size = (items.capacity() * ITEM) as u32;
        // SAFETY: o buffer tem `size` bytes, e a função inicializa os `count` primeiros itens.
        unsafe {
            let status =
                PdhGetFormattedCounterArrayW(counter.0, format, &mut size, &mut count, items.as_mut_ptr());
            check(NAME, status)?;
            items.set_len(count as usize);
        }
        let valid = |status| matches!(status, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA);
        Ok(items
            .iter()
            .filter(|i| valid(i.FmtValue.CStatus))
            // SAFETY: `szName` aponta para um texto com NUL dentro de `items`, e o formato pedido
            // foi double.
            .map(|i| unsafe { (from_pointer(i.szName), i.FmtValue.Anonymous.doubleValue) })
            .collect())
    }
}

/// # Safety
/// `text` precisa apontar para um texto UTF-16 terminado em NUL.
unsafe fn from_pointer(text: *const u16) -> String {
    let mut length = 0;
    // SAFETY: garantido por quem chama; a leitura para no NUL.
    unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: fecha a consulta uma única vez, junto com os contadores dela.
        unsafe { PdhCloseQuery(self.0) };
    }
}
