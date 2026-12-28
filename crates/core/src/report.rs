//! Relatório do sistema: um modelo único, exibido pela UI e exportado em PDF, além do JSON.
//!
//! Números de série e UUIDs nunca são coletados, então não têm como aparecer aqui.

mod pdf;

use std::fmt::Display;

use serde::Serialize;

use crate::{
    CollectError, Metric, Result, Snapshot, bench::BenchResult, cpu::cache_summary, gpu::GpuInfo,
    gpu::GpuLive,
};

pub use pdf::to_pdf;

pub const GENERATOR: &str = concat!("CoreZ ", env!("CARGO_PKG_VERSION"));

#[derive(Serialize)]
struct Json<'a> {
    generator: &'static str,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    bench: Option<&'a BenchResult>,
}

pub fn to_json(snapshot: &Snapshot, bench: Option<&BenchResult>) -> Result<String> {
    serde_json::to_string_pretty(&Json { generator: GENERATOR, snapshot, bench })
        .map_err(|e| CollectError::parse("relatório JSON", e.to_string()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: String,
    pub fields: Vec<Field>,
    pub tables: Vec<Table>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub label: String,
    /// `Err` traz o motivo de o valor não estar disponível.
    pub value: Result<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub headers: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
    /// Quantas colunas, a partir da esquerda, são texto. As demais são números.
    pub text_columns: usize,
}

impl Section {
    fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), fields: Vec::new(), tables: Vec::new(), notes: Vec::new() }
    }

    fn text(&mut self, label: &str, value: impl Display) {
        self.fields.push(Field { label: label.into(), value: Ok(value.to_string()) });
    }

    fn metric<T>(&mut self, label: &str, m: &Metric<T>, format: impl FnOnce(&T) -> String) {
        let value = match &m.value {
            Some(v) => Ok(format(v)),
            None => Err(m.note.clone().unwrap_or_else(|| "sem motivo informado".into())),
        };
        self.fields.push(Field { label: label.into(), value });
    }

    fn metric_text(&mut self, label: &str, m: &Metric<String>) {
        self.metric(label, m, String::clone);
    }

    /// Motivos dos campos ausentes, juntando os que têm a mesma causa.
    pub fn missing(&self) -> Vec<(String, &str)> {
        let mut groups: Vec<(String, &str)> = Vec::new();
        for f in &self.fields {
            let Err(reason) = &f.value else { continue };
            match groups.iter_mut().find(|(_, r)| r == reason) {
                Some((labels, _)) => {
                    labels.push_str(", ");
                    labels.push_str(&f.label);
                }
                None => groups.push((f.label.clone(), reason)),
            }
        }
        groups
    }
}

fn mhz(v: &f64) -> String {
    format!("{v:.0} MHz")
}

fn watts(v: &f64) -> String {
    format!("{v:.1} W")
}

fn percent(v: &f64) -> String {
    format!("{v:.1} %")
}

fn celsius(v: &f64) -> String {
    format!("{v:.1} °C")
}

fn mib(v: &f64) -> String {
    if *v >= 1024.0 { format!("{:.2} GiB", v / 1024.0) } else { format!("{v:.0} MiB") }
}

fn mts(v: &u32) -> String {
    format!("{v} MT/s")
}

impl Document {
    pub fn new(s: &Snapshot, bench: Option<&BenchResult>) -> Self {
        let i = &s.info;
        let date = chrono::DateTime::parse_from_rfc3339(&s.taken_at)
            .map_or_else(|_| s.taken_at.clone(), |d| d.format("%d/%m/%Y às %H:%M:%S").to_string());
        let mut sections = vec![cpu(s), caches(s), board(s), memory(s), spd(s)];
        sections.extend(i.gpus.iter().zip(&s.gpus).enumerate().map(|(n, (g, live))| gpu(n, g, live)));
        sections.push(sensors(s));
        sections.extend(bench.map(benchmark));
        if !s.errors.is_empty() {
            let mut section = Section::new("Falhas de coleta");
            section.notes.clone_from(&s.errors);
            sections.push(section);
        }
        Self {
            title: "Relatório do sistema".into(),
            subtitle: format!("{GENERATOR} | {date} | kernel {}", i.kernel),
            sections,
        }
    }
}

