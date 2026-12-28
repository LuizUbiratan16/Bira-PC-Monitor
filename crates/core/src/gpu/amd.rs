use std::time::Instant;

use super::{GpuInfo, GpuLive, GpuPaths, GpuProbe};
use crate::{
    CollectError, Metric, Result,
    sysfs::{list, read, read_num},
};

/// Métricas que o `amdgpu` publica no sysfs. Temperatura, fan e potência vêm do hwmon.
pub struct AmdProbe {
    paths: GpuPaths,
}

impl AmdProbe {
    pub fn new(paths: GpuPaths) -> Self {
        Self { paths }
    }

    fn mib(&self, file: &str) -> Metric<f64> {
        Metric::from(read_num::<f64>(&self.paths.device.join(file))).map(|b| b / 1_048_576.0)
    }

    fn dpm(&self, file: &str) -> Result<Dpm> {
        let path = self.paths.device.join(file);
        parse_dpm(&read(&path)?)
            .ok_or_else(|| CollectError::parse(path.display().to_string(), t!("nenhum estado de clock")))
    }
}

/// Estados de clock em MHz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dpm {
    /// Estado marcado com `*`. A GPU pode não marcar nenhum quando está ociosa.
    pub current: Option<f64>,
    pub max: f64,
}

/// Interpreta `pp_dpm_sclk` e `pp_dpm_mclk`, como `1: 2400Mhz *`.
pub fn parse_dpm(text: &str) -> Option<Dpm> {
    let mut dpm: Option<Dpm> = None;
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(':') else { continue };
        let rest = rest.trim();
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let Ok(mhz) = rest[..digits].parse::<f64>() else { continue };
        let d = dpm.get_or_insert(Dpm { current: None, max: mhz });
        d.max = d.max.max(mhz);
        if rest.ends_with('*') {
            d.current = Some(mhz);
        }
    }
    dpm
}

impl GpuProbe for AmdProbe {
    fn name(&self) -> &'static str {
        "amdgpu (sysfs)"
    }

    fn describe(&mut self, info: &mut GpuInfo) {
        let d = &self.paths.device;
        info.vbios = read(&d.join("vbios_version")).into();
        info.vram_total_mib = self.mib("mem_info_vram_total");
        if info.integrated.value == Some(true) {
            info.vram_total_mib.note = Some(t!("RAM reservada para a GPU pelo firmware"));
        }
        info.max_core_mhz = self.dpm("pp_dpm_sclk").map(|d| d.max).into();
        let cap = list(&d.join("hwmon")).into_iter().map(|h| h.join("power1_cap")).next();
        info.power_limit_w = match cap {
            Some(path) => Metric::from(read_num::<f64>(&path)).map(|uw| uw / 1e6),
            None => Metric::na(t!("a GPU não tem hwmon")),
        };
    }

    fn sample(&mut self, _now: Instant, live: &mut GpuLive) {
        let d = &self.paths.device;
        live.load_percent = read_num(&d.join("gpu_busy_percent")).into();
        live.memory_load_percent = read_num(&d.join("mem_busy_percent")).into();
        live.vram_used_mib = self.mib("mem_info_vram_used");
        live.shared_used_mib = self.mib("mem_info_gtt_used");
        // O hwmon mede o clock real; o estado DPM só entra se ele faltar.
        let state = |file: &str| match self.dpm(file) {
            Ok(Dpm { current: Some(mhz), .. }) => Metric::ok(mhz),
            Ok(_) => Metric::na(t!("{0} não marca nenhum estado ativo", file.to_owned())),
            Err(e) => Metric::na(e),
        };
        live.memory_mhz = state("pp_dpm_mclk");
        if list(&d.join("hwmon")).iter().all(|h| !h.join("freq1_input").exists()) {
            live.core_mhz = state("pp_dpm_sclk");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpm_states() {
        let d = parse_dpm("0: 500Mhz \n1: 1200Mhz *\n2: 2400Mhz \n").unwrap();
        assert_eq!(d, Dpm { current: Some(1200.0), max: 2400.0 });
        assert_eq!(parse_dpm("0: 500Mhz\n").unwrap().current, None);
        assert_eq!(parse_dpm("S: 19Mhz *\n").unwrap().current, Some(19.0));
        assert_eq!(parse_dpm(""), None);
    }

    #[test]
    fn samples_a_fixture_tree() {
        let tmp = tempfile::tempdir().unwrap();
        for (file, content) in [
            ("gpu_busy_percent", "37\n"),
            ("mem_info_vram_total", "17163091968\n"),
            ("mem_info_vram_used", "1073741824\n"),
            ("pp_dpm_sclk", "0: 500Mhz *\n1: 2575Mhz\n"),
            ("pp_dpm_mclk", "0: 96Mhz *\n1: 1000Mhz\n"),
        ] {
            std::fs::write(tmp.path().join(file), content).unwrap();
        }
        let mut probe =
            AmdProbe::new(GpuPaths { device: tmp.path().into(), card: None, address: "0000:03:00.0".into() });
        let mut live = GpuLive::default();
        probe.sample(Instant::now(), &mut live);
        assert_eq!(live.load_percent.value, Some(37.0));
        assert_eq!(live.vram_used_mib.value, Some(1024.0));
        assert_eq!((live.core_mhz.value, live.memory_mhz.value), (Some(500.0), Some(96.0)));
        assert!(live.memory_load_percent.note.unwrap().to_string().contains("mem_busy_percent"));
    }
}
