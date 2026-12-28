use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

use corez_core::{
    Snapshot,
    bench::{self, BenchResult, Control},
};
use eframe::egui::Ui;

use crate::{
    export::Format,
    widgets::{fields, section, text, usage_bar},
};

/// Duração de cada fase (single e multi).
pub const PHASE: Duration = Duration::from_secs(5);

struct Running {
    receiver: Receiver<Result<BenchResult, String>>,
    control: Control,
    started: Instant,
}

#[derive(Default)]
pub struct BenchState {
    running: Option<Running>,
    outcome: Option<Result<BenchResult, String>>,
}

impl BenchState {
    pub fn result(&self) -> Option<&BenchResult> {
        self.outcome.as_ref()?.as_ref().ok()
    }

    pub fn poll(&mut self) {
        let Some(running) = &self.running else { return };
        let outcome = match running.receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("o benchmark foi interrompido".into()),
        };
        self.outcome = Some(outcome);
        self.running = None;
    }

    fn start(&mut self, ctx: &eframe::egui::Context) {
        let (tx, receiver) = channel();
        let control = Control::default();
        let (ctx, worker) = (ctx.clone(), control.clone());
        std::thread::spawn(move || {
            let _ = tx.send(bench::run(PHASE, &worker).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.outcome = None;
        self.running = Some(Running { receiver, control, started: Instant::now() });
    }
}

impl Drop for BenchState {
    fn drop(&mut self) {
        if let Some(r) = &self.running {
            r.control.cancel();
        }
    }
}

/// Devolve o formato, se o usuário pediu para exportar.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut BenchState) -> Option<Format> {
    section(ui, "Benchmark de CPU", |ui| {
        ui.label(
            "Repete um cálculo fixo (inteiros, crivo de primos, Mandelbrot e matrizes) em uma thread e \
             depois em todas. Dura cerca de 10 segundos.",
        );
        ui.weak(format!("{}: 1000 pontos equivalem a um núcleo do Core i3-1115G4.", bench::VERSION));
        ui.add_space(6.0);
        if let Some(running) = &state.running {
            let done = running.started.elapsed().as_secs_f64() / (PHASE.as_secs_f64() * 2.1);
            usage_bar(ui, done, if done < 0.52 { "Single-thread" } else { "Multi-thread" }.into());
            if ui.button("Cancelar").clicked() {
                running.control.cancel();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if ui.button("Iniciar").clicked() {
            state.start(ui.ctx());
        }
        match &state.outcome {
            Some(Ok(r)) => {
                ui.add_space(8.0);
                fields(ui, "bench", |ui| {
                    text(ui, "CPU", &s.info.cpu.name);
                    text(ui, "Single-thread", format!("{:.0}", r.single_score));
                    text(ui, "Multi-thread", format!("{:.0}", r.multi_score));
                    text(ui, "Ganho", format!("{:.2}× com {} threads", r.scaling, r.threads));
                });
                if !r.optimized {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Binário de debug: compile com --release para um score comparável.",
                    );
                }
            }
            Some(Err(e)) => {
                ui.label(e);
            }
            None => {}
        }
    });

    let mut export = None;
    section(ui, "Relatório", |ui| {
        ui.label("Reúne todas as abas e, se houver, o resultado do benchmark. Não inclui números de série.");
        ui.horizontal(|ui| {
            for format in Format::ALL {
                if ui.button(format.label()).clicked() {
                    export = Some(format);
                }
            }
        });
    });
    export
}
