use bira_pc_monitor_core::{
    Snapshot,
    format::{celsius, gbs, mhz, mib, percent, rpm, watts},
    gpu::{GpuInfo, GpuLive},
    i18n::tr,
    report::yes_no,
    sensors::HISTORY_LEN,
    t,
};
use eframe::egui::{Color32, CornerRadius, Rect, RichText, Sense, Ui, pos2, vec2};

use super::State;
use crate::{
    theme::{bold, palette},
    widgets::{
        bar, card, cards, field, field_text, fields, header, kpi, metric, muted, segmented, sparkline,
        stretch, text, title,
    },
};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let gpus = &s.info.gpus;
    if gpus.is_empty() {
        header(ui, tr("Placa de vídeo"), "", |_| {});
        card(ui, |ui| {
            muted(ui, tr("Nenhuma GPU encontrada no barramento PCI."));
        });
        return;
    }
    state.gpu = state.gpu.min(gpus.len() - 1);
    let g = &gpus[state.gpu];
    let mut about: Vec<String> = g.integrated.value.map(|i| kind(i).to_owned()).into_iter().collect();
    about.extend(g.vram_total_mib.value.filter(|v| *v > 0.0).map(|v| mib(&v)));
    let options = labels(gpus);
    header(ui, &g.name, &about.join(", "), |ui| {
        if options.len() > 1 {
            segmented(ui, &mut state.gpu, &options);
        }
    });
    let (i, g) = (state.gpu, &gpus[state.gpu]);
    let Some(live) = s.gpus.get(i) else {
        card(ui, |ui| {
            muted(ui, tr("A coleta da GPU falhou neste ciclo; veja o aviso no menu lateral."));
        });
        return;
    };

    stretch(ui, "graphics", |ui, extra| {
        summary(ui, g, live);
        card(ui, |ui| memory(ui, s, g, live));
        charts(ui, s, i, g, 100.0 + extra);
        details(ui, g, live);
        extra
    });
}

fn kind(integrated: bool) -> &'static str {
    if integrated { tr("Integrada") } else { tr("Dedicada") }
}

/// "Dedicada" e "Integrada" se isso bastar para diferenciar as placas; senão, o número de cada uma.
pub fn labels(gpus: &[GpuInfo]) -> Vec<(usize, String)> {
    let pair = match gpus {
        [a, b] => a.integrated.value.zip(b.integrated.value).filter(|(a, b)| a != b),
        _ => None,
    };
    match pair {
        Some((a, b)) => vec![(0, kind(a).into()), (1, kind(b).into())],
        None => (0..gpus.len()).map(|i| (i, format!("GPU {i}"))).collect(),
    }
}

fn summary(ui: &mut Ui, g: &GpuInfo, live: &GpuLive) {
    let p = palette(ui);
    cards(ui, "gpu-summary", 190.0, &[1.0; 4], |ui, i| {
        let (fraction, color) = match i {
            0 => {
                kpi(ui, tr("Uso"), &live.load_percent, percent, tr("do núcleo"));
                (live.load_percent.value.map(|v| v / 100.0), p.blue.solid)
            }
            1 => {
                let max = g.max_core_mhz.value.map(|v| t!("máximo de {0}", mhz(&v)).to_string());
                kpi(ui, tr("Clock do núcleo"), &live.core_mhz, mhz, &max.unwrap_or_default());
                (live.core_mhz.value.zip(g.max_core_mhz.value).map(|(v, m)| v / m), p.blue.solid)
            }
            2 => {
                let memory =
                    live.memory_temperature_c.value.map(|v| t!("memória a {0}", celsius(&v)).to_string());
                kpi(ui, tr("Temperatura"), &live.temperature_c, celsius, &memory.unwrap_or_default());
                (live.temperature_c.value.map(|v| v / 100.0), p.sand.solid)
            }
            _ => {
                let limit = g.power_limit_w.value.map(|v| t!("limite de {0}", watts(&v)).to_string());
                kpi(ui, tr("Potência"), &live.power_w, watts, &limit.unwrap_or_default());
                (live.power_w.value.zip(g.power_limit_w.value).map(|(v, m)| v / m), p.sand.solid)
            }
        };
        ui.add_space(7.0);
        bar(ui, fraction, 7.0, color);
    });
}

