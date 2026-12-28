use corez_core::{Snapshot, sensors::HISTORY_LEN};
use eframe::egui::{Ui, vec2};

use super::State;
use crate::widgets::{field, field_text, fields, metric, mib, section, sparkline, text, usage_bar};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let (m, live) = (&s.info.memory, &s.memory);
    section(ui, "Uso em tempo real", |ui| {
        if let (Some(used), Some(total)) = (live.used_mib.value, live.total_mib.value) {
            usage_bar(ui, used / total, format!("{} de {} em uso", mib(&used), mib(&total)));
        }
        if let Some(row) = s.sensor("mem.used") {
            sparkline(ui, &row.history, Some((0.0, 100.0)), vec2(ui.available_width(), 60.0), HISTORY_LEN);
        }
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("Disponível", &live.available_mib),
                ("Cache", &live.cached_mib),
                ("Swap em uso", &live.swap_used_mib),
                ("Swap total", &live.swap_total_mib),
            ] {
                ui.weak(label);
                metric(ui, value, mib);
                ui.add_space(10.0);
            }
        });
    });

    ui.columns(2, |col| {
        section(&mut col[0], "Geral", |ui| {
            fields(ui, "mem-general", |ui| {
                field_text(ui, "Tipo", &m.kind);
                field(ui, "Instalada", &m.installed_mib, |v| mib(&(*v as f64)));
                field(ui, "Utilizável", &m.usable_mib, |v| mib(&(*v as f64)));
                field(ui, "Canais", &m.channels, usize::to_string);
                field_text(ui, "Slots", &m.slots);
                field(ui, "Capacidade máx.", &m.max_capacity_mib, |v| mib(&(*v as f64)));
                field_text(ui, "ECC", &m.ecc);
            });
        });
        section(&mut col[1], "Velocidade e timings", |ui| {
            fields(ui, "mem-speed", |ui| {
                field(ui, "Configurada", &m.configured_mts, |v| format!("{v} MT/s"));
                field(ui, "Nominal", &m.rated_mts, |v| format!("{v} MT/s"));
                field(ui, "Tensão", &m.voltage, |v| format!("{v:.2} V"));
                field_text(ui, "Timings JEDEC", &m.spd_timings);
            });
        });
    });

    match &m.smbios.value {
        Some(table) => {
            for (i, d) in table.modules.iter().enumerate() {
                section(ui, &format!("Slot {}", d.locator), |ui| {
                    let Some(size) = d.size_mib else {
                        ui.weak("Vazio");
                        return;
                    };
                    fields(ui, &format!("slot-{i}"), |ui| {
                        text(ui, "Módulo", format!("{} {} {}", mib(&(size as f64)), d.kind, d.form_factor));
                        text(ui, "Fabricante", &d.manufacturer);
                        text(ui, "Part number", &d.part_number);
                    });
                });
            }
        }
        None => section(ui, "Mais detalhes", |ui| {
            ui.label(
                "Slots, canais e a velocidade configurada ficam na tabela SMBIOS, que o Linux restringe ao root.",
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !state.smbios_pending(),
                        eframe::egui::Button::new("Autorizar leitura única"),
                    )
                    .on_hover_text(
                        "O sistema pedirá a sua senha para executar: cat /sys/firmware/dmi/tables/DMI",
                    )
                    .clicked()
                {
                    state.request_smbios(ui.ctx());
                }
                if state.smbios_pending() {
                    ui.spinner();
                }
                if let Some(e) = &state.smbios_error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        }),
    }
}
