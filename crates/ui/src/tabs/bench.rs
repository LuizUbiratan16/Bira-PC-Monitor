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
use eframe::egui::{Label, Ui};

use super::cpu::short_name;
use crate::{
    theme::{bold, palette},
    widgets::{bar, button, card, cards, fields, header, muted, primary_button, text, title},
};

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
    let mut open_report = false;
    let (mut start, running) = (false, state.running.is_some());
    header(
        ui,
        tr("Benchmark de CPU"),
        tr("Um cálculo fixo em uma thread e depois em todas. Dura cerca de 10 segundos."),
        |ui| {
            open_report = button(ui, tr("Ver relatório"))
                .on_hover_text(tr("O resultado entra no relatório do sistema."))
                .clicked();
            if !running {
                let label = if state.outcome.is_some() { tr("Rodar de novo") } else { tr("Iniciar") };
                start = primary_button(ui, label).clicked();
            }
        },
    );
    if start {
        state.start(ui.ctx());
    }
    let p = palette(ui);
    if let Some(running) = &state.running {
        card(ui, |ui| {
            let done = running.started.elapsed().as_secs_f64() / (PHASE.as_secs_f64() * 2.1);
            title(ui, if done < 0.52 { "Single-thread" } else { "Multi-thread" }, tr("em andamento"));
            bar(ui, Some(done), 12.0, p.blue.solid);
            ui.add_space(8.0);
            if button(ui, tr("Cancelar")).clicked() {
                running.control.cancel();
            }
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    match &state.outcome {
        Some(Ok(r)) => {
            let top = r.multi_score.max(r.single_score).max(1.0);
            cards(ui, "scores", 260.0, &[1.0; 2], |ui, i| {
                let (label, score, detail) = match i {
                    0 => (
                        "Single-thread",
                        r.single_score,
                        tr("1000 pontos equivalem a um núcleo do Core i3-1115G4").to_owned(),
                    ),
                    _ => ("Multi-thread", r.multi_score, t!("{0} threads", r.threads).to_string()),
                };
                muted(ui, label);
                ui.add(Label::new(bold(format!("{score:.0}")).size(48.0)).extend());
                bar(ui, Some(score / top), 11.0, p.blue.solid);
                ui.add_space(2.0);
                muted(ui, detail);
            });
            if !r.optimized {
                card(ui, |ui| {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        tr("Binário sem otimizações: compile com --release para um score comparável."),
                    );
                });
            }
        }
        Some(Err(e)) => card(ui, |ui| {
            ui.label(e.to_string());
        }),
        None => {}
    }
    cards(ui, "about", 300.0, &[1.0; 2], |ui, i| match i {
        0 => {
            title(ui, tr("Resultado"), "");
            fields(ui, |ui| {
                text(ui, tr("Processador"), short_name(&s.info.cpu.name));
                let gain =
                    state.result().map_or_else(|| "N/A".into(), |r| format!("{}×", number(r.scaling, 2)));
                text(ui, tr("Ganho com todas as threads"), gain);
                text(ui, tr("Versão"), bench::VERSION);
            });
        }
        _ => {
            title(ui, tr("O que é medido"), "");
            muted(
                ui,
                tr(
                    "Operações com inteiros, crivo de primos, Mandelbrot e produto de matrizes. O resultado é conferido no fim, e uma divergência indica CPU instável.",
                ),
            );
        }
    });
    open_report
}
