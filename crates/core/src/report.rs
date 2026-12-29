//! Relatório do sistema: um modelo único, exibido pela UI e exportado em PDF, além do JSON.
//!
//! Números de série e UUIDs nunca são coletados, então não têm como aparecer aqui.

mod pdf;

use std::fmt::Display;

use serde::Serialize;

use crate::{
    CollectError, Metric, Result, Snapshot,
    bench::{BenchResult, PENTIUM4_SCORE},
    cpu::cache_summary,
    format::{celsius, dram_mhz, gbs, mhz, mib, mts, multiplier, percent, rpm, volts, watts, whole_mib},
    gpu::{GpuInfo, GpuLive},
    gpu_bench::GpuBenchResult,
    i18n::{Language, language, number, tr},
};

#[cfg(test)]
pub(crate) use pdf::supports as pdf_supports;
pub use pdf::to_pdf;

pub const GENERATOR: &str = concat!("Bira PC Monitor ", env!("CARGO_PKG_VERSION"));

#[derive(Serialize)]
struct Json<'a> {
    generator: &'static str,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
    #[serde(flatten)]
    benches: &'a Benches,
}

/// Os benchmarks que já rodaram.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Benches {
    #[serde(rename = "bench", skip_serializing_if = "Option::is_none")]
    pub cpu: Option<BenchResult>,
    #[serde(rename = "gpu_bench", skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuBenchResult>,
}

