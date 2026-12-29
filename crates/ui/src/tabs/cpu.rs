use bira_pc_monitor_core::{
    Metric, Snapshot,
    cpu::CoreKind,
    format::{mhz, multiplier, percent, volts, watts},
    i18n::tr,
    report::multiplier_range,
    sensors::HISTORY_LEN,
    t,
};
use eframe::egui::{Ui, vec2};

use super::State;
use crate::{
    chip::{self, View},
    theme::palette,
    widgets::{
        GAP, card, cards, compact, field, field_text, fields, header, kpi, muted, segmented, sparkline,
        stretch, text, title,
    },
};

/// Nome comercial sem marcas registradas nem o clock: `Intel Core Ultra 7 165U`.
pub fn short_name(name: &str) -> String {
    let mut name = name.split(" @ ").next().unwrap_or(name).to_owned();
    for noise in ["(R)", "(TM)", "(r)", "(tm)", " Processor", " CPU"] {
        name = name.replace(noise, "");
    }
    // A AMD termina o nome com a contagem de cores, como em "Ryzen 9 9950X 16-Core".
    name.split_whitespace().filter(|w| !w.ends_with("-Core")).collect::<Vec<_>>().join(" ")
}

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let c = &s.info.cpu;
    let known: Vec<_> = [&c.codename, &c.lithography].into_iter().filter_map(|m| m.value.clone()).collect();
    header(ui, &short_name(&c.name), &known.join(", "), |ui| {
        let options = [(false, tr("Uso").to_owned()), (true, tr("Clock").to_owned())];
        segmented(ui, &mut state.show_clock, &options);
    });
    stretch(ui, "cpu", |ui, extra| {
        summary(ui, s);
        let dies = chip::dies(c);
        let small = c.cores <= 2 && dies.len() == 1 && ui.available_width() > 760.0;
        let (graph, bar) = if compact(ui) { (52.0, 62.0) } else { (80.0, 90.0) };
        let view = |bar: f32| View::Threads {
            cores: &s.cpu.cores,
            clock: state.show_clock,
            max_mhz: c.max_mhz.value.or(c.base_mhz.value).unwrap_or(5000.0).max(1.0),
            bar,
        };
        // Os gráficos crescem com a sobra da janela só até um limite, para não dominar a tela.
        let used = if small {
            // Um core sozinho não precisa da largura toda.
            let grow = extra.min(90.0);
            cards(ui, "cpu-small", 240.0, &[1.0, 2.2], |ui, i| match i {
                0 => chip::show_die(ui, c, &dies, 0, &view(bar + 40.0 + grow)),
                _ => history(ui, s, state.show_clock, bar + 65.0 + grow),
            });
            grow
        } else {
            let grow = (extra * 0.5).min(90.0);
            card(ui, |ui| history(ui, s, state.show_clock, graph + grow));
            // Em janelas estreitas os cores quebram em várias linhas, e as barras não crescem.
            let rows = chip::rows(ui, &dies, &view(bar)) as f32;
            let wide = !dies.is_empty() && ui.available_width() > 900.0;
            let taller = if wide { ((extra - grow) / rows).min(70.0) } else { 0.0 };
            if !dies.is_empty() {
                chip::show(ui, c, &dies, &view(bar + taller));
            }
            grow + taller * rows
        };
        details(ui, s);
        used
    });
}

fn summary(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    let with = |m: &Metric<f64>, text: fn(String) -> String| m.value.as_ref().map(|v| text(mhz(v)));
    let kinds: Vec<String> = [
        (Some(CoreKind::Performance), "P"),
        (Some(CoreKind::Efficiency), "E"),
        (Some(CoreKind::LowPower), "LP-E"),
    ]
    .into_iter()
    .filter_map(|(kind, name)| {
        let of_kind = c.topology.iter().filter(|x| x.kind == kind).map(|x| (x.package, x.core));
        let count = of_kind.collect::<std::collections::BTreeSet<_>>().len();
        (count > 0).then(|| format!("{count} {name}"))
    })
    .collect();
    cards(ui, "cpu-summary", 180.0, &[1.0; 4], |ui, i| match i {
        0 => {
            let threads = t!("{0} threads", c.threads).to_string();
            kpi(ui, tr("Uso total"), &s.cpu.load_percent, percent, &threads);
        }
        1 => {
            let max = with(&c.max_mhz, |v| t!("máximo de {0}", v).to_string()).unwrap_or_default();
            kpi(ui, tr("Core mais rápido"), &s.cpu.fastest_mhz, mhz, &max);
        }
        2 => {
            let bus = with(&c.bus_mhz, |v| t!("bus de {0}", v).to_string()).unwrap_or_default();
            kpi(ui, tr("Clock base"), &c.base_mhz, mhz, &bus);
        }
        _ => {
            let detail = if !kinds.is_empty() {
                kinds.join(", ")
            } else if c.threads > c.cores {
                tr("duas threads por núcleo").to_owned()
            } else {
                String::new()
            };
            kpi(ui, tr("Núcleos"), &Metric::ok(c.cores), usize::to_string, &detail);
        }
    });
}

