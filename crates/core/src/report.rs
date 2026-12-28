//! Exportação em JSON e Markdown. Números de série e UUIDs nunca são coletados.

use std::fmt::Write;

use serde::Serialize;

use crate::{
    CollectError, Metric, Result, Snapshot, bench::BenchResult, cpu::cache_summary, sensors::SensorRow,
};

#[derive(Serialize)]
struct Report<'a> {
    generator: &'static str,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    bench: Option<&'a BenchResult>,
}

const GENERATOR: &str = concat!("CoreZ ", env!("CARGO_PKG_VERSION"));

pub fn to_json(snapshot: &Snapshot, bench: Option<&BenchResult>) -> Result<String> {
    serde_json::to_string_pretty(&Report { generator: GENERATOR, snapshot, bench })
        .map_err(|e| CollectError::parse("relatório JSON", e.to_string()))
}

/// Valor formatado ou `N/A (motivo)`.
fn show<T>(m: &Metric<T>, f: impl FnOnce(&T) -> String) -> String {
    match (&m.value, &m.note) {
        (Some(v), _) => f(v),
        (None, Some(why)) => format!("N/A ({why})"),
        (None, None) => "N/A".into(),
    }
}

fn text(m: &Metric<String>) -> String {
    show(m, String::clone)
}

struct Doc(String);

impl Doc {
    fn heading(&mut self, title: &str) {
        let _ = write!(self.0, "\n## {title}\n\n");
    }
    fn item(&mut self, label: &str, value: impl AsRef<str>) {
        let _ = writeln!(self.0, "- **{label}:** {}", value.as_ref());
    }
    fn line(&mut self, line: impl AsRef<str>) {
        let _ = writeln!(self.0, "{}", line.as_ref());
    }
}