pub fn to_json(snapshot: &Snapshot, benches: &Benches) -> Result<String> {
    serde_json::to_string_pretty(&Json { generator: GENERATOR, snapshot, benches })
        .map_err(|e| CollectError::parse("JSON", e.to_string()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub language: Language,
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
            None => Err(m.note.as_ref().map(ToString::to_string).unwrap_or_default()),
        };
        self.fields.push(Field { label: label.into(), value });
    }

    fn metric_text<T: Display>(&mut self, label: &str, m: &Metric<T>) {
        self.metric(label, m, T::to_string);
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

impl Document {
    pub fn new(s: &Snapshot, benches: &Benches) -> Self {
        let i = &s.info;
        let date_format = match language() {
            Language::Portuguese => "%d/%m/%Y às %H:%M:%S",
            Language::English => "%Y-%m-%d %H:%M:%S",
            Language::French => "%d/%m/%Y à %H:%M:%S",
            Language::German => "%d.%m.%Y, %H:%M:%S",
        };
        let date = chrono::DateTime::parse_from_rfc3339(&s.taken_at)
            .map_or_else(|_| s.taken_at.clone(), |d| d.format(date_format).to_string());
        let mut sections = vec![cpu(s), caches(s), board(s), memory(s), spd(s)];
        sections.extend(i.gpus.iter().zip(&s.gpus).enumerate().map(|(n, (g, live))| gpu(n, g, live)));
        sections.push(sensors(s));
        sections.extend(benches.cpu.as_ref().map(benchmark));
        sections.extend(benches.gpu.as_ref().map(gpu_benchmark));
        if !s.errors.is_empty() {
            let mut section = Section::new(tr("Falhas de coleta"));
            section.notes = s.errors.iter().map(ToString::to_string).collect();
            sections.push(section);
        }
        Self {
            language: language(),
            title: tr("Relatório do sistema").into(),
            subtitle: format!("{GENERATOR} | {date} | kernel {}", i.kernel),
            sections,
        }
    }
}

fn cpu(s: &Snapshot) -> Section {
    let c = &s.info.cpu;
    let mut d = Section::new("CPU");
    d.text(tr("Nome"), &c.name);
    d.metric_text(tr("Codinome"), &c.codename);
    d.metric_text(tr("Litografia"), &c.lithography);
    d.text(tr("Cores / Threads"), format!("{} / {}", c.cores, c.threads));
    d.metric(tr("Family"), &c.family, u32::to_string);
    d.metric(tr("Model"), &c.model, u32::to_string);
    d.metric("Stepping", &c.stepping, u32::to_string);
    d.metric_text("Microcode", &c.microcode);
    d.metric_text(tr("Encaixe"), &c.package);
    d.metric("TDP", &c.tdp_w, watts);
    d.metric(tr("Limite PL1"), &c.power_limit_long_w, watts);
    d.metric(tr("Limite PL2"), &c.power_limit_short_w, watts);
    d.metric(tr("Uso"), &s.cpu.load_percent, percent);
    d.metric(tr("Core mais rápido"), &s.cpu.fastest_mhz, mhz);
    d.metric(tr("Multiplicador"), &s.cpu.multiplier, multiplier);
    d.metric(tr("Faixa de multiplicador"), &c.multiplier_range(), multiplier_range);
    d.metric("Bus", &c.bus_mhz, mhz);
    d.metric(tr("Clock base"), &c.base_mhz, mhz);
    d.metric(tr("Clock máximo"), &c.max_mhz, mhz);
    d.metric(tr("Uncore máximo"), &c.uncore_max_mhz, mhz);
    d.metric(tr("Tensão (firmware)"), &c.firmware_volts, volts);
    d.metric_text(tr("Governor"), &s.cpu.governor);
    d.metric_text(tr("Nível x86-64"), &c.x86_level);
    d.text(tr("Instruções"), c.instructions.join(", "));
    d
}

fn caches(s: &Snapshot) -> Section {
    let mut d = Section::new("Caches");
    let show = |m: &Metric<u32>| m.value.map_or_else(|| "N/A".into(), |v| v.to_string());
    d.tables.push(Table {
        headers: vec![
            "Cache",
            tr("Tamanho"),
            tr("Conjuntos"),
            tr("Linha (bytes)"),
            tr("Threads por instância"),
        ],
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
    let mut d = Section::new(tr("Placa-mãe e BIOS"));
    for (label, value) in [
        (tr("Sistema"), &b.system_name),
        (tr("Fabricante"), &b.vendor),
        (tr("Modelo"), &b.model),
        (tr("Revisão"), &b.revision),
        ("BIOS/UEFI", &b.bios_vendor),
        (tr("Versão do BIOS"), &b.bios_version),
        (tr("Data do BIOS"), &b.bios_date),
        ("Chipset", &b.chipset),
        ("Host bridge", &b.host_bridge),
    ] {
        d.metric_text(label, value);
    }
    for (label, value) in
        [(tr("Gabinete"), &b.chassis), (tr("Modo de boot"), &b.boot_mode), ("Secure Boot", &b.secure_boot)]
    {
        d.metric_text(label, value);
    }
    d.metric_text("TPM", &b.tpm);
    for x in &b.devices {
        let version = x.driver_version.value.as_ref().map(|v| t!("driver {0}", v).to_string());
        let parts = [Some(x.name.clone()), x.detail.clone(), Some(format!("{} {}", x.bus, x.id)), version];
        d.text(&x.kind.label().to_string(), parts.into_iter().flatten().collect::<Vec<_>>().join(", "));
    }
    for x in &b.slots {
        d.text(&t!("Slot {0}", &x.name).to_string(), x.summary());
    }
    if !b.ports.is_empty() {
        d.text(tr("Portas externas"), b.ports.join(", "));
    }
    d
}

fn memory(s: &Snapshot) -> Section {
    let (m, live) = (&s.info.memory, &s.memory);
    let mut d = Section::new(tr("Memória"));
    d.metric_text(tr("Tipo"), &m.kind);
    d.metric(tr("Instalada"), &m.installed_mib, whole_mib);
    d.metric(tr("Utilizável"), &live.total_mib, mib);
    d.metric(tr("Em uso"), &live.used_mib, mib);
    d.metric(tr("Canais"), &m.channels, usize::to_string);
    d.metric_text(tr("Slots"), &m.slots);
    d.metric(tr("Configurada"), &m.configured_mts, mts);
    d.metric(tr("Nominal"), &m.rated_mts, mts);
    d.metric(tr("Clock da DRAM"), &m.configured_mts, dram_mhz);
    d.metric(tr("Barramento"), &m.bus_width_bits, |v| format!("{v} bits"));
    d.metric(tr("Banda máxima"), &m.bandwidth_gbs, gbs);
    d.metric(tr("Tensão"), &m.voltage, volts);
    d.metric_text("ECC", &m.ecc);
    d.metric_text(tr("Timings JEDEC"), &m.spd_timings);
    if let Some(table) = &m.smbios.value {
        d.tables.push(Table {
            headers: vec![tr("Slot"), tr("Módulo"), tr("Fabricante"), tr("Part number"), tr("Velocidade")],
            rows: table
                .modules
                .iter()
                .map(|x| match x.size_mib {
                    Some(size) => vec![
                        x.locator.clone(),
                        format!("{} {}", whole_mib(&size), x.description()),
                        x.manufacturer.clone(),
                        x.part_number.clone(),
                        x.configured_mts.as_ref().map_or_else(|| "N/A".into(), mts),
                    ],
                    None => vec![x.locator.clone(), tr("Vazio").into(), "".into(), "".into(), "".into()],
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
        let size = m.size_mib.map_or_else(|| tr("tamanho desconhecido").into(), |v| whole_mib(&v));
        d.text(
            &t!("Módulo {0}", &m.bus_address).to_string(),
            format!(
                "{} {}, {size} {} {}, DRAM {}, {}",
                m.manufacturer,
                m.part_number,
                m.kind,
                m.module_type,
                m.dram_manufacturer,
                if m.crc_ok { tr("CRC válido") } else { tr("CRC inválido") }
            ),
        );
        d.tables.push(Table {
            headers: vec![tr("Perfil JEDEC"), "CL", "tRCD", "tRP", "tRAS", "tRC"],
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
    d.notes = s.info.spd.notes.iter().map(ToString::to_string).collect();
    d
}

fn gpu(n: usize, g: &GpuInfo, live: &GpuLive) -> Section {
    let mut d = Section::new(format!("GPU {n}"));
    d.text(tr("Nome"), &g.name);
    d.text(tr("Fabricante"), &g.vendor);
    d.metric(tr("Tipo"), &g.integrated, |v| if *v { tr("Integrada") } else { tr("Dedicada") }.into());
    d.metric_text(tr("Codinome"), &g.codename);
    d.metric_text(tr("Arquitetura"), &g.architecture);
    d.metric_text(tr("Litografia"), &g.lithography);
    d.metric_text(tr("Unidades"), &g.cores);
    d.metric_text(tr("Marca da placa"), &g.board_maker);
    d.text("PCI Bus ID", &g.pci_address);
    d.text("Device ID", &g.pci_id);
    d.metric_text(tr("Driver"), &g.driver);
    d.metric_text(tr("Versão do driver"), &g.driver_version);
    if cfg!(windows) {
        d.metric_text(tr("Data do driver"), &g.driver_date);
    }
    d.metric_text("VBIOS", &g.vbios);
    d.metric_text("Vulkan", &g.vulkan);
    d.metric("Ray tracing", &g.ray_tracing, yes_no);
    d.metric("Mesh shaders", &g.mesh_shaders, yes_no);
    d.metric_text("CUDA", &g.cuda);
    d.metric_text("ROCm", &g.rocm);
    d.metric_text("OpenCL", &g.opencl);
    d.metric_text(tr("Link PCIe"), &live.link_current);
    d.metric("Resizable BAR", &g.resizable_bar, yes_no);
    d.metric_text(tr("Tipo de memória"), &g.memory_type);
    d.metric(tr("Barramento"), &g.bus_width_bits, |v| format!("{v} bits"));
    d.metric(tr("Banda máxima"), &g.bandwidth_gbs, gbs);
    d.metric(tr("Uso"), &live.load_percent, percent);
    d.metric(tr("VRAM total"), &g.vram_total_mib, mib);
    d.metric(tr("VRAM em uso"), &live.vram_used_mib, mib);
    d.metric(tr("RAM usada"), &live.shared_used_mib, mib);
    d.metric(tr("Clock do núcleo"), &live.core_mhz, mhz);
    d.metric(tr("Clock máximo"), &g.max_core_mhz, mhz);
    d.metric(tr("Clock da memória"), &live.memory_mhz, mhz);
    d.metric(tr("Temperatura"), &live.temperature_c, celsius);
    d.metric(tr("Hotspot"), &live.hotspot_c, celsius);
    d.metric(tr("Ventoinha"), &live.fan_rpm, rpm);
    d.metric(tr("Potência"), &live.power_w, watts);
    d.metric_text(tr("Limitador"), &live.throttle);
    d
}

fn sensors(s: &Snapshot) -> Section {
    let mut d = Section::new(tr("Sensores"));
    d.tables.push(Table {
        headers: vec![tr("Grupo"), tr("Sensor"), tr("Mínimo"), tr("Atual"), tr("Máximo"), tr("Média")],
        rows: s
            .sensors
            .iter()
            .map(|r| {
                let cell = |v: Option<f64>| v.map_or_else(|| "N/A".into(), |v| r.kind.format(v));
                vec![
                    r.group.to_string(),
                    r.label.to_string(),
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
    d.notes = absent
        .missing()
        .into_iter()
        .map(|(l, why)| t!("N/A em {0}: {1}.", l, why.to_owned()).to_string())
        .collect();
    d
}

fn benchmark(r: &BenchResult) -> Section {
    let mut d = Section::new("Benchmark");
    d.text(tr("Versão"), r.version);
    d.text("Threads", r.threads);
    d.text("Single-thread", format!("{:.0}", r.single_score));
    d.text("Multi-thread", format!("{:.0}", r.multi_score));
    d.text(
        tr("Em relação ao Pentium 4 (estimativa)"),
        format!("{}×", number(r.single_score / PENTIUM4_SCORE, 2)),
    );
    d.text(tr("Ganho"), format!("{}×", number(r.scaling, 2)));
    if !r.optimized {
        d.notes.push(tr("Binário sem otimizações: compile com --release para um score comparável.").into());
    }
    d
}

fn gpu_benchmark(r: &GpuBenchResult) -> Section {
    let mut d = Section::new(tr("Benchmark de GPU"));
    d.text(tr("Versão"), r.version);
    d.text("GPU", &r.gpu);
    d.text(tr("Driver"), &r.driver);
    d.text(tr("Pontuação"), format!("{:.0}", r.score));
    d.text(tr("Ponto flutuante"), format!("{} GFLOPS", number(r.rates.gflops, 0)));
    d.text(tr("Inteiros"), format!("{} GIOPS", number(r.rates.giops, 0)));
    d.text(tr("Cópia de memória"), gbs(&r.rates.copy_gbs));
    d
}

pub fn yes_no(value: &bool) -> String {
    if *value { tr("Sim") } else { tr("Não") }.to_owned()
}

pub fn multiplier_range((min, max): &(f64, f64)) -> String {
    format!("x{} - x{}", number(*min, 0), number(*max, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Text;

    #[test]
    fn same_reason_is_listed_once() {
        let mut s = Section::new("x");
        s.metric_text("A", &Metric::<String>::na(Text::raw("root")));
        s.text("B", 1);
        s.metric_text("C", &Metric::<String>::na(Text::raw("root")));
        s.metric_text("D", &Metric::<String>::na(Text::raw("outro")));
        assert_eq!(s.missing(), [("A, C".to_owned(), "root"), ("D".to_owned(), "outro")]);
    }
}