/// Uso total ou, no modo de clock, o core mais rápido de cada instante.
fn history(ui: &mut Ui, s: &Snapshot, clock: bool, height: f32) {
    let seconds = tr("histórico recente");
    let size = vec2(ui.available_width(), height);
    let color = palette(ui).blue.solid;
    if !clock {
        title(ui, tr("Uso total"), seconds);
        let data = s.sensor("cpu.load").map_or(&[][..], |r| r.history.as_slice());
        sparkline(ui, data, Some((0.0, 100.0)), size, HISTORY_LEN, color);
        return;
    }
    title(ui, tr("Core mais rápido"), seconds);
    let rows: Vec<_> = s.cpu.cores.iter().filter_map(|c| s.sensor(&format!("cpu.{}.clock", c.cpu))).collect();
    let len = rows.iter().map(|r| r.history.len()).max().unwrap_or(0);
    let data: Vec<f32> = (0..len)
        .rev()
        .map(|back| {
            let at =
                |r: &&bira_pc_monitor_core::sensors::SensorRow| r.history.iter().rev().nth(back).copied();
            rows.iter().filter_map(at).fold(0.0, f32::max)
        })
        .collect();
    let max = s.info.cpu.max_mhz.value.map_or(5000.0, |v| v as f32);
    let max = data.iter().copied().fold(max, f32::max);
    sparkline(ui, &data, Some((0.0, max)), size, HISTORY_LEN, color);
}

fn details(ui: &mut Ui, s: &Snapshot) {
    let c = &s.info.cpu;
    cards(ui, "cpu-details", 270.0, &[1.0, 1.0, 1.0], |ui, i| match i {
        0 => {
            title(ui, tr("Identificação"), "");
            fields(ui, |ui| {
                field_text(ui, tr("Codinome"), &c.codename);
                field_text(ui, tr("Litografia"), &c.lithography);
                field_text(ui, tr("Encaixe"), &c.package);
                text(ui, tr("Arquitetura"), &c.architecture);
                field_text(ui, tr("Nível"), &c.x86_level);
                text(ui, tr("Cores / Threads"), format!("{} / {}", c.cores, c.threads));
                if c.sockets > 1 {
                    text(ui, "Sockets", c.sockets);
                }
                field(ui, tr("Family"), &c.family, |v| format!("{v} (0x{v:X})"));
                field(ui, tr("Model"), &c.model, |v| format!("{v} (0x{v:X})"));
                field(ui, "Stepping", &c.stepping, u32::to_string);
                field_text(ui, "Microcode", &c.microcode);
            });
        }
        1 => {
            title(ui, tr("Clocks e energia"), "");
            fields(ui, |ui| {
                field(ui, tr("Multiplicador"), &s.cpu.multiplier, multiplier);
                field(ui, tr("Faixa de multiplicador"), &c.multiplier_range(), multiplier_range);
                field(ui, "Bus", &c.bus_mhz, mhz);
                field(ui, tr("Mínimo"), &c.min_mhz, mhz);
                field(ui, tr("Máximo"), &c.max_mhz, mhz);
                field(ui, tr("Uncore máximo"), &c.uncore_max_mhz, mhz);
                field(ui, tr("Tensão (firmware)"), &c.firmware_volts, volts);
                field(ui, "TDP", &c.tdp_w, watts);
                field(ui, tr("Limite PL1"), &c.power_limit_long_w, watts);
                field(ui, tr("Limite PL2"), &c.power_limit_short_w, watts);
                field_text(ui, tr("Driver de clock"), &c.scaling_driver);
                field_text(ui, tr("Governor"), &s.cpu.governor);
                field_text(ui, tr("Preferência"), &s.cpu.energy_preference);
            });
        }
        _ => {
            title(ui, tr("Instruções"), "");
            muted(ui, c.instructions.join(", "));
            ui.add_space(GAP);
            muted(ui, &c.name);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::short_name;

    #[test]
    fn commercial_names() {
        for (full, short) in [
            ("Intel(R) Core(TM) Ultra 7 165U", "Intel Core Ultra 7 165U"),
            ("AMD Ryzen 9 9950X3D 16-Core Processor", "AMD Ryzen 9 9950X3D"),
            ("Intel(R) Pentium(R) 4 CPU 3.20GHz", "Intel Pentium 4 3.20GHz"),
            ("11th Gen Intel(R) Core(TM) i3-1115G4 @ 3.00GHz", "11th Gen Intel Core i3-1115G4"),
            ("4 × Cortex-A55 + 4 × Cortex-A76", "4 × Cortex-A55 + 4 × Cortex-A76"),
        ] {
            assert_eq!(short_name(full), short);
        }
    }
}
