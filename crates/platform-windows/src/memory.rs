//! Memória física e arquivo de paginação.

use std::{ffi::c_void, time::Instant};

use bira_core::{Metric, Result, memory::MemoryLive, spd::SpdReport, t};
use bira_hardware_hal::MemoryProvider;
use windows_sys::{
    Win32::System::{
        ProcessStatus::{
            ENUM_PAGE_FILE_INFORMATION, K32EnumPageFilesW, K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
        },
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    },
    core::{BOOL, PCWSTR},
};

use crate::win::last_error;

const MIB: f64 = 1_048_576.0;

pub struct WindowsMemory;

fn status() -> Result<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `dwLength` foi preenchido, como a função exige.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(last_error("GlobalMemoryStatusEx"));
    }
    Ok(status)
}

fn performance() -> Result<PERFORMANCE_INFORMATION> {
    let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut info = PERFORMANCE_INFORMATION { cb: size, ..Default::default() };
    // SAFETY: a estrutura tem o tamanho informado.
    if unsafe { K32GetPerformanceInfo(&mut info, size) } == 0 {
        return Err(last_error("GetPerformanceInfo"));
    }
    Ok(info)
}

/// Páginas totais e em uso, somando todos os arquivos de paginação.
fn page_files() -> Result<(usize, usize)> {
    unsafe extern "system" fn add(
        total: *mut c_void,
        file: *mut ENUM_PAGE_FILE_INFORMATION,
        _name: PCWSTR,
    ) -> BOOL {
        // SAFETY: `total` é o contexto passado abaixo, e o Windows entrega uma estrutura válida.
        let (total, file) = unsafe { (&mut *total.cast::<(usize, usize)>(), &*file) };
        total.0 += file.TotalSize;
        total.1 += file.TotalInUse;
        1
    }
    let mut total = (0_usize, 0_usize);
    // SAFETY: a chamada é síncrona, então `total` vive mais que o uso dele pela função.
    if unsafe { K32EnumPageFilesW(Some(add), (&raw mut total).cast()) } == 0 {
        return Err(last_error("EnumPageFilesW"));
    }
    Ok(total)
}

impl MemoryProvider for WindowsMemory {
    fn usable_mib(&mut self) -> Metric<u64> {
        status().map(|s| s.ullTotalPhys / 1024 / 1024).into()
    }

    fn sample(&mut self, _now: Instant) -> Result<MemoryLive> {
        let status = status()?;
        let (total, available) = (status.ullTotalPhys as f64 / MIB, status.ullAvailPhys as f64 / MIB);
        let used = total - available;

        let info = performance();
        let page = info.as_ref().map(|i| i.PageSize as f64 / MIB).map_err(Clone::clone);
        let files = page.and_then(|page| {
            let (total, used) = page_files()?;
            Ok((total as f64 * page, used as f64 * page))
        });
        let swap = |pick: fn((f64, f64)) -> f64| match &files {
            Ok(files) => Metric::noted(pick(*files), t!("arquivo de paginação do Windows")),
            Err(e) => Metric::na(e),
        };
        Ok(MemoryLive {
            total_mib: Metric::ok(total),
            used_mib: Metric::ok(used),
            available_mib: Metric::ok(available),
            cached_mib: match &info {
                Ok(i) => Metric::noted(
                    i.SystemCache as f64 * i.PageSize as f64 / MIB,
                    t!("lista de espera mais o cache do sistema"),
                ),
                Err(e) => Metric::na(e),
            },
            used_percent: Metric::ok(100.0 * used / total),
            swap_total_mib: swap(|f| f.0),
            swap_used_mib: swap(|f| f.1),
        })
    }

    fn spd(&mut self) -> SpdReport {
        SpdReport {
            notes: vec![t!(
                "O Windows não dá acesso ao SPD dos módulos sem um driver de kernel, que o Bira PC Monitor não instala. O que o firmware informa sobre os módulos está na aba Memória."
            )],
            unsupported: Some(t!(
                "os timings ficam no SPD e no controlador de memória, que no Windows só um driver de kernel pode ler"
            )),
            ..SpdReport::default()
        }
    }
}
