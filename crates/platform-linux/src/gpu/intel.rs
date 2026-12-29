use std::time::Instant;

use bira_core::{
    Metric,
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    t,
};
use bira_hardware_hal::GpuProbe;

use super::{GpuPaths, fdinfo::Scanner};
use crate::{
    SysRoot,
    sysfs::{file_name, list, read_num},
};

/// Intel com `i915` ou `xe`.
pub struct IntelProbe {
    paths: GpuPaths,
    usage: Scanner,
    integrated: bool,
    /// Fora dos testes com fixtures.
    host: bool,
}

impl IntelProbe {
    pub fn new(root: SysRoot, paths: GpuPaths) -> Self {
        let host = root.is_host();
        let usage = Scanner::new(root, paths.address.clone());
        Self { paths, usage, integrated: true, host }
    }

    /// Clock em MHz: arquivos `gt_*` do i915 ou `tile*/gt*/freq0` do xe.
    fn clock(&self, i915: &str, xe: &str) -> Metric<f64> {
        if let Some(card) = &self.paths.card
            && let Ok(mhz) = read_num(&card.join(i915))
        {
            return Metric::ok(mhz);
        }
        let mhz = list(&self.paths.device)
            .iter()
            .filter(|p| crate::sysfs::file_name(p).starts_with("tile"))
            .flat_map(|t| list(t))
            .filter_map(|gt| read_num::<f64>(&gt.join("freq0").join(xe)).ok())
            .reduce(f64::max);
        Metric::from_option(
            mhz,
            t!("nem {0} (i915) nem freq0/{1} (xe) existem no sysfs", i915.to_owned(), xe.to_owned()),
        )
    }
}

/// Motivos que o i915 publica em `gt/gt0/throttle_reason_*`.
const THROTTLE: [(&str, &str); 8] = [
    ("pl1", "PL1"),
    ("pl2", "PL2"),
    ("pl4", "PL4"),
    ("thermal", "Thermal"),
    ("prochot", "PROCHOT"),
    ("ratl", "RATL"),
    ("vr_thermalert", "VR Thermal"),
    ("vr_tdc", "VR TDC"),
];

impl IntelProbe {
    fn throttle(&self) -> Metric<Text> {
        let missing = || Metric::na(t!("o driver da GPU não informa este dado"));
        let Some(dir) = self.paths.card.as_ref().map(|c| c.join("gt/gt0")) else { return missing() };
        let active =
            |name: &str| read_num::<u32>(&dir.join(format!("throttle_reason_{name}"))).map(|v| v != 0);
        match active("status") {
            Ok(false) => Metric::ok(t!("Nenhum")),
            Ok(true) => {
                let names: Vec<_> =
                    THROTTLE.iter().filter(|(f, _)| active(f).unwrap_or(false)).map(|r| r.1).collect();
                Metric::ok(Text::raw(if names.is_empty() { "?".to_owned() } else { names.join(", ") }))
            }
            Err(_) => missing(),
        }
    }

    /// EUs ativas, perguntadas ao i915 pelo nó de renderização, que não exige root.
    fn execution_units(&self) -> Option<u32> {
        let node =
            list(&self.paths.device.join("drm")).into_iter().find(|p| file_name(p).starts_with("render"))?;
        let file = std::fs::File::open(format!("/dev/dri/{}", file_name(&node))).ok()?;
        eu_count(&query_topology(&file)?)
    }
}

/// `drm_i915_query_item` do kernel (`include/uapi/drm/i915_drm.h`).
#[cfg(target_os = "linux")]
#[repr(C)]
struct QueryItem {
    id: u64,
    length: i32,
    flags: u32,
    data: u64,
}

/// `drm_i915_query`.
#[cfg(target_os = "linux")]
#[repr(C)]
struct Query {
    count: u32,
    flags: u32,
    items: u64,
}

/// Fora do Linux o crate só é compilado pelo `cargo` no workspace, e não há i915 a consultar.
#[cfg(not(target_os = "linux"))]
fn query_topology(_: &std::fs::File) -> Option<Vec<u8>> {
    None
}

/// Resposta de `DRM_I915_QUERY_TOPOLOGY_INFO`.
#[cfg(target_os = "linux")]
fn query_topology(file: &std::fs::File) -> Option<Vec<u8>> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    const TOPOLOGY: u64 = 1;
    /// `DRM_IOWR(DRM_COMMAND_BASE + DRM_I915_QUERY, struct drm_i915_query)`.
    const REQUEST: std::ffi::c_ulong = 0xC010_6479;

    let ask = |data: &mut [u8]| {
        let mut item = QueryItem {
            id: TOPOLOGY,
            length: data.len() as i32,
            flags: 0,
            data: if data.is_empty() { 0 } else { data.as_mut_ptr() as u64 },
        };
        let mut query = Query { count: 1, flags: 0, items: &raw mut item as u64 };
        // SAFETY: as estruturas seguem o cabeçalho do kernel e vivem durante a chamada; ele só
        // escreve em `data` até o tamanho informado, e outros drivers recusam o pedido.
        let status = unsafe { ioctl(file.as_raw_fd(), REQUEST, &raw mut query) };
        (status == 0 && item.length > 0).then_some(item.length as usize)
    };
    // Com tamanho zero o kernel só responde de quanto precisa.
    let mut data = vec![0; ask(&mut [])?];
    ask(&mut data)?;
    Some(data)
}

