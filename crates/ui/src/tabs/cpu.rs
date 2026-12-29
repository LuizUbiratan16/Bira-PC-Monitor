use bira_pc_monitor_core::{
    Snapshot,
    cpu::cache_summary,
    format::{mhz, multiplier, percent, watts},
    i18n::tr,
    sensors::HISTORY_LEN,
};
use eframe::egui::{RichText, Ui, vec2};

use super::State;
use crate::widgets::{
    columns_for, field, field_text, fields, lead_and_two, pair, remaining_height, section, sparkline, text,
};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let c = &s.info.cpu;
    lead_and_two(ui, |ui| identity(ui, s), |ui| clocks(ui, s), |ui| caches(ui, s));

    // Os gráficos das threads ficam com o resto da altura.
    let free = remaining_height(ui);
    section(ui, tr("Tempo real por thread"), |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut state.show_clock, false, tr("Uso"));
            ui.selectable_value(&mut state.show_clock, true, tr("Clock"));
            ui.separator();
            ui.weak(tr("Uso total"));
            crate::widgets::metric(ui, &s.cpu.load_percent, percent);
        });
        let (suffix, range) = if state.show_clock {
            ("clock", (0.0, c.max_mhz.value.unwrap_or(5000.0) as f32))
        } else {
            ("load", (0.0, 100.0))
        };
        let count = s.cpu.cores.len().max(1);
        // Linhas cheias: 14 threads viram 7 + 7, e não 13 + 1.
        let rows = count.div_ceil(columns_for(ui, 180.0, count));
        let columns = count.div_ceil(rows);
        // 100 pontos cobrem o título e os botões do cartão; 34, o rótulo de cada linha.
        let height = ((free - 100.0) / rows as f32 - 34.0).clamp(46.0, 420.0);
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
                    sparkline(ui, history, Some(range), vec2(ui.available_width(), height), HISTORY_LEN);
                }
            });
        }
    });
}

fn identity(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    section(ui, tr("Processador"), |ui| {
        ui.label(RichText::new(&c.name).size(17.0).strong());
        ui.add_space(4.0);
        pair(
            ui,
            |ui| {
                fields(ui, "cpu-id", |ui| {
                    field_text(ui, tr("Codinome"), &c.codename);
                    field_text(ui, tr("Litografia"), &c.lithography);
                    text(ui, tr("Arquitetura"), &c.architecture);
                    field_text(ui, tr("Nível"), &c.x86_level);
                    text(ui, tr("Cores / Threads"), format!("{} / {}", c.cores, c.threads));
                    if c.sockets > 1 {
                        text(ui, "Sockets", c.sockets.to_string());
                    }
                });
            },
            |ui| {
                fields(ui, "cpu-rev", |ui| {
                    field(ui, tr("Family"), &c.family, |v| format!("{v} (0x{v:X})"));
                    field(ui, tr("Model"), &c.model, |v| format!("{v} (0x{v:X})"));
                    field(ui, "Stepping", &c.stepping, u32::to_string);
                    field_text(ui, "Microcode", &c.microcode);
                    field(ui, "TDP", &c.tdp_w, watts);
                    field(ui, tr("Limite PL1"), &c.power_limit_long_w, watts);
                    field(ui, tr("Limite PL2"), &c.power_limit_short_w, watts);
                });
            },
        );
        ui.add_space(4.0);
        ui.label(RichText::new(tr("Instruções")).weak());
        ui.label(c.instructions.join(", "));
    });
}

fn clocks(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    section(ui, tr("Clocks"), |ui| {
        fields(ui, "cpu-clock", |ui| {
            field(ui, tr("Core mais rápido"), &s.cpu.fastest_mhz, mhz);
            field(ui, tr("Multiplicador"), &s.cpu.multiplier, multiplier);
            field(ui, "Bus", &c.bus_mhz, mhz);
            field(ui, tr("Base"), &c.base_mhz, mhz);
            field(ui, tr("Mínimo"), &c.min_mhz, mhz);
            field(ui, tr("Máximo"), &c.max_mhz, mhz);
        });
    });
}

fn caches(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    section(ui, tr("Cache e energia"), |ui| {
        fields(ui, "cpu-cache", |ui| {
            for cache in &c.caches {
                text(ui, &cache.label(), cache_summary(cache));
            }
            field_text(ui, tr("Driver de clock"), &c.scaling_driver);
            field_text(ui, tr("Governor"), &s.cpu.governor);
            field_text(ui, tr("Preferência"), &s.cpu.energy_preference);
        });
    });
}