/// A VRAM em blocos de 1 GiB ou, em GPUs integradas, a parte da RAM que elas usam.
fn memory(ui: &mut Ui, s: &Snapshot, g: &GpuInfo, live: &GpuLive) {
    let color = palette(ui).teal.solid;
    let total = g.vram_total_mib.value.filter(|v| *v > 0.0);
    let Some(total) = total.filter(|_| g.integrated.value != Some(true)) else {
        title(ui, tr("Memória compartilhada"), "");
        ui.horizontal_wrapped(|ui| {
            ui.weak(tr("RAM usada"));
            metric(ui, &live.shared_used_mib, mib);
            if let Some(ram) = &s.memory.total_mib.value {
                ui.weak(t!("de {0}", mib(ram)).to_string());
            }
        });
        let fraction = live.shared_used_mib.value.zip(s.memory.total_mib.value).map(|(v, m)| v / m);
        bar(ui, fraction, 10.0, color);
        return;
    };
    title(ui, tr("Memória de vídeo"), "");
    ui.horizontal_wrapped(|ui| {
        match &live.vram_used_mib.value {
            Some(used) => {
                ui.label(bold(mib(used)).size(19.0));
            }
            None => metric(ui, &live.vram_used_mib, mib),
        }
        ui.label(RichText::new(t!("de {0}", mib(&total)).to_string()).weak());
    });
    blocks(ui, live.vram_used_mib.value.unwrap_or(0.0) / total, (total / 1024.0).round() as usize, color);
}

fn blocks(ui: &mut Ui, fraction: f64, count: usize, color: Color32) {
    // Placas de muita memória juntam alguns GiB por bloco.
    let count = if count > 24 { 24 } else { count.max(1) };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let width = (rect.width() - 5.0 * (count - 1) as f32) / count as f32;
    let back = palette(ui).background;
    let radius = CornerRadius::same(5);
    for i in 0..count {
        let at = pos2(rect.left() + i as f32 * (width + 5.0), rect.top());
        let block = Rect::from_min_size(at, vec2(width, rect.height()));
        ui.painter().rect_filled(block, radius, back);
        let part = (fraction * count as f64 - i as f64).clamp(0.0, 1.0) as f32;
        if part > 0.0 {
            let filled = Rect::from_min_size(at, vec2(width * part, rect.height()));
            ui.painter().rect_filled(filled, radius, color);
        }
    }
}

fn charts(ui: &mut Ui, s: &Snapshot, i: usize, g: &GpuInfo, height: f32) {
    let p = palette(ui);
    let history = |id: &str| s.sensor(&format!("gpu.{i}.{id}")).map(|r| r.history.as_slice());
    // Sem sensor de temperatura na lista, o segundo gráfico é o do clock.
    let temperature = history("temp").filter(|h| !h.is_empty());
    cards(ui, "gpu-charts", 260.0, &[1.0; 2], |ui, n| {
        let max_clock = g.max_core_mhz.value.map(|m| (0.0, m as f32));
        let (name, detail, data, range, color) = match (n, temperature) {
            (0, _) => (tr("Uso do núcleo"), tr("0 a 100 %"), history("load"), Some((0.0, 100.0)), p.blue),
            (_, Some(t)) => (tr("Temperatura"), tr("0 a 100 °C"), Some(t), Some((0.0, 100.0)), p.sand),
            _ => (tr("Clock do núcleo"), "", history("core"), max_clock, p.blue),
        };
        title(ui, name, detail);
        let size = vec2(ui.available_width(), height);
        sparkline(ui, data.unwrap_or_default(), range, size, HISTORY_LEN, color.solid);
    });
}