fn cpu(s: &Snapshot) -> Section {
    let c = &s.info.cpu;
    let mut d = Section::new("CPU");
    d.text("Nome", &c.name);
    d.metric_text("Codinome", &c.codename);
    d.metric_text("Litografia", &c.lithography);
    d.text("Cores / Threads", format!("{} / {}", c.cores, c.threads));
    d.metric("Family", &c.family, u32::to_string);
    d.metric("Model", &c.model, u32::to_string);
    d.metric("Stepping", &c.stepping, u32::to_string);
    d.metric_text("Microcode", &c.microcode);
    d.metric("TDP", &c.tdp_w, watts);
    d.metric("Limite PL1", &c.power_limit_long_w, watts);
    d.metric("Limite PL2", &c.power_limit_short_w, watts);
    d.metric("Uso", &s.cpu.load_percent, percent);
    d.metric("Core mais rápido", &s.cpu.fastest_mhz, mhz);
    d.metric("Multiplicador", &s.cpu.multiplier, |v| format!("x{v:.1}"));
    d.metric("Bus", &c.bus_mhz, mhz);
    d.metric("Clock base", &c.base_mhz, mhz);
    d.metric("Clock máximo", &c.max_mhz, mhz);
    d.metric_text("Governor", &s.cpu.governor);
    d.metric_text("Nível x86-64", &c.x86_level);
    d.text("Instruções", c.instructions.join(", "));
    d
}

fn caches(s: &Snapshot) -> Section {
    let mut d = Section::new("Caches");
    let show = |m: &Metric<u32>| m.value.map_or_else(|| "N/A".into(), |v| v.to_string());
    d.tables.push(Table {
        headers: vec!["Cache", "Tamanho", "Conjuntos", "Linha (bytes)", "Threads por instância"],
        rows: s
            .info
            .cpu
            .caches
            .iter()
            .map(|c| {
                vec![c.label(), cache_summary(c), show(&c.sets), show(&c.line_bytes), c.shared_by.to_string()]
            })
            .collect(),
        text_columns: 2,
    });
    d
}

fn board(s: &Snapshot) -> Section {
    let b = &s.info.board;
    let mut d = Section::new("Placa-mãe e BIOS");
    for (label, value) in [
        ("Sistema", &b.system_name),
        ("Gabinete", &b.chassis),
        ("Fabricante", &b.vendor),
        ("Modelo", &b.model),
        ("Revisão", &b.revision),
        ("BIOS/UEFI", &b.bios_vendor),
        ("Versão do BIOS", &b.bios_version),
        ("Data do BIOS", &b.bios_date),
        ("Modo de boot", &b.boot_mode),
        ("Secure Boot", &b.secure_boot),
        ("Chipset", &b.chipset),
        ("Host bridge", &b.host_bridge),
    ] {
        d.metric_text(label, value);
    }
    d
}

fn memory(s: &Snapshot) -> Section {
    let (m, live) = (&s.info.memory, &s.memory);
    let mut d = Section::new("Memória");
    d.metric_text("Tipo", &m.kind);
    d.metric("Instalada", &m.installed_mib, |v| mib(&(*v as f64)));
    d.metric("Utilizável", &live.total_mib, mib);
    d.metric("Em uso", &live.used_mib, mib);
    d.metric("Canais", &m.channels, usize::to_string);
    d.metric_text("Slots", &m.slots);
    d.metric("Configurada", &m.configured_mts, mts);
    d.metric("Nominal", &m.rated_mts, mts);
    d.metric("Tensão", &m.voltage, |v| format!("{v:.2} V"));
    d.metric_text("ECC", &m.ecc);
    d.metric_text("Timings JEDEC", &m.spd_timings);
    if let Some(table) = &m.smbios.value {
        d.tables.push(Table {
            headers: vec!["Slot", "Módulo", "Fabricante", "Part number", "Velocidade"],
            rows: table
                .modules
                .iter()
                .map(|x| match x.size_mib {
                    Some(size) => vec![
                        x.locator.clone(),
                        format!("{} {} {}", mib(&(size as f64)), x.kind, x.form_factor),
                        x.manufacturer.clone(),
                        x.part_number.clone(),
                        x.configured_mts.as_ref().map_or_else(|| "N/A".into(), mts),
                    ],
                    None => vec![x.locator.clone(), "Vazio".into(), "".into(), "".into(), "".into()],
                })
                .collect(),
            text_columns: 4,
        });
    }
    d
}

