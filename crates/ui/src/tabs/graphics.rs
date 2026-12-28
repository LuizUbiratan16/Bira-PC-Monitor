use corez_core::{Snapshot, sensors::HISTORY_LEN};
use eframe::egui::{self, RichText, Ui, vec2};

use super::State;
use crate::widgets::{
    celsius, field, field_text, fields, metric, mhz, mib, percent, section, sparkline, text, watts,
};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let gpus = &s.info.gpus;
    if gpus.is_empty() {
        ui.label("Nenhuma GPU encontrada no barramento PCI.");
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
        ui.label("A coleta da GPU falhou neste ciclo; veja o aviso na barra de status.");
        return;
    };

    section(ui, "Identificação", |ui| {
        ui.label(RichText::new(&g.name).size(17.0).strong());
        ui.add_space(4.0);
        ui.columns(2, |col| {
            fields(&mut col[0], "gpu-id", |ui| {
                text(ui, "Fabricante", &g.vendor);
                field(ui, "Tipo", &g.integrated, |v| if *v { "Integrada" } else { "Dedicada" }.into());
                text(ui, "PCI Bus ID", &g.pci_address);
                text(ui, "Device ID", &g.pci_id);
                field_text(ui, "Subsystem", &g.subsystem_id);
                field_text(ui, "Revisão", &g.revision);
                field_text(ui, "VBIOS", &g.vbios);
            });
            fields(&mut col[1], "gpu-driver", |ui| {
                field_text(ui, "Driver", &g.driver);
                field_text(ui, "Versão do driver", &g.driver_version);
                field_text(ui, "Dispositivo DRM", &g.drm_card);
                field_text(ui, "Link PCIe máx.", &g.link_max);
                field_text(ui, "Link PCIe atual", &live.link_current);
                let bars: Vec<_> = g
                    .bars
                    .iter()
                    .map(|b| format!("BAR{} {}", b.index, mib(&(b.size as f64 / 1_048_576.0))))
                    .collect();
                text(ui, "Memória PCI", if bars.is_empty() { "N/A".into() } else { bars.join(", ") });
                text(ui, "Leitura por", &g.backend);
            });
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (name, api) in
                [("Vulkan", &g.vulkan), ("CUDA", &g.cuda), ("ROCm", &g.rocm), ("OpenCL", &g.opencl)]
            {
                ui.weak(name);
                metric(ui, api, String::clone);
                ui.add_space(12.0);
            }
        });
    });

    ui.columns(2, |col| {
        section(&mut col[0], "Uso e memória", |ui| {
            fields(ui, "gpu-load", |ui| {
                field(ui, "Uso", &live.load_percent, percent);
                field(ui, "Uso da memória", &live.memory_load_percent, percent);
                field(ui, "VRAM total", &g.vram_total_mib, mib);
                field(ui, "VRAM em uso", &live.vram_used_mib, mib);
                field(ui, "RAM usada pela GPU", &live.shared_used_mib, mib);
                field(ui, "Clock do núcleo", &live.core_mhz, mhz);
                field(ui, "Clock máximo", &g.max_core_mhz, mhz);
                field(ui, "Clock da memória", &live.memory_mhz, mhz);
            });
        });
        section(&mut col[1], "Temperatura e energia", |ui| {
            fields(ui, "gpu-thermal", |ui| {
                field(ui, "Temperatura", &live.temperature_c, celsius);
                field(ui, "Hotspot", &live.hotspot_c, celsius);
                field(ui, "Memória", &live.memory_temperature_c, celsius);
                field(ui, "Ventoinha", &live.fan_rpm, |v| format!("{v:.0} RPM"));
                field(ui, "Ventoinha (%)", &live.fan_percent, |v| format!("{v:.0} %"));
                field(ui, "Potência", &live.power_w, watts);
                field(ui, "Limite", &g.power_limit_w, watts);
            });
        });
    });

    section(ui, "Tempo real", |ui| {
        ui.columns(2, |col| {
            let max_clock = g.max_core_mhz.value.map(|m| (0.0, m as f32));
            for (ui, (title, id, range)) in col.iter_mut().zip([
                ("Uso (0 a 100 %)", "load", Some((0.0, 100.0))),
                ("Clock do núcleo", "core", max_clock),
            ]) {
                ui.weak(title);
                let history = s.sensor(&format!("gpu.{i}.{id}")).map_or(&[][..], |r| r.history.as_slice());
                sparkline(ui, history, range, vec2(ui.available_width(), 60.0), HISTORY_LEN);
            }
        });
    });
}
