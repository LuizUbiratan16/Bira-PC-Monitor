use std::{collections::HashMap, time::Instant};

use serde::Serialize;

use crate::{
    CollectError, Collector, Live, Metric, Result, SysRoot,
    sensors::{Kind, Reading},
    smbios::SmbiosMemory,
    spd::SpdReport,
    sysfs::read,
};

#[derive(Debug, Clone, Serialize)]
pub struct MemoryInfo {
    pub kind: Metric<String>,
    pub installed_mib: Metric<u64>,
    pub usable_mib: Metric<u64>,
    pub channels: Metric<usize>,
    pub slots: Metric<String>,
    pub max_capacity_mib: Metric<u64>,
    pub ecc: Metric<String>,
    pub configured_mts: Metric<u32>,
    pub rated_mts: Metric<u32>,
    pub voltage: Metric<f64>,
    /// Timings JEDEC do módulo, não os que o controlador usa agora.
    pub spd_timings: Metric<String>,
    pub smbios: Metric<SmbiosMemory>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MemoryLive {
    pub total_mib: Metric<f64>,
    pub used_mib: Metric<f64>,
    pub available_mib: Metric<f64>,
    pub cached_mib: Metric<f64>,
    pub used_percent: Metric<f64>,
    pub swap_total_mib: Metric<f64>,
    pub swap_used_mib: Metric<f64>,
}

/// Campos de `/proc/meminfo` em KiB.
pub fn parse_meminfo(text: &str) -> Result<HashMap<&str, u64>> {
    let map: HashMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (key, rest) = l.split_once(':')?;
            Some((key, rest.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    if map.contains_key("MemTotal") {
        Ok(map)
    } else {
        Err(CollectError::parse("/proc/meminfo", "sem MemTotal"))
    }
}

pub fn read_info(root: &SysRoot, spd: &SpdReport, smbios: Result<SmbiosMemory>) -> MemoryInfo {
    let usable_mib =
        read(&root.path("/proc/meminfo")).and_then(|t| parse_meminfo(&t).map(|m| m["MemTotal"] / 1024));
    build_info(usable_mib.into(), spd, smbios)
}

fn build_info(usable_mib: Metric<u64>, spd: &SpdReport, smbios: Result<SmbiosMemory>) -> MemoryInfo {
    let why = match &smbios {
        Ok(_) => "o firmware não preencheu este campo no SMBIOS".to_owned(),
        Err(e) => format!("vem da tabela SMBIOS: {e}"),
    };
    let from_spd = "lido do SPD";
    let table = smbios.as_ref().ok();
    let first = table.and_then(|t| t.populated().next());
    let dimm = spd.modules.first();

    // Só o SMBIOS cobre módulos que o SPD não alcança, então ele tem prioridade.
    let kind = first.map(|m| m.kind.clone()).filter(|k| k != "Desconhecido");
    let kind = match (kind, dimm) {
        (Some(k), _) => Metric::ok(k),
        (None, Some(d)) => Metric::noted(d.kind.clone(), from_spd),
        (None, None) => Metric::na(&*why),
    };
    let lowest = |f: fn(&crate::smbios::MemoryDevice) -> Option<u32>| {
        table.and_then(|t| t.populated().filter_map(f).min())
    };
    let rated_mts = match (lowest(|m| m.rated_mts), spd.modules.iter().map(|m| m.max_mts).min()) {
        (Some(v), _) => Metric::ok(v),
        (None, Some(v)) => Metric::noted(v, from_spd),
        _ => Metric::na(&*why),
    };

    MemoryInfo {
        kind,
        installed_mib: Metric::from_option(
            table.map(|t| t.populated().filter_map(|m| m.size_mib).sum()).filter(|v| *v > 0),
            &*why,
        ),
        usable_mib,
        channels: Metric::from_option(table.and_then(SmbiosMemory::channels), &*why),
        slots: Metric::from_option(
            table.map(|t| {
                format!("{} de {} ocupados", t.populated().count(), t.slots.max(t.modules.len() as u32))
            }),
            &*why,
        ),
        max_capacity_mib: Metric::from_option(table.and_then(|t| t.max_capacity_mib), &*why),
        ecc: Metric::from_option(table.and_then(|t| t.ecc.clone()), &*why),
        configured_mts: Metric::from_option(lowest(|m| m.configured_mts), &*why),
        rated_mts,
        voltage: Metric::from_option(first.and_then(|m| m.configured_volts), &*why),
        spd_timings: match dimm.and_then(|d| d.jedec.first().map(|j| (d, j))) {
            Some((d, j)) => Metric::noted(
                format!("{}-{}-{}-{} @ {} MT/s", j.cl, j.trcd, j.trp, j.tras, j.mts),
                format!(
                    "perfil JEDEC do módulo {} no SPD; os timings ativos ficam no controlador de memória e o Linux não os expõe",
                    d.bus_address
                ),
            ),
            None => Metric::na(
                "sem SPD legível; os timings ativos ficam no controlador de memória e o Linux não os expõe",
            ),
        },
        smbios: smbios.into(),
    }
}

pub struct MemoryCollector {
    root: SysRoot,
}

impl MemoryCollector {
    pub fn new(root: SysRoot) -> Self {
        Self { root }
    }
}

impl Collector for MemoryCollector {
    fn name(&self) -> &'static str {
        "Memória"
    }

    fn collect(&mut self, _now: Instant, out: &mut Live) -> Result<()> {
        let text = read(&self.root.path("/proc/meminfo"))?;
        out.memory = live_from(&parse_meminfo(&text)?);
        out.readings.push(Reading::new(
            "mem.used",
            "Memória",
            "Uso da RAM",
            Kind::Load,
            out.memory.used_percent.clone(),
        ));
        Ok(())
    }
}

fn live_from(m: &HashMap<&str, u64>) -> MemoryLive {
    let mib = |key: &str| {
        Metric::from_option(m.get(key).map(|k| *k as f64 / 1024.0), format!("{key} ausente em /proc/meminfo"))
    };
    let diff = |a: &str, b: &str| match (m.get(a), m.get(b)) {
        (Some(x), Some(y)) => Metric::ok(x.saturating_sub(*y) as f64 / 1024.0),
        _ => Metric::na(format!("{a} ou {b} ausente em /proc/meminfo")),
    };
    let total = mib("MemTotal");
    let used = diff("MemTotal", "MemAvailable");
    MemoryLive {
        used_percent: match (used.value, total.value) {
            (Some(u), Some(t)) if t > 0.0 => Metric::ok(100.0 * u / t),
            _ => Metric::na("MemAvailable ausente em /proc/meminfo"),
        },
        total_mib: total,
        used_mib: used,
        available_mib: mib("MemAvailable"),
        cached_mib: mib("Cached"),
        swap_total_mib: mib("SwapTotal"),
        swap_used_mib: diff("SwapTotal", "SwapFree"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo() {
        let text = include_str!("../tests/fixtures/meminfo.txt");
        let live = live_from(&parse_meminfo(text).unwrap());
        assert_eq!(live.total_mib.value.unwrap().round(), 23761.0);
        assert!((live.used_percent.value.unwrap() - 26.14).abs() < 0.01);
        assert_eq!(live.swap_used_mib.value, Some(0.0));
        assert!(parse_meminfo("nada").is_err());
    }

    #[test]
    fn without_smbios_spd_fills_in_and_the_rest_explains_itself() {
        let spd = SpdReport {
            modules: vec![
                crate::spd::decode("0-0050", include_bytes!("../tests/fixtures/spd-ddr4-sodimm.bin"))
                    .unwrap(),
            ],
            notes: vec![],
        };
        let denied = CollectError::Permission { path: crate::smbios::TABLE_PATH.into() };
        let info = build_info(Metric::ok(1), &spd, Err(denied));
        assert_eq!(info.kind.value.as_deref(), Some("DDR4"));
        assert_eq!(info.rated_mts.value, Some(3200));
        assert_eq!(info.configured_mts.value, None);
        assert!(info.configured_mts.note.unwrap().contains("sem permissão"));
    }
}
