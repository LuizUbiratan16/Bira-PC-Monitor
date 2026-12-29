pub mod bench;
pub mod caches;
pub mod cpu;
pub mod graphics;
pub mod mainboard;
pub mod memory;
pub mod report;
pub mod sensors;
pub mod spd;

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bira_pc_monitor_core::{
    i18n::{Text, tr},
    t,
};
use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Cpu,
    Caches,
    Mainboard,
    Memory,
    Spd,
    Graphics,
    Sensors,
    Bench,
    Report,
}

impl Tab {
    pub const ALL: [Self; 9] = [
        Self::Cpu,
        Self::Caches,
        Self::Mainboard,
        Self::Memory,
        Self::Spd,
        Self::Graphics,
        Self::Sensors,
        Self::Bench,
        Self::Report,
    ];

    /// Nome estável, para arquivos e ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Caches => "caches",
            Self::Mainboard => "mainboard",
            Self::Memory => "memory",
            Self::Spd => "spd",
            Self::Graphics => "graphics",
            Self::Sensors => "sensors",
            Self::Bench => "bench",
            Self::Report => "report",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Caches => "Caches",
            Self::Mainboard => tr("Placa-mãe"),
            Self::Memory => tr("Memória"),
            Self::Spd => "SPD",
            Self::Graphics => tr("Gráficos"),
            Self::Sensors => tr("Sensores"),
            Self::Bench => "Benchmark",
            Self::Report => tr("Relatório"),
        }
    }
}

/// Seleções do usuário que sobrevivem à troca de aba.
#[derive(Default)]
pub struct State {
    pub show_clock: bool,
    pub gpu: usize,
    pub dimm: usize,
    pub sensor_filter: String,
    pub bench: bench::BenchState,
    pub report: report::ReportState,
    smbios: Option<Receiver<Result<Vec<u8>, Text>>>,
    pub smbios_error: Option<Text>,
}

impl State {
    pub fn smbios_pending(&self) -> bool {
        self.smbios.is_some()
    }

    /// Pede ao polkit para ler a tabela SMBIOS uma única vez. O Bira PC Monitor continua sem privilégios.
    pub fn request_smbios(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.smbios = Some(rx);
        self.smbios_error = None;
        std::thread::spawn(move || {
            let result = std::process::Command::new("pkexec")
                .args(["/usr/bin/cat", bira_pc_monitor_core::smbios::TABLE_PATH])
                .output()
                .map_err(|e| t!("não foi possível executar o pkexec (pacote polkit): {0}", e.to_string()))
                .and_then(|out| match out.status.code() {
                    Some(0) => Ok(out.stdout),
                    Some(126 | 127) => Err(t!("autorização negada ou cancelada")),
                    _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned().into()),
                });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn poll_smbios(&mut self) -> Option<Vec<u8>> {
        let result = match self.smbios.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(t!("a leitura foi interrompida")),
        };
        self.smbios = None;
        match result {
            Ok(table) => Some(table),
            Err(e) => {
                self.smbios_error = Some(e);
                None
            }
        }
    }
}

/// O botão que pede a leitura única da tabela SMBIOS, com o andamento e o erro. Só no Linux.
fn authorize_smbios(ui: &mut egui::Ui, state: &mut State) {
    ui.horizontal_wrapped(|ui| {
        let command = format!("cat {}", bira_pc_monitor_core::smbios::TABLE_PATH);
        if ui
            .add_enabled(!state.smbios_pending(), egui::Button::new(tr("Autorizar leitura única")))
            .on_hover_text(t!("O sistema pedirá a sua senha para executar: {0}", command).to_string())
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
}