fn spd(s: &Snapshot) -> Section {
    let mut d = Section::new("SPD");
    for m in &s.info.spd.modules {
        let size = m.size_mib.map_or_else(|| "tamanho desconhecido".into(), |v| mib(&(v as f64)));
        d.text(
            &format!("Módulo {}", m.bus_address),
            format!(
                "{} {}, {size} {} {}, DRAM {}, CRC {}",
                m.manufacturer,
                m.part_number,
                m.kind,
                m.module_type,
                m.dram_manufacturer,
                if m.crc_ok { "válido" } else { "inválido" }
            ),
        );
        d.tables.push(Table {
            headers: vec!["Perfil JEDEC", "CL", "tRCD", "tRP", "tRAS", "tRC"],
            rows: m
                .jedec
                .iter()
                .map(|p| {
                    let mut row = vec![mts(&p.mts)];
                    row.extend([p.cl, p.trcd, p.trp, p.tras, p.trc].map(|v| v.to_string()));
                    row
                })
                .collect(),
            text_columns: 1,
        });
    }
    d.notes.clone_from(&s.info.spd.notes);
    d
}

fn gpu(n: usize, g: &GpuInfo, live: &GpuLive) -> Section {
    let mut d = Section::new(format!("GPU {n}"));
    d.text("Nome", &g.name);
    d.text("Fabricante", &g.vendor);
    d.metric("Tipo", &g.integrated, |v| if *v { "Integrada" } else { "Dedicada" }.into());
    d.text("PCI Bus ID", &g.pci_address);
    d.text("Device ID", &g.pci_id);
    d.metric_text("Driver", &g.driver);
    d.metric_text("VBIOS", &g.vbios);
    d.metric_text("Vulkan", &g.vulkan);
    d.metric_text("CUDA", &g.cuda);
    d.metric_text("ROCm", &g.rocm);
    d.metric_text("OpenCL", &g.opencl);
    d.metric_text("Link PCIe", &live.link_current);
    d.metric("Uso", &live.load_percent, percent);
    d.metric("VRAM total", &g.vram_total_mib, mib);
    d.metric("VRAM em uso", &live.vram_used_mib, mib);
    d.metric("RAM usada", &live.shared_used_mib, mib);
    d.metric("Clock do núcleo", &live.core_mhz, mhz);
    d.metric("Clock máximo", &g.max_core_mhz, mhz);
    d.metric("Clock da memória", &live.memory_mhz, mhz);
    d.metric("Temperatura", &live.temperature_c, celsius);
    d.metric("Hotspot", &live.hotspot_c, celsius);
    d.metric("Ventoinha", &live.fan_rpm, |v| format!("{v:.0} RPM"));
    d.metric("Potência", &live.power_w, watts);
    d
}

fn sensors(s: &Snapshot) -> Section {
    let mut d = Section::new("Sensores");
    d.tables.push(Table {
        headers: vec!["Grupo", "Sensor", "Mínimo", "Atual", "Máximo", "Média"],
        rows: s
            .sensors
            .iter()
            .map(|r| {
                let cell = |v: Option<f64>| v.map_or_else(|| "N/A".into(), |v| r.kind.format(v));
                vec![
                    r.group.clone(),
                    r.label.clone(),
                    cell(r.min),
                    cell(r.current.value),
                    cell(r.max),
                    cell(r.average),
                ]
            })
            .collect(),
        text_columns: 2,
    });
    // As ausências de GPU já estão explicadas na seção dela.
    let mut absent = Section::new("");
    for r in s.sensors.iter().filter(|r| !r.current.is_available() && !r.id.starts_with("gpu.")) {
        absent.metric(&format!("{} ({})", r.label, r.group), &r.current, f64::to_string);
    }
    d.notes = absent.missing().into_iter().map(|(l, why)| format!("N/A em {l}: {why}.")).collect();
    d
}

fn benchmark(r: &BenchResult) -> Section {
    let mut d = Section::new("Benchmark");
    d.text("Versão", r.version);
    d.text("Threads", r.threads);
    d.text("Single-thread", format!("{:.0}", r.single_score));
    d.text("Multi-thread", format!("{:.0}", r.multi_score));
    d.text("Ganho", format!("{:.2}×", r.scaling));
    if !r.optimized {
        d.notes.push("Binário sem otimizações: o score não é comparável.".into());
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_reason_is_listed_once() {
        let mut s = Section::new("x");
        s.metric_text("A", &Metric::na("root"));
        s.text("B", 1);
        s.metric_text("C", &Metric::na("root"));
        s.metric_text("D", &Metric::na("outro"));
        assert_eq!(s.missing(), [("A, C".to_owned(), "root"), ("D".to_owned(), "outro")]);
    }
}
