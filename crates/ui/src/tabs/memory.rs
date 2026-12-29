use bira_pc_monitor_core::{
    Snapshot,
    format::{mib, mts, volts, whole_mib},
    i18n::tr,
    sensors::HISTORY_LEN,
    smbios::{MemoryDevice, TABLE_PATH},
    t,
};
use eframe::egui::{Ui, vec2};

use super::State;
use crate::widgets::{
    field, field_text, fields, masonry, metric, remaining_height, section, sparkline, text, usage_bar,
};

pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    let (m, live) = (&s.info.memory, &s.memory);
    // O gráfico fica com o que os cartões de baixo não usam (altura do quadro anterior).
    let key = ui.make_persistent_id("memory-cards");
    let cards_height: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(400.0);
    let graph = (remaining_height(ui) - cards_height - 110.0).clamp(60.0, 900.0);
    section(ui, tr("Uso em tempo real"), |ui| {
        if let (Some(used), Some(total)) = (live.used_mib.value, live.total_mib.value) {
            usage_bar(ui, used / total, t!("{0} de {1} em uso", mib(&used), mib(&total)).to_string());
        }
        if let Some(row) = s.sensor("mem.used") {
            sparkline(ui, &row.history, Some((0.0, 100.0)), vec2(ui.available_width(), graph), HISTORY_LEN);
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

    let modules = m.smbios.value.as_ref().map(|t| t.modules.as_slice());
    // Geral, velocidade e um cartão por slot (ou um explicando a falta da tabela).
    let count = 2 + modules.map_or(1, <[_]>::len);
    let used = masonry(ui, "memory", 360.0, count, |ui, card| match card {
        0 => general(ui, s),
        1 => speed(ui, s),
        n => match modules {
            Some(list) => slot(ui, n - 2, &list[n - 2]),
            None => details(ui, s, state),
        },
    });
    ui.data_mut(|d| d.insert_temp(key, used));
}

fn general(ui: &mut Ui, s: &Snapshot) {
    let m = &s.info.memory;
    section(ui, tr("Geral"), |ui| {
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
}

fn speed(ui: &mut Ui, s: &Snapshot) {
    let m = &s.info.memory;
    section(ui, tr("Velocidade e timings"), |ui| {
        fields(ui, "mem-speed", |ui| {
            field(ui, tr("Configurada"), &m.configured_mts, mts);
            field(ui, tr("Nominal"), &m.rated_mts, mts);
            field(ui, tr("Tensão"), &m.voltage, volts);
            field_text(ui, tr("Timings JEDEC"), &m.spd_timings);
        });
    });
}

fn slot(ui: &mut Ui, i: usize, d: &MemoryDevice) {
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

/// Sem a tabela SMBIOS: o motivo e, no Linux, o botão para autorizar a leitura.
fn details(ui: &mut Ui, s: &Snapshot, state: &mut State) {
    section(ui, tr("Mais detalhes"), |ui| {
        // No Windows a tabela não exige autorização: se faltou, não há o que o usuário possa liberar.
        if cfg!(windows) {
            if let Some(reason) = &s.info.memory.smbios.note {
                ui.label(t!("vem da tabela SMBIOS: {0}", reason).to_string());
            }
            return;
        }
        ui.label(tr(
            "Slots, canais e a velocidade configurada ficam na tabela SMBIOS, que o Linux restringe ao root.",
        ));
        ui.horizontal_wrapped(|ui| {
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
    });
}