pub fn to_markdown(s: &Snapshot, bench: Option<&BenchResult>) -> String {
    let mut d = Doc(format!("# Relatório {GENERATOR}\n\n"));
    let i = &s.info;
    d.item("Data", &s.taken_at);
    d.item("Kernel", &i.kernel);

    let c = &i.cpu;
    let mhz = |m: &Metric<f64>| show(m, |v| format!("{v:.0} MHz"));
    let watts = |m: &Metric<f64>| show(m, |v| format!("{v:.1} W"));
    d.heading("CPU");
    d.item("Nome", &c.name);
    d.item("Codinome", text(&c.codename));
    d.item("Litografia", text(&c.lithography));
    d.item(
        "Family / Model / Stepping",
        format!(
            "{} / {} / {}",
            show(&c.family, u32::to_string),
            show(&c.model, u32::to_string),
            show(&c.stepping, u32::to_string)
        ),
    );
    d.item("Microcode", text(&c.microcode));
    d.item("Cores / Threads", format!("{} / {}", c.cores, c.threads));
    d.item("TDP", watts(&c.tdp_w));
    d.item("PL1 / PL2", format!("{} / {}", watts(&c.power_limit_long_w), watts(&c.power_limit_short_w)));
    d.item("Clock base / máximo", format!("{} / {}", mhz(&c.base_mhz), mhz(&c.max_mhz)));
    d.item("Clock atual (core mais rápido)", mhz(&s.cpu.fastest_mhz));
    d.item("Uso", show(&s.cpu.load_percent, |v| format!("{v:.1} %")));
    d.item("Governor", text(&s.cpu.governor));
    d.item("Nível x86-64", text(&c.x86_level));
    d.item("Instruções", c.instructions.join(", "));

    d.heading("Caches");
    for cache in &c.caches {
        d.item(&cache.label(), cache_summary(cache));
    }

    let b = &i.board;
    d.heading("Placa-mãe");
    for (label, value) in [
        ("Sistema", &b.system_name),
        ("Fabricante", &b.vendor),
        ("Modelo", &b.model),
        ("Revisão", &b.revision),
        ("Chipset", &b.chipset),
        ("Host bridge", &b.host_bridge),
        ("BIOS/UEFI", &b.bios_vendor),
        ("Versão do BIOS", &b.bios_version),
        ("Data do BIOS", &b.bios_date),
        ("Boot", &b.boot_mode),
        ("Secure Boot", &b.secure_boot),
    ] {
        d.item(label, text(value));
    }

    let m = &i.memory;
    let gib = |mib: f64| format!("{:.2} GiB", mib / 1024.0);
    d.heading("Memória");
    d.item("Tipo", text(&m.kind));
    d.item("Instalada", show(&m.installed_mib, |v| gib(*v as f64)));
    d.item("Utilizável", show(&s.memory.total_mib, |v| gib(*v)));
    d.item("Em uso", show(&s.memory.used_mib, |v| gib(*v)));
    d.item("Canais", show(&m.channels, usize::to_string));
    d.item("Slots", text(&m.slots));
    d.item("Velocidade configurada", show(&m.configured_mts, |v| format!("{v} MT/s")));
    d.item("Velocidade nominal", show(&m.rated_mts, |v| format!("{v} MT/s")));
    d.item("Timings JEDEC", text(&m.spd_timings));

    d.heading("SPD");
    for module in &i.spd.modules {
        d.item(
            &module.bus_address,
            format!(
                "{} {} {} {}, {} MT/s, {}, DRAM {}",
                module.manufacturer,
                module.part_number,
                module.kind,
                module.module_type,
                module.max_mts,
                module.size_mib.map_or("tamanho desconhecido".into(), |v| gib(v as f64)),
                module.dram_manufacturer
            ),
        );
    }
    for note in &i.spd.notes {
        d.line(format!("- {note}"));
    }

    for (n, (g, live)) in i.gpus.iter().zip(&s.gpus).enumerate() {
        d.heading(&format!("GPU {n}: {}", g.name));
        d.item("Fabricante", &g.vendor);
        d.item("PCI", format!("{} [{}]", g.pci_address, g.pci_id));
        d.item("Driver", text(&g.driver));
        d.item("VBIOS", text(&g.vbios));
        d.item("Vulkan", text(&g.vulkan));
        d.item("CUDA", text(&g.cuda));
        d.item("ROCm", text(&g.rocm));
        d.item("VRAM", show(&g.vram_total_mib, |v| gib(*v)));
        d.item("VRAM em uso", show(&live.vram_used_mib, |v| gib(*v)));
        d.item("Uso", show(&live.load_percent, |v| format!("{v:.1} %")));
        d.item("Clock do núcleo", mhz(&live.core_mhz));
        d.item("Clock da memória", mhz(&live.memory_mhz));
        d.item("Temperatura", show(&live.temperature_c, |v| format!("{v:.1} °C")));
        d.item("Hotspot", show(&live.hotspot_c, |v| format!("{v:.1} °C")));
        d.item("Potência", watts(&live.power_w));
    }

    d.heading("Sensores");
    d.line("| Grupo | Sensor | Mín. | Atual | Máx. |\n|---|---|---:|---:|---:|");
    for r in &s.sensors {
        let cell = |v: Option<f64>| v.map_or("N/A".into(), |v| r.kind.format(v));
        let SensorRow { group, label, .. } = r;
        d.line(format!(
            "| {} | {} | {} | {} | {} |",
            group.replace('|', "/"),
            label.replace('|', "/"),
            cell(r.min),
            cell(r.current.value),
            cell(r.max)
        ));
    }

    if let Some(r) = bench {
        d.heading("Benchmark");
        d.item("Versão", r.version);
        d.item("Single-thread", format!("{:.0}", r.single_score));
        d.item("Multi-thread", format!("{:.0} ({} threads, {:.2}×)", r.multi_score, r.threads, r.scaling));
        if !r.optimized {
            d.line("- Binário sem otimizações: o score não é comparável.");
        }
    }
    if !s.errors.is_empty() {
        d.heading("Falhas de coleta");
        for e in &s.errors {
            d.line(format!("- {e}"));
        }
    }
    d.0
}
