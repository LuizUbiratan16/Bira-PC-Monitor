//! NVIDIA proprietário: NVML carregada em runtime, com `nvidia-smi` como alternativa.

use std::{path::PathBuf, process::Command, time::Instant};

use bira_core::{
    CollectError, Metric, Result,
    gpu::{GpuInfo, GpuLive},
    t,
};
use bira_hardware_hal::GpuProbe;

/// NVML se a biblioteca carregar; senão, o `nvidia-smi` do `PATH`.
pub fn probe(address: &str) -> Box<dyn GpuProbe> {
    #[cfg(feature = "nvidia")]
    if let Ok(nvml) = nvml_wrapper::Nvml::init() {
        return Box::new(nvml_probe::NvmlProbe::new(nvml, address.to_owned()));
    }
    smi_probe(PathBuf::from("nvidia-smi"), address)
}

/// Só o `nvidia-smi`, no caminho dado.
pub fn smi_probe(program: PathBuf, address: &str) -> Box<dyn GpuProbe> {
    Box::new(SmiProbe { program, address: address.to_owned() })
}

fn no_hotspot() -> Metric<f64> {
    Metric::na(t!("a NVML pública não expõe o hotspot; no Windows o GPU-Z usa a NVAPI"))
}

#[cfg(feature = "nvidia")]
mod nvml_probe {
    use nvml_wrapper::{
        Device, Nvml,
        enum_wrappers::device::{Clock, TemperatureSensor},
        error::NvmlError,
    };

    use super::*;

    pub struct NvmlProbe {
        nvml: Nvml,
        address: String,
    }

    fn metric<T>(result: std::result::Result<T, NvmlError>) -> Metric<T> {
        match result {
            Ok(v) => Metric::ok(v),
            Err(NvmlError::NotSupported) => Metric::na(t!("esta GPU não oferece a métrica pela NVML")),
            Err(e) => Metric::na(format!("NVML: {e}")),
        }
    }

    impl NvmlProbe {
        pub fn new(nvml: Nvml, address: String) -> Self {
            Self { nvml, address }
        }

        fn device(&self) -> std::result::Result<Device<'_>, NvmlError> {
            self.nvml.device_by_pci_bus_id(self.address.as_str())
        }
    }

    impl GpuProbe for NvmlProbe {
        fn name(&self) -> &'static str {
            "NVML"
        }

        fn describe(&mut self, info: &mut GpuInfo) {
            info.driver_version = metric(self.nvml.sys_driver_version());
            if let Ok(v) = self.nvml.sys_cuda_driver_version() {
                info.cuda = Metric::noted(
                    format!("{}.{}", v / 1000, v % 1000 / 10).into(),
                    t!("versão máxima suportada pelo driver"),
                );
            }
            let Ok(d) = self.device() else { return };
            if let Ok(name) = d.name() {
                info.name = name;
            }
            info.vbios = metric(d.vbios_version());
            info.vram_total_mib = metric(d.memory_info()).map(|m| m.total as f64 / 1_048_576.0);
            info.max_core_mhz = metric(d.max_clock_info(Clock::Graphics)).map(f64::from);
            info.power_limit_w = metric(d.enforced_power_limit()).map(|mw| f64::from(mw) / 1000.0);
        }

        fn sample(&mut self, _now: Instant, live: &mut GpuLive) {
            let d = match self.device() {
                Ok(d) => d,
                Err(e) => {
                    let link = live.link_current.clone();
                    *live = GpuLive::unavailable(format!("NVML: {e}"));
                    live.link_current = link;
                    return;
                }
            };
            let load = metric(d.utilization_rates());
            live.load_percent = load.clone().map(|u| f64::from(u.gpu));
            live.memory_load_percent = load.map(|u| f64::from(u.memory));
            live.vram_used_mib = metric(d.memory_info()).map(|m| m.used as f64 / 1_048_576.0);
            live.shared_used_mib = Metric::na(t!("a NVML não informa a memória compartilhada"));
            live.core_mhz = metric(d.clock_info(Clock::Graphics)).map(f64::from);
            live.memory_mhz = metric(d.clock_info(Clock::Memory)).map(f64::from);
            live.temperature_c = metric(d.temperature(TemperatureSensor::Gpu)).map(f64::from);
            live.hotspot_c = no_hotspot();
            live.fan_percent = metric(d.fan_speed(0)).map(f64::from);
            live.fan_rpm = metric(d.fan_speed_rpm(0)).map(f64::from);
            live.power_w = metric(d.power_usage()).map(|mw| f64::from(mw) / 1000.0);
        }
    }
}