/// Conta os bits das máscaras de EU de `drm_i915_query_topology_info`.
fn eu_count(info: &[u8]) -> Option<u32> {
    let field =
        |n: usize| Some(usize::from(u16::from_ne_bytes(info.get(n * 2..n * 2 + 2)?.try_into().ok()?)));
    let (slices, subslices) = (field(1)?, field(2)?);
    let (offset, stride) = (field(6)?, field(7)?);
    let start = 16 + offset;
    let masks = info.get(start..start + slices * subslices * stride)?;
    Some(masks.iter().map(|b| b.count_ones()).sum()).filter(|n| *n > 0)
}

impl GpuProbe for IntelProbe {
    fn name(&self) -> &'static str {
        "sysfs + DRM fdinfo"
    }

    fn describe(&mut self, info: &mut GpuInfo) {
        // Sem Vulkan para confirmar, o endereço 00:02.0 é o da iGPU em toda a linha Intel.
        let integrated = info.integrated.value.unwrap_or_else(|| self.paths.address.ends_with(":00:02.0"));
        self.integrated = integrated;
        info.integrated = Metric::ok(integrated);
        if integrated {
            info.vram_total_mib = Metric::na(t!("GPU integrada: não tem VRAM própria, usa a RAM do sistema"));
            info.vbios = Metric::na(t!("a iGPU usa o VBT embutido na UEFI; o driver não publica a versão"));
            info.power_limit_w =
                Metric::na(t!("a iGPU divide o limite de potência do processador (aba CPU)"));
        }
        if self.host
            && let Some(count) = self.execution_units()
        {
            info.cores = Metric::ok(format!("{count} EUs"));
        }
        info.max_core_mhz = self.clock("gt_RP0_freq_mhz", "rp0_freq");
    }

    fn sample(&mut self, now: Instant, live: &mut GpuLive) {
        live.throttle = self.throttle();
        let usage = self.usage.sample(now);
        live.load_percent = match usage.load {
            Some(load) => Metric::noted(
                load,
                t!("engine mais ocupada, somando os processos do seu usuário (fdinfo do DRM)"),
            ),
            None if usage.clients.is_empty() => Metric::na(t!(
                "nenhum processo seu está usando esta GPU, e os de outros usuários exigem root"
            )),
            None => Metric::na(t!("aguardando a segunda amostra")),
        };
        let resident = |local: bool| {
            let kib: u64 = usage
                .clients
                .iter()
                .flat_map(|c| &c.resident_kib)
                .filter(|(region, _)| (region.starts_with("local") || region.starts_with("vram")) == local)
                .map(|(_, kib)| kib)
                .sum();
            Metric::noted(
                kib as f64 / 1024.0,
                t!("soma dos seus processos; buffers compartilhados entre eles contam mais de uma vez"),
            )
        };
        live.shared_used_mib = resident(false);
        // 0 quando o GT está em RC6, isto é, desligado por ociosidade.
        live.core_mhz = self.clock("gt_act_freq_mhz", "act_freq");
        if live.core_mhz.value == Some(0.0) {
            live.core_mhz.note =
                Some(t!("no instante da leitura o núcleo estava desligado por ociosidade (RC6)"));
        }
        live.memory_load_percent =
            Metric::na(t!("o driver da Intel não publica o uso do controlador de memória"));
        if self.integrated {
            live.vram_used_mib = Metric::na(t!("GPU integrada: não tem VRAM própria"));
            live.memory_mhz = Metric::na(t!("a iGPU usa a RAM do sistema; veja a aba Memória"));
            live.temperature_c =
                Metric::na(t!("a iGPU não tem sensor próprio; veja a temperatura do pacote na aba Sensores"));
            live.hotspot_c = Metric::na(t!("a Intel não expõe hotspot"));
            live.fan_rpm = Metric::na(t!("a iGPU não tem ventoinha própria"));
            live.fan_percent = Metric::na(t!("a iGPU não tem ventoinha própria"));
            live.power_w =
                Metric::na(t!("medida pelo domínio Uncore do RAPL na aba Sensores, restrito ao root"));
        } else {
            live.vram_used_mib = resident(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eus_are_counted_from_the_masks() {
        // 1 slice de 2 subslices com 8 EUs cada, uma delas desativada.
        let mut info = Vec::new();
        for field in [0_u16, 1, 2, 8, 1, 1, 2, 1] {
            info.extend(field.to_ne_bytes());
        }
        info.extend([0b1, 0b11, 0xFF, 0x7F]);
        assert_eq!(eu_count(&info), Some(15));
        assert_eq!(eu_count(&info[..19]), None);
        assert_eq!(eu_count(&[]), None);
    }
}
