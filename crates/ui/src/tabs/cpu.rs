use corez_core::{Snapshot, cpu::cache_summary, sensors::HISTORY_LEN};
use eframe::egui::{RichText, Ui, vec2};

use super::State;
use crate::widgets::{field, field_text, fields, mhz, percent, section, sparkline, text, watts};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let c = &s.info.cpu;
    section(ui, "Processador", |ui| {
        ui.label(RichText::new(&c.name).size(17.0).strong());
        ui.add_space(4.0);
        ui.columns(2, |col| {
            fields(&mut col[0], "cpu-id", |ui| {
                field_text(ui, "Codinome", &c.codename);
                field_text(ui, "Litografia", &c.lithography);
                text(ui, "Arquitetura", &c.architecture);
                field_text(ui, "Nível", &c.x86_level);
                text(ui, "Cores / Threads", format!("{} / {}", c.cores, c.threads));
                if c.sockets > 1 {
                    text(ui, "Sockets", c.sockets.to_string());
                }
            });
            fields(&mut col[1], "cpu-rev", |ui| {
                field(ui, "Family", &c.family, |v| format!("{v} (0x{v:X})"));
                field(ui, "Model", &c.model, |v| format!("{v} (0x{v:X})"));
                field(ui, "Stepping", &c.stepping, u32::to_string);
                field_text(ui, "Microcode", &c.microcode);
                field(ui, "TDP", &c.tdp_w, watts);
                field(ui, "Limite PL1", &c.power_limit_long_w, watts);
                field(ui, "Limite PL2", &c.power_limit_short_w, watts);
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new("Instruções").weak());
        ui.label(c.instructions.join(", "));
    });

    ui.columns(2, |col| {
        section(&mut col[0], "Clocks", |ui| {
            fields(ui, "cpu-clock", |ui| {
                field(ui, "Core mais rápido", &s.cpu.fastest_mhz, mhz);
                field(ui, "Multiplicador", &s.cpu.multiplier, |v| format!("x{v:.1}"));
                field(ui, "Bus", &c.bus_mhz, mhz);
                field(ui, "Base", &c.base_mhz, mhz);
                field(ui, "Mínimo", &c.min_mhz, mhz);
                field(ui, "Máximo", &c.max_mhz, mhz);
            });
        });
        section(&mut col[1], "Cache e energia", |ui| {
            fields(ui, "cpu-cache", |ui| {
                for cache in &c.caches {
                    text(ui, &cache.label(), cache_summary(cache));
                }
                field_text(ui, "Driver de clock", &c.scaling_driver);
                field_text(ui, "Governor", &s.cpu.governor);
                field_text(ui, "Preferência", &s.cpu.energy_preference);
            });
        });
    });

    section(ui, "Tempo real por thread", |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut state.show_clock, false, "Uso");
            ui.selectable_value(&mut state.show_clock, true, "Clock");
            ui.separator();
            ui.weak("Uso total");
            crate::widgets::metric(ui, &s.cpu.load_percent, percent);
        });
        let (suffix, range) = if state.show_clock {
            ("clock", (0.0, c.max_mhz.value.unwrap_or(5000.0) as f32))
        } else {
            ("load", (0.0, 100.0))
        };
        let columns = ((ui.available_width() / 190.0) as usize).clamp(1, s.cpu.cores.len().max(1));
        for row in s.cpu.cores.chunks(columns) {
            ui.columns(columns, |col| {
                for (ui, core) in col.iter_mut().zip(row) {
                    ui.horizontal(|ui| {
                        ui.weak(format!("CPU {}", core.cpu));
                        if state.show_clock {
                            crate::widgets::metric(ui, &core.mhz, mhz);
                        } else {
                            crate::widgets::metric(ui, &core.load_percent, percent);
                        }
                    });
                    let history = s
                        .sensor(&format!("cpu.{}.{suffix}", core.cpu))
                        .map_or(&[][..], |r| r.history.as_slice());
                    sparkline(ui, history, Some(range), vec2(ui.available_width(), 46.0), HISTORY_LEN);
                }
            });
        }
    });
}