/// Usado quando a NVML não carrega ou o Bira PC Monitor foi compilado sem ela.
struct SmiProbe {
    program: PathBuf,
    address: String,
}

const QUERY: &str = "name,vbios_version,driver_version,memory.total,memory.used,utilization.gpu,\
utilization.memory,clocks.gr,clocks.mem,clocks.max.gr,temperature.gpu,fan.speed,power.draw,power.limit";

#[derive(Debug, Clone, PartialEq)]
pub struct SmiRow(Vec<String>);

impl SmiRow {
    fn text(&self, i: usize) -> Metric<String> {
        let v = &self.0[i];
        if v.starts_with('[') || v == "N/A" {
            Metric::na(t!("nvidia-smi respondeu {0} para este campo", v))
        } else {
            Metric::ok(v.clone())
        }
    }

    pub fn number(&self, i: usize) -> Metric<f64> {
        let m = self.text(i);
        match m.value.as_deref().map(str::parse) {
            Some(Ok(n)) => Metric::ok(n),
            Some(Err(_)) => Metric::na(t!("nvidia-smi respondeu um valor não numérico")),
            None => Metric { value: None, note: m.note },
        }
    }
}

/// Interpreta uma linha de `--format=csv,noheader,nounits`.
pub fn parse_smi(line: &str) -> Result<SmiRow> {
    let fields: Vec<String> = line.trim().split(',').map(|f| f.trim().to_owned()).collect();
    let expected = QUERY.split(',').count();
    if fields.len() == expected {
        Ok(SmiRow(fields))
    } else {
        Err(CollectError::parse("nvidia-smi", t!("{0} campos, esperados {1}", fields.len(), expected)))
    }
}

impl SmiProbe {
    fn query(&self) -> Result<SmiRow> {
        let output = Command::new(&self.program)
            .arg(format!("--id={}", self.address))
            .arg(format!("--query-gpu={QUERY}"))
            .arg("--format=csv,noheader,nounits")
            .output()
            .map_err(|e| {
                CollectError::Unsupported(t!(
                    "a NVML não carregou e o nvidia-smi não rodou: {0}",
                    e.to_string()
                ))
            })?;
        let text = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() {
            return Err(CollectError::Unsupported(t!("nvidia-smi falhou: {0}", text.trim().to_owned())));
        }
        parse_smi(&text)
    }
}

impl GpuProbe for SmiProbe {
    fn name(&self) -> &'static str {
        "nvidia-smi"
    }

    fn describe(&mut self, info: &mut GpuInfo) {
        let Ok(row) = self.query() else { return };
        if let Some(name) = row.text(0).value {
            info.name = name;
        }
        info.vbios = row.text(1);
        info.driver_version = row.text(2);
        info.vram_total_mib = row.number(3);
        info.max_core_mhz = row.number(9);
        info.power_limit_w = row.number(13);
    }

    fn sample(&mut self, _now: Instant, live: &mut GpuLive) {
        let row = match self.query() {
            Ok(row) => row,
            Err(e) => {
                let link = live.link_current.clone();
                *live = GpuLive::unavailable(e);
                live.link_current = link;
                return;
            }
        };
        live.vram_used_mib = row.number(4);
        live.load_percent = row.number(5);
        live.memory_load_percent = row.number(6);
        live.core_mhz = row.number(7);
        live.memory_mhz = row.number(8);
        live.temperature_c = row.number(10);
        live.hotspot_c = no_hotspot();
        live.fan_percent = row.number(11);
        live.fan_rpm = Metric::na(t!("o nvidia-smi só informa a ventoinha em %"));
        live.power_w = row.number(12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smi_csv() {
        let row = parse_smi(
            "NVIDIA GeForce RTX 3060, 94.06.25.00.5C, 550.54.14, 12288, 1024, 7, 2, 1320, 7300, 2100, 45, [N/A], 38.51, 170.00\n",
        )
        .unwrap();
        assert_eq!(row.text(0).value.as_deref(), Some("NVIDIA GeForce RTX 3060"));
        assert_eq!(row.number(12).value, Some(38.51));
        // Notebooks respondem [N/A] para a ventoinha.
        assert!(row.number(11).note.unwrap().to_string().contains("[N/A]"));
        assert!(parse_smi("No devices were found").is_err());
    }
}
