use std::time::Instant;

use bira_core::{
    Metric,
    gpu::{GpuInfo, GpuLive},
    t,
};
use bira_hardware_hal::GpuProbe;

use super::{GpuPaths, fdinfo::Scanner};
use crate::{
    SysRoot,
    sysfs::{list, read_num},
};

/// Intel com `i915` ou `xe`.
pub struct IntelProbe {
    paths: GpuPaths,
    usage: Scanner,
    integrated: bool,
}

impl IntelProbe {
    pub fn new(root: SysRoot, paths: GpuPaths) -> Self {
        let usage = Scanner::new(root, paths.address.clone());
        Self { paths, usage, integrated: true }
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
        info.max_core_mhz = self.clock("gt_RP0_freq_mhz", "rp0_freq");
    }

    fn sample(&mut self, now: Instant, live: &mut GpuLive) {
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