fn details(ui: &mut Ui, g: &GpuInfo, live: &GpuLive) {
    cards(ui, "gpu-details", 270.0, &[1.0; 3], |ui, i| match i {
        0 => {
            title(ui, tr("Identificação"), "");
            fields(ui, |ui| {
                text(ui, tr("Fabricante"), &g.vendor);
                field(ui, tr("Tipo"), &g.integrated, |v| kind(*v).into());
                field_text(ui, tr("Codinome"), &g.codename);
                field_text(ui, tr("Arquitetura"), &g.architecture);
                field_text(ui, tr("Litografia"), &g.lithography);
                field_text(ui, tr("Unidades"), &g.cores);
                field_text(ui, tr("Marca da placa"), &g.board_maker);
                text(ui, "PCI Bus ID", &g.pci_address);
                text(ui, "Device ID", &g.pci_id);
                field_text(ui, "Subsystem", &g.subsystem_id);
                field_text(ui, tr("Revisão"), &g.revision);
                field_text(ui, "VBIOS", &g.vbios);
                field_text(ui, tr("Driver"), &g.driver);
                field_text(ui, tr("Versão do driver"), &g.driver_version);
                if cfg!(windows) {
                    field_text(ui, tr("Data do driver"), &g.driver_date);
                }
                if cfg!(target_os = "linux") {
                    field_text(ui, tr("Dispositivo DRM"), &g.drm_card);
                }
                text(ui, tr("Leitura por"), &g.backend);
            });
        }
        1 => {
            title(ui, tr("Clocks e memória"), "");
            fields(ui, |ui| {
                field(ui, tr("Clock da memória"), &live.memory_mhz, mhz);
                field_text(ui, tr("Tipo de memória"), &g.memory_type);
                field(ui, tr("Barramento"), &g.bus_width_bits, |v| format!("{v} bits"));
                field(ui, tr("Banda máxima"), &g.bandwidth_gbs, gbs);
                field(ui, tr("Uso da memória"), &live.memory_load_percent, percent);
                field(ui, tr("VRAM total"), &g.vram_total_mib, mib);
                field(ui, tr("VRAM em uso"), &live.vram_used_mib, mib);
                field(ui, tr("RAM usada"), &live.shared_used_mib, mib);
                field_text(ui, tr("Link PCIe máx."), &g.link_max);
                field_text(ui, tr("Link PCIe atual"), &live.link_current);
                field(ui, "Resizable BAR", &g.resizable_bar, yes_no);
                let bars: Vec<_> = g
                    .bars
                    .iter()
                    .map(|b| format!("BAR{} {}", b.index, mib(&(b.size as f64 / 1_048_576.0))))
                    .collect();
                text(ui, tr("Memória PCI"), if bars.is_empty() { "N/A".into() } else { bars.join(", ") });
            });
        }
        _ => {
            title(ui, tr("Energia e recursos"), "");
            fields(ui, |ui| {
                field(ui, tr("Hotspot"), &live.hotspot_c, celsius);
                field(ui, tr("Memória"), &live.memory_temperature_c, celsius);
                field(ui, tr("Ventoinha"), &live.fan_rpm, rpm);
                field(ui, tr("Ventoinha (%)"), &live.fan_percent, |v| format!("{v:.0} %"));
                field(ui, tr("Limite"), &g.power_limit_w, watts);
                field_text(ui, tr("Limitador"), &live.throttle);
                field_text(ui, "Vulkan", &g.vulkan);
                field(ui, "Ray tracing", &g.ray_tracing, yes_no);
                field(ui, "Mesh shaders", &g.mesh_shaders, yes_no);
                field_text(ui, "CUDA", &g.cuda);
                field_text(ui, "ROCm", &g.rocm);
                field_text(ui, "OpenCL", &g.opencl);
            });
        }
    });
}
