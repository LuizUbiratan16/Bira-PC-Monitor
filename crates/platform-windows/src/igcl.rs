//! Intel Graphics Control Library: a `ControlLib.dll` que acompanha o driver de vídeo da Intel.
//!
//! As estruturas seguem o `igcl_api.h` 1.1 de <https://github.com/intel/drivers.gpu.control-library>.

use std::{
    ffi::{CStr, c_void},
    mem::{transmute, zeroed},
    ptr::null_mut,
    sync::Arc,
    time::Instant,
};

use bira_core::{
    CollectError, Metric, Result,
    gpu::{GpuInfo, GpuLive},
    t,
};
use bira_hardware_hal::GpuProbe;
use windows_sys::{
    Win32::{
        Foundation::{HMODULE, LUID},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::w,
};

use crate::{parse::watts, pci, win::last_error};

type Handle = *mut c_void;
type Code = u32;
/// Preenche uma lista de handles; com ponteiro nulo só informa quantos são.
type Enumerate = unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> Code;

#[repr(C)]
struct InitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported_version: u32,
    application: [u32; 4],
}

#[repr(C)]
struct AdapterProperties {
    size: u32,
    version: u8,
    device_id: *mut LUID,
    device_id_size: u32,
    device_type: u32,
    subfunctions: u32,
    driver_version: u64,
    firmware_version: [u64; 3],
    pci_vendor: u32,
    pci_device: u32,
    revision: u32,
    eus_per_subslice: u32,
    subslices_per_slice: u32,
    slices: u32,
    name: [u8; 100],
    flags: u32,
    frequency: u32,
    subsystem: u16,
    subsystem_vendor: u16,
    /// Barramento, dispositivo e função.
    location: [u8; 3],
    xe_cores: u32,
    reserved: [u8; 108],
}

const INTEGRATED: u32 = 1;
/// Sem esta opção as consultas de clock e de limites falham.
const USE_LEVEL_ZERO: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct Item {
    supported: u8,
    units: u32,
    kind: u32,
    value: u64,
}

impl Item {
    fn get(&self) -> Option<f64> {
        let raw = self.value;
        let value = match self.kind {
            4 => f64::from(raw as i32),
            5 => f64::from(raw as u32),
            6 => raw as i64 as f64,
            7 => raw as f64,
            8 => f64::from(f32::from_bits(raw as u32)),
            9 => f64::from_bits(raw),
            _ => return None,
        };
        (self.supported != 0 && value.is_finite()).then_some(value)
    }
}

#[repr(C)]
struct Psu {
    supported: u8,
    kind: u32,
    energy: Item,
    voltage: Item,
}

#[repr(C)]
struct Telemetry {
    size: u32,
    version: u8,
    time: Item,
    gpu_energy: Item,
    gpu_voltage: Item,
    gpu_clock: Item,
    gpu_temperature: Item,
    global_activity: Item,
    render_activity: Item,
    media_activity: Item,
    gpu_limits: [u8; 5],
    vram_energy: Item,
    vram_voltage: Item,
    vram_clock: Item,
    vram_effective_clock: Item,
    vram_read: Item,
    vram_write: Item,
    vram_temperature: Item,
    vram_limits: [u8; 5],
    card_energy: Item,
    psu: [Psu; 5],
    fans: [Item; 5],
    /// Temperaturas dos reguladores e porcentagens, só na versão 1 da estrutura.
    extra: [Item; 9],
}

#[repr(C)]
struct FrequencyProperties {
    size: u32,
    version: u8,
    domain: u32,
    can_control: u8,
    min: f64,
    max: f64,
}

const GPU_DOMAIN: u32 = 0;

#[repr(C)]
struct PowerLimits {
    size: u32,
    version: u8,
    sustained_enabled: u8,
    sustained_mw: i32,
    sustained_ms: i32,
    burst_enabled: u8,
    burst_mw: i32,
    peak_mw: [i32; 2],
}

/// Zera uma estrutura da IGCL e preenche tamanho e versão, os dois primeiros campos.
macro_rules! versioned {
    ($type:ty, $version:expr) => {{
        // SAFETY: são estruturas C de números e ponteiros, em que zero é válido.
        let mut data: $type = unsafe { zeroed() };
        data.size = size_of::<$type>() as u32;
        data.version = $version;
        data
    }};
}

/// A biblioteca aberta. O módulo nunca é descarregado.
struct Library {
    module: HMODULE,
    api: Handle,
}

// SAFETY: a IGCL aceita chamadas de qualquer thread, e a coleta usa uma só.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

