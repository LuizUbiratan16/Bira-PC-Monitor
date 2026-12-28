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

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Caches => "Caches",
            Self::Mainboard => "Mainboard",
            Self::Memory => "Memory",
            Self::Spd => "SPD",
            Self::Graphics => "Graphics",
            Self::Sensors => "Sensors",
            Self::Bench => "Bench",
            Self::Report => "Report",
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
    smbios: Option<Receiver<Result<Vec<u8>, String>>>,
    pub smbios_error: Option<String>,
}

impl State {
    pub fn smbios_pending(&self) -> bool {
        self.smbios.is_some()
    }

    /// Pede ao polkit para ler a tabela SMBIOS uma única vez. O CoreZ continua sem privilégios.
    pub fn request_smbios(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.smbios = Some(rx);
        self.smbios_error = None;
        std::thread::spawn(move || {
            let result = std::process::Command::new("pkexec")
                .args(["/usr/bin/cat", corez_core::smbios::TABLE_PATH])
                .output()
                .map_err(|e| format!("não foi possível executar o pkexec (pacote polkit): {e}"))
                .and_then(|out| match out.status.code() {
                    Some(0) => Ok(out.stdout),
                    Some(126 | 127) => Err("autorização negada ou cancelada".into()),
                    _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
                });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn poll_smbios(&mut self) -> Option<Vec<u8>> {
        let result = match self.smbios.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("a leitura foi interrompida".into()),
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
