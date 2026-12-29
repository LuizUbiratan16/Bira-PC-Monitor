use serde::Serialize;

use crate::{Metric, Result, i18n::Text, smbios::SmbiosMemory, spd::SpdReport};

#[derive(Debug, Clone, Serialize)]
pub struct MemoryInfo {
    pub kind: Metric<String>,
    pub installed_mib: Metric<u64>,
    pub usable_mib: Metric<u64>,
    pub channels: Metric<usize>,
    pub slots: Metric<Text>,
    pub max_capacity_mib: Metric<u64>,
    pub ecc: Metric<Text>,
    pub configured_mts: Metric<u32>,
    pub rated_mts: Metric<u32>,
    /// Soma dos canais em uso.
    pub bus_width_bits: Metric<u32>,
    /// Máxima teórica, na velocidade configurada.
    pub bandwidth_gbs: Metric<f64>,
    pub voltage: Metric<f64>,
    /// Timings JEDEC do módulo, não os que o controlador usa agora.
    pub spd_timings: Metric<String>,
    pub smbios: Metric<SmbiosMemory>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MemoryLive {
    pub total_mib: Metric<f64>,
    pub used_mib: Metric<f64>,
    pub available_mib: Metric<f64>,
    pub cached_mib: Metric<f64>,
    pub used_percent: Metric<f64>,
    pub swap_total_mib: Metric<f64>,
    pub swap_used_mib: Metric<f64>,
}

impl MemoryLive {
    /// Todas as métricas indisponíveis pelo mesmo motivo.
    pub fn unavailable(reason: &Text) -> Self {
        Self {
            total_mib: Metric::na(reason),
            used_mib: Metric::na(reason),
            available_mib: Metric::na(reason),
            cached_mib: Metric::na(reason),
            used_percent: Metric::na(reason),
            swap_total_mib: Metric::na(reason),
            swap_used_mib: Metric::na(reason),
        }
    }
}

/// Junta o que o sistema, o SPD e o SMBIOS sabem sobre a memória.
pub fn build_info(usable_mib: Metric<u64>, spd: &SpdReport, smbios: Result<SmbiosMemory>) -> MemoryInfo {
    let why = match &smbios {
        Ok(_) => t!("o firmware não preencheu este campo no SMBIOS"),
        Err(e) => t!("vem da tabela SMBIOS: {0}", e),
    };
    let from_spd = t!("lido do SPD");
    let table = smbios.as_ref().ok();
    let first = table.and_then(|t| t.populated().next());
    let dimm = spd.modules.first();

    // Só o SMBIOS cobre módulos que o SPD não alcança, então ele tem prioridade.
    let kind = first.and_then(|m| m.kind);
    let kind = match (kind, dimm) {
        (Some(k), _) => Metric::ok(k.to_owned()),
        (None, Some(d)) => Metric::noted(d.kind.clone(), from_spd.clone()),
        (None, None) => Metric::na(&why),
    };
    let lowest = |f: fn(&crate::smbios::MemoryDevice) -> Option<u32>| {
        table.and_then(|t| t.populated().filter_map(f).min())
    };
    let rated_mts = match (lowest(|m| m.rated_mts), spd.modules.iter().map(|m| m.max_mts).min()) {
        (Some(v), _) => Metric::ok(v),
        (None, Some(v)) => Metric::noted(v, from_spd.clone()),
        _ => Metric::na(&why),
    };

    let configured = lowest(|m| m.configured_mts);
    let width = table.and_then(SmbiosMemory::bus_width_bits);
    let bandwidth = configured.zip(width).map(|(mts, bits)| f64::from(mts) * f64::from(bits) / 8000.0);

    MemoryInfo {
        kind,
        installed_mib: Metric::from_option(
            table.map(|t| t.populated().filter_map(|m| m.size_mib).sum()).filter(|v| *v > 0),
            &why,
        ),
        usable_mib,
        channels: Metric::from_option(table.and_then(SmbiosMemory::channels), &why),
        slots: Metric::from_option(
            table.map(|t| {
                t!("{0} de {1} ocupados", t.populated().count(), t.slots.max(t.modules.len() as u32))
            }),
            &why,
        ),
        max_capacity_mib: Metric::from_option(table.and_then(|t| t.max_capacity_mib), &why),
        ecc: Metric::from_option(table.and_then(|t| t.ecc.clone()), &why),
        configured_mts: Metric::from_option(configured, &why),
        bus_width_bits: Metric::from_option(width, &why),
        bandwidth_gbs: match bandwidth {
            Some(v) => Metric::noted(v, t!("máxima teórica: velocidade configurada × largura do barramento")),
            None => Metric::na(&why),
        },
        rated_mts,
        voltage: Metric::from_option(first.and_then(|m| m.configured_volts), &why),
        spd_timings: match dimm.and_then(|d| d.jedec.first().map(|j| (d, j))) {
            Some((d, j)) => Metric::noted(
                format!("{}-{}-{}-{} @ {} MT/s", j.cl, j.trcd, j.trp, j.tras, j.mts),
                t!(
                    "perfil JEDEC do módulo {0} no SPD; os timings ativos ficam no controlador de memória e o Linux não os expõe",
                    &d.bus_address
                ),
            ),
            None => Metric::na(spd.unsupported.clone().unwrap_or_else(|| {
                t!(
                    "sem SPD legível; os timings ativos ficam no controlador de memória e o Linux não os expõe"
                )
            })),
        },
        smbios: smbios.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CollectError;

    #[test]
    fn without_smbios_spd_fills_in_and_the_rest_explains_itself() {
        let spd = SpdReport {
            modules: vec![
                crate::spd::decode("0-0050", include_bytes!("../tests/fixtures/spd-ddr4-sodimm.bin"))
                    .unwrap(),
            ],
            ..SpdReport::default()
        };
        let denied = CollectError::Permission { path: crate::smbios::TABLE_PATH.into() };
        let info = build_info(Metric::ok(1), &spd, Err(denied));
        assert_eq!(info.kind.value.as_deref(), Some("DDR4"));
        assert_eq!(info.rated_mts.value, Some(3200));
        assert_eq!(info.configured_mts.value, None);
        assert!(info.configured_mts.note.unwrap().to_string().contains("sem permissão"));
    }
}