fn check(name: &str, code: Code) -> Result<()> {
    if code == 0 {
        return Ok(());
    }
    Err(CollectError::Api { name: name.to_owned(), detail: format!("IGCL 0x{code:08X}") })
}

impl Library {
    fn open() -> Result<Self> {
        // SAFETY: o nome é estático, e a busca fica restrita ao System32.
        let module =
            unsafe { LoadLibraryExW(w!("ControlLib.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(last_error("LoadLibraryExW (ControlLib.dll)"));
        }
        let mut library = Self { module, api: null_mut() };
        let init = library.function(c"ctlInit")?;
        // SAFETY: assinatura de ctlInit no igcl_api.h.
        let init: unsafe extern "C" fn(*mut InitArgs, *mut Handle) -> Code = unsafe { transmute(init) };
        let mut attempt = |flags| {
            let mut args = versioned!(InitArgs, 0);
            (args.app_version, args.flags) = (1 << 16 | 1, flags);
            // SAFETY: as duas referências valem durante a chamada.
            check("ctlInit", unsafe { init(&mut args, &mut library.api) })
        };
        attempt(USE_LEVEL_ZERO).or_else(|_| attempt(0))?;
        Ok(library)
    }

    fn function(&self, name: &CStr) -> Result<unsafe extern "system" fn() -> isize> {
        // SAFETY: o módulo está carregado e o nome termina em NUL.
        unsafe { GetProcAddress(self.module, name.as_ptr().cast()) }
            .ok_or_else(|| last_error(&name.to_string_lossy()))
    }

    /// Chama uma função que recebe um handle e preenche uma estrutura.
    ///
    /// # Safety
    /// `T` precisa ser a estrutura que `name` espera, com o campo de tamanho já preenchido.
    unsafe fn fill<T>(&self, name: &CStr, handle: Handle, data: &mut T) -> Result<()> {
        // SAFETY: todas têm a forma `ctl_result_t f(handle, T*)`; quem chama garante o `T`.
        let code = unsafe {
            let f: unsafe extern "C" fn(Handle, *mut T) -> Code = transmute(self.function(name)?);
            f(handle, data)
        };
        check(&name.to_string_lossy(), code)
    }

    fn list(&self, name: &CStr, handle: Handle) -> Result<Vec<Handle>> {
        // SAFETY: todas as enumerações têm a assinatura de `Enumerate`.
        let enumerate: Enumerate = unsafe { transmute(self.function(name)?) };
        let mut count = 0;
        // SAFETY: com a lista nula a função só escreve a contagem.
        check(&name.to_string_lossy(), unsafe { enumerate(handle, &mut count, null_mut()) })?;
        let mut handles = vec![null_mut(); count as usize];
        if count > 0 {
            // SAFETY: a lista tem `count` posições.
            check(&name.to_string_lossy(), unsafe { enumerate(handle, &mut count, handles.as_mut_ptr()) })?;
            handles.truncate(count as usize);
        }
        Ok(handles)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        if self.api.is_null() {
            return;
        }
        if let Ok(close) = self.function(c"ctlClose") {
            // SAFETY: assinatura de ctlClose; o handle não é usado depois.
            unsafe {
                let close: unsafe extern "C" fn(Handle) -> Code = transmute(close);
                close(self.api);
            }
        }
    }
}

pub struct IntelProbe {
    library: Arc<Library>,
    device: Handle,
    integrated: bool,
    execution_units: u32,
    /// Instante e energia acumulada da última leitura.
    energy: Option<(f64, f64)>,
}

// SAFETY: o handle do dispositivo vale para o processo inteiro enquanto a biblioteca estiver aberta.
unsafe impl Send for IntelProbe {}

/// As GPUs da Intel com o endereço PCI de cada uma.
pub fn probes() -> Result<Vec<(String, IntelProbe)>> {
    let library = Arc::new(Library::open()?);
    let devices = library.list(c"ctlEnumerateDevices", library.api)?;
    Ok(devices
        .into_iter()
        .filter_map(|device| {
            let mut luid = LUID::default();
            let mut p = versioned!(AdapterProperties, 2);
            p.device_id = &mut luid;
            p.device_id_size = size_of::<LUID>() as u32;
            // SAFETY: é a estrutura desta função, e `luid` vive até o fim da chamada.
            unsafe { library.fill(c"ctlGetDeviceProperties", device, &mut p) }.ok()?;
            let [bus, slot, function] = p.location.map(u32::from);
            let integrated = p.flags & INTEGRATED != 0;
            let execution_units = [p.eus_per_subslice, p.subslices_per_slice, p.slices]
                .into_iter()
                .try_fold(1_u32, u32::checked_mul)
                .unwrap_or(0);
            let probe =
                IntelProbe { library: library.clone(), device, integrated, execution_units, energy: None };
            Some((pci::address(bus, slot, function), probe))
        })
        .collect())
}

impl IntelProbe {
    fn max_clock(&self) -> Option<f64> {
        self.library.list(c"ctlEnumFrequencyDomains", self.device).ok()?.into_iter().find_map(|domain| {
            let mut p = versioned!(FrequencyProperties, 0);
            // SAFETY: é a estrutura desta função.
            unsafe { self.library.fill(c"ctlFrequencyGetProperties", domain, &mut p) }.ok()?;
            (p.domain == GPU_DOMAIN && p.max > 0.0).then_some(p.max)
        })
    }

    fn power_limit(&self) -> Option<f64> {
        self.library.list(c"ctlEnumPowerDomains", self.device).ok()?.into_iter().find_map(|domain| {
            let mut p = versioned!(PowerLimits, 0);
            // SAFETY: é a estrutura desta função.
            unsafe { self.library.fill(c"ctlPowerGetLimits", domain, &mut p) }.ok()?;
            (p.sustained_enabled != 0 && p.sustained_mw > 0).then(|| f64::from(p.sustained_mw) / 1000.0)
        })
    }

    fn telemetry(&self) -> Result<Telemetry> {
        let mut data = versioned!(Telemetry, 1);
        // SAFETY: é a estrutura desta função.
        unsafe { self.library.fill(c"ctlPowerTelemetryGet", self.device, &mut data) }?;
        Ok(data)
    }
}

impl GpuProbe for IntelProbe {
    fn name(&self) -> &'static str {
        "IGCL"
    }

    fn describe(&mut self, info: &mut GpuInfo) {
        info.integrated = Metric::ok(self.integrated);
        if self.execution_units > 0 {
            info.cores = Metric::ok(format!("{} EUs", self.execution_units));
        }
        info.max_core_mhz =
            Metric::from_option(self.max_clock(), t!("o driver da GPU não informa este dado"));
        if !self.integrated {
            info.power_limit_w =
                Metric::from_option(self.power_limit(), t!("o driver da GPU não informa este dado"));
        }
    }

    fn sample(&mut self, _now: Instant, live: &mut GpuLive) {
        let t = match self.telemetry() {
            Ok(t) => t,
            Err(e) => {
                self.energy = None;
                live.core_mhz = Metric::na(&e);
                live.power_w = Metric::na(&e);
                return;
            }
        };
        let metric =
            |item: &Item| Metric::from_option(item.get(), t!("o driver da GPU não informa este dado"));
        live.core_mhz = metric(&t.gpu_clock);
        live.temperature_c = metric(&t.gpu_temperature);
        live.hotspot_c = Metric::na(t!("a Intel não expõe hotspot"));
        if !self.integrated {
            live.memory_mhz = metric(&t.vram_clock);
            live.memory_temperature_c = metric(&t.vram_temperature);
            live.fan_rpm = metric(&t.fans[0]);
        }

        // Em placas dedicadas a energia da placa inteira é a que se compara com o limite.
        let (energy, note) = match t.card_energy.get() {
            Some(energy) => (Some(energy), None),
            None => (t.gpu_energy.get(), Some(t!("só o núcleo gráfico, medido pelo driver da Intel"))),
        };
        let current = t.time.get().zip(energy);
        let average = self.energy.zip(current).and_then(|(before, now)| watts(before, now));
        live.power_w = match average {
            Some(watts) => Metric { value: Some(watts), note },
            None if current.is_some() => Metric::na(t!("aguardando a segunda amostra")),
            None => Metric::na(t!("o driver da GPU não informa este dado")),
        };
        self.energy = current;
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::*;

    /// Tamanhos conferidos com um driver real, que recusa os errados.
    #[test]
    fn structures_match_the_c_header() {
        assert_eq!(size_of::<Item>(), 24);
        assert_eq!(size_of::<Psu>(), 56);
        assert_eq!(size_of::<Telemetry>(), 1024);
        assert_eq!(size_of::<InitArgs>(), 36);
    }

    #[test]
    fn items_follow_their_type() {
        let item = |supported, kind, value| Item { supported, units: 0, kind, value };
        assert_eq!(item(1, 9, 2.5_f64.to_bits()).get(), Some(2.5));
        assert_eq!(item(1, 8, u64::from(1.5_f32.to_bits())).get(), Some(1.5));
        assert_eq!(item(1, 4, u64::from(-3_i32 as u32)).get(), Some(-3.0));
        assert_eq!(item(0, 9, 2.5_f64.to_bits()).get(), None);
    }
}
