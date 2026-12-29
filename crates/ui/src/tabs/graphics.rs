use std::fmt::Display;

use bira_pc_monitor_core::{
    Metric, Snapshot,
    format::{celsius, mhz, mib, percent, rpm, watts},
    i18n::tr,
    sensors::HISTORY_LEN,
};
use eframe::egui::{self, RichText, Ui, vec2};

use super::State;
use crate::widgets::{field, field_text, fields, metric, section, sparkline, text};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let gpus = &s.info.gpus;
    if gpus.is_empty() {
        ui.label(if cfg!(windows) {
            tr("O Bira PC Monitor ainda não lê a GPU no Windows.")
        } else {
            tr("Nenhuma GPU encontrada no barramento PCI.")
        });
        return;
    }
    state.gpu = state.gpu.min(gpus.len() - 1);
    let i = state.gpu;
    egui::ComboBox::from_id_salt("gpu")
        .width(420.0)
        .selected_text(format!("GPU {i}: {}", gpus[i].name))
        .show_ui(ui, |ui| {
            for (n, g) in gpus.iter().enumerate() {
                ui.selectable_value(&mut state.gpu, n, format!("GPU {n}: {}", g.name));
            }
        });
    ui.add_space(4.0);
    let g = &gpus[i];
    let Some(live) = s.gpus.get(i) else {
        ui.label(tr("A coleta da GPU falhou neste ciclo; veja o aviso na barra de status."));
        return;
    };

    section(ui, tr("Identificação"), |ui| {
        ui.label(RichText::new(&g.name).size(17.0).strong());
        ui.add_space(4.0);
        ui.columns(2, |col| {
            fields(&mut col[0], "gpu-id", |ui| {
                text(ui, tr("Fabricante"), &g.vendor);
                field(ui, tr("Tipo"), &g.integrated, |v| {
                    if *v { tr("Integrada") } else { tr("Dedicada") }.into()
                });
                text(ui, "PCI Bus ID", &g.pci_address);
                text(ui, "Device ID", &g.pci_id);
                field_text(ui, "Subsystem", &g.subsystem_id);
                field_text(ui, tr("Revisão"), &g.revision);
                field_text(ui, "VBIOS", &g.vbios);
            });
            fields(&mut col[1], "gpu-driver", |ui| {
                field_text(ui, tr("Driver"), &g.driver);
                field_text(ui, tr("Versão do driver"), &g.driver_version);
                field_text(ui, tr("Dispositivo DRM"), &g.drm_card);
                field_text(ui, tr("Link PCIe máx."), &g.link_max);
                field_text(ui, tr("Link PCIe atual"), &live.link_current);
                let bars: Vec<_> = g
                    .bars
                    .iter()
                    .map(|b| format!("BAR{} {}", b.index, mib(&(b.size as f64 / 1_048_576.0))))
                    .collect();
                text(ui, tr("Memória PCI"), if bars.is_empty() { "N/A".into() } else { bars.join(", ") });
                text(ui, tr("Leitura por"), &g.backend);
            });
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            api(ui, "Vulkan", &g.vulkan);
            api(ui, "CUDA", &g.cuda);
            api(ui, "ROCm", &g.rocm);
            api(ui, "OpenCL", &g.opencl);
        });
    });

    ui.columns(2, |col| {
        section(&mut col[0], tr("Uso e memória"), |ui| {
            fields(ui, "gpu-load", |ui| {
                field(ui, tr("Uso"), &live.load_percent, percent);
                field(ui, tr("Uso da memória"), &live.memory_load_percent, percent);
                field(ui, tr("VRAM total"), &g.vram_total_mib, mib);
                field(ui, tr("VRAM em uso"), &live.vram_used_mib, mib);
                field(ui, tr("RAM usada"), &live.shared_used_mib, mib);
                field(ui, tr("Clock do núcleo"), &live.core_mhz, mhz);
                field(ui, tr("Clock máximo"), &g.max_core_mhz, mhz);
                field(ui, tr("Clock da memória"), &live.memory_mhz, mhz);
            });
        });
        section(&mut col[1], tr("Temperatura e energia"), |ui| {
            fields(ui, "gpu-thermal", |ui| {
                field(ui, tr("Temperatura"), &live.temperature_c, celsius);
                field(ui, tr("Hotspot"), &live.hotspot_c, celsius);
                field(ui, tr("Memória"), &live.memory_temperature_c, celsius);
                field(ui, tr("Ventoinha"), &live.fan_rpm, rpm);
                field(ui, tr("Ventoinha (%)"), &live.fan_percent, |v| format!("{v:.0} %"));
                field(ui, tr("Potência"), &live.power_w, watts);
                field(ui, tr("Limite"), &g.power_limit_w, watts);
            });
        });
    });

    section(ui, tr("Tempo real"), |ui| {
        ui.columns(2, |col| {
            let max_clock = g.max_core_mhz.value.map(|m| (0.0, m as f32));
            for (ui, (title, id, range)) in col.iter_mut().zip([
                (tr("Uso (0 a 100 %)"), "load", Some((0.0, 100.0))),
                (tr("Clock do núcleo"), "core", max_clock),
            ]) {
                ui.weak(title);
                let history = s.sensor(&format!("gpu.{i}.{id}")).map_or(&[][..], |r| r.history.as_slice());
                sparkline(ui, history, range, vec2(ui.available_width(), 60.0), HISTORY_LEN);
            }
        });
    });
}

fn api(ui: &mut Ui, name: &str, value: &Metric<impl Display>) {
    ui.weak(name);
    metric(ui, value, ToString::to_string);
    ui.add_space(12.0);
}
