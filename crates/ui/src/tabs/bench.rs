use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

use bira_pc_monitor_core::{
    CollectError, Snapshot,
    bench::{self, BenchResult, Control},
    i18n::{number, tr},
    t,
};
use eframe::egui::{RichText, Ui};

use crate::widgets::{columns_for, section, usage_bar};

/// Duração de cada fase (single e multi).
pub const PHASE: Duration = Duration::from_secs(5);

struct Running {
    receiver: Receiver<Result<BenchResult, CollectError>>,
    control: Control,
    started: Instant,
}

#[derive(Default)]
pub struct BenchState {
    running: Option<Running>,
    outcome: Option<Result<BenchResult, CollectError>>,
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
            Err(TryRecvError::Disconnected) => {
                Err(CollectError::Unsupported(t!("o benchmark foi interrompido")))
            }
        };
        self.outcome = Some(outcome);
        self.running = None;
    }

    fn start(&mut self, ctx: &eframe::egui::Context) {
        let (tx, receiver) = channel();
        let control = Control::default();
        let (ctx, worker) = (ctx.clone(), control.clone());
        std::thread::spawn(move || {
            let _ = tx.send(bench::run(PHASE, &worker));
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

/// Devolve `true` se o usuário pediu para ver o relatório.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut BenchState) -> bool {
    section(ui, tr("Benchmark de CPU"), |ui| {
        ui.label(
            tr("Repete um cálculo fixo (inteiros, crivo de primos, Mandelbrot e matrizes) em uma thread e depois em todas. Dura cerca de 10 segundos."),
        );
        ui.weak(
            t!("{0}: 1000 pontos equivalem a um núcleo do Core i3-1115G4.", bench::VERSION.to_owned())
                .to_string(),
        );
        ui.add_space(6.0);
        if let Some(running) = &state.running {
            let done = running.started.elapsed().as_secs_f64() / (PHASE.as_secs_f64() * 2.1);
            usage_bar(ui, done, if done < 0.52 { "Single-thread" } else { "Multi-thread" }.into());
            if ui.button(tr("Cancelar")).clicked() {
                running.control.cancel();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if ui.button(tr("Iniciar")).clicked() {
            state.start(ui.ctx());
        }
        match &state.outcome {
            Some(Ok(r)) => {
                ui.add_space(8.0);
                ui.label(RichText::new(&s.info.cpu.name).strong());
                ui.add_space(6.0);
                let scores = [
                    ("Single-thread", format!("{:.0}", r.single_score)),
                    ("Multi-thread", format!("{:.0}", r.multi_score)),
                    (tr("Ganho"), t!("{0}× com {1} threads", number(r.scaling, 2), r.threads).to_string()),
                ];
                let columns = columns_for(ui, 220.0, 3);
                for row in scores.chunks(columns) {
                    ui.columns(columns, |col| {
                        for (ui, (label, value)) in col.iter_mut().zip(row) {
                            ui.weak(*label);
                            ui.label(RichText::new(value).size(28.0).strong());
                        }
                    });
                }
                if !r.optimized {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        tr("Binário sem otimizações: compile com --release para um score comparável."),
                    );
                }
            }
            Some(Err(e)) => {
                ui.label(e.to_string());
            }
            None => {}
        }
    });

    let mut open_report = false;
    ui.horizontal(|ui| {
        open_report = ui.button(tr("Ver relatório")).clicked();
        ui.weak(tr("O resultado entra no relatório do sistema."));
    });
    open_report
}
