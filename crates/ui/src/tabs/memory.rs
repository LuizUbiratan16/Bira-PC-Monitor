use bira_pc_monitor_core::{
    Snapshot,
    format::{mib, mts, volts, whole_mib},
    i18n::tr,
    sensors::HISTORY_LEN,
    smbios::TABLE_PATH,
    t,
};
use eframe::egui::{Ui, vec2};

use super::State;
use crate::widgets::{field, field_text, fields, metric, section, sparkline, text, usage_bar};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let (m, live) = (&s.info.memory, &s.memory);
    section(ui, tr("Uso em tempo real"), |ui| {
        if let (Some(used), Some(total)) = (live.used_mib.value, live.total_mib.value) {
            usage_bar(ui, used / total, t!("{0} de {1} em uso", mib(&used), mib(&total)).to_string());
        }
        if let Some(row) = s.sensor("mem.used") {
            sparkline(ui, &row.history, Some((0.0, 100.0)), vec2(ui.available_width(), 60.0), HISTORY_LEN);
        }
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                (tr("Disponível"), &live.available_mib),
                ("Cache", &live.cached_mib),
                (tr("Swap em uso"), &live.swap_used_mib),
                (tr("Swap total"), &live.swap_total_mib),
            ] {
                ui.weak(label);
                metric(ui, value, mib);
                ui.add_space(10.0);
            }
        });
    });

    ui.columns(2, |col| {
        section(&mut col[0], tr("Geral"), |ui| {
            fields(ui, "mem-general", |ui| {
                field_text(ui, tr("Tipo"), &m.kind);
                field(ui, tr("Instalada"), &m.installed_mib, whole_mib);
                field(ui, tr("Utilizável"), &m.usable_mib, whole_mib);
                field(ui, tr("Canais"), &m.channels, usize::to_string);
                field_text(ui, tr("Slots"), &m.slots);
                field(ui, tr("Capacidade máx."), &m.max_capacity_mib, whole_mib);
                field_text(ui, "ECC", &m.ecc);
            });
        });
        section(&mut col[1], tr("Velocidade e timings"), |ui| {
            fields(ui, "mem-speed", |ui| {
                field(ui, tr("Configurada"), &m.configured_mts, mts);
                field(ui, tr("Nominal"), &m.rated_mts, mts);
                field(ui, tr("Tensão"), &m.voltage, volts);
                field_text(ui, tr("Timings JEDEC"), &m.spd_timings);
            });
        });
    });

    match &m.smbios.value {
        Some(table) => {
            for (i, d) in table.modules.iter().enumerate() {
                section(ui, &t!("Slot {0}", &d.locator).to_string(), |ui| {
                    let Some(size) = d.size_mib else {
                        ui.weak(tr("Vazio"));
                        return;
                    };
                    fields(ui, &format!("slot-{i}"), |ui| {
                        text(ui, tr("Módulo"), format!("{} {}", whole_mib(&size), d.description()));
                        text(ui, tr("Fabricante"), &d.manufacturer);
                        text(ui, tr("Part number"), &d.part_number);
                    });
                });
            }
        }
        // No Windows a tabela não exige autorização: se faltou, não há o que o usuário possa liberar.
        None if cfg!(windows) => section(ui, tr("Mais detalhes"), |ui| {
            if let Some(reason) = &m.smbios.note {
                ui.label(t!("vem da tabela SMBIOS: {0}", reason).to_string());
            }
        }),
        None => section(ui, tr("Mais detalhes"), |ui| {
            ui.label(
                tr("Slots, canais e a velocidade configurada ficam na tabela SMBIOS, que o Linux restringe ao root."),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !state.smbios_pending(),
                        eframe::egui::Button::new(tr("Autorizar leitura única")),
                    )
                    .on_hover_text(
                        t!("O sistema pedirá a sua senha para executar: {0}", format!("cat {TABLE_PATH}"))
                            .to_string(),
                    )
                    .clicked()
                {
                    state.request_smbios(ui.ctx());
                }
                if state.smbios_pending() {
                    ui.spinner();
                }
                if let Some(e) = &state.smbios_error {
                    ui.colored_label(ui.visuals().error_fg_color, e.to_string());
                }
            });
        }),
    }
}
