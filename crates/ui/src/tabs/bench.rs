use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

use bira_pc_monitor_core::{
    CollectError, Snapshot,
    bench::{self, BenchResult, Control, PENTIUM4_SCORE},
    format::gbs,
    gpu_bench::{self, GpuBenchResult},
    i18n::{number, tr},
    report::Benches,
    t,
};
use eframe::egui::{self, Label, Ui};

use super::{cpu::short_name, graphics};
use crate::{
    theme::{bold, palette},
    widgets::{bar, button, card, cards, fields, header, muted, primary_button, segmented, text, title},
};

/// Duração de cada fase (single e multi).
pub const PHASE: Duration = Duration::from_secs(5);
/// Duração de cada uma das três fases da GPU.
pub const GPU_PHASE: Duration = Duration::from_secs(3);

struct Running<T> {
    receiver: Receiver<Result<T, CollectError>>,
    control: Control,
    started: Instant,
    phase: Arc<AtomicUsize>,
}

/// Um benchmark em outra thread e o último resultado dele.
struct Job<T> {
    running: Option<Running<T>>,
    outcome: Option<Result<T, CollectError>>,
}

impl<T> Default for Job<T> {
    fn default() -> Self {
        Self { running: None, outcome: None }
    }
}

impl<T: Clone + Send + 'static> Job<T> {
    fn result(&self) -> Option<T> {
        self.outcome.as_ref()?.as_ref().ok().cloned()
    }

    fn poll(&mut self) {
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

    fn start(
        &mut self,
        ctx: &egui::Context,
        run: impl FnOnce(&Control, &AtomicUsize) -> Result<T, CollectError> + Send + 'static,
    ) {
        let (tx, receiver) = channel();
        let (control, phase) = (Control::default(), Arc::new(AtomicUsize::new(0)));
        let (ctx, worker, at) = (ctx.clone(), control.clone(), phase.clone());
        std::thread::spawn(move || {
            let _ = tx.send(run(&worker, &at));
            ctx.request_repaint();
        });
        self.outcome = None;
        self.running = Some(Running { receiver, control, started: Instant::now(), phase });
    }

    fn cancel(&self) {
        if let Some(r) = &self.running {
            r.control.cancel();
        }
    }

    /// O cartão com o andamento, se estiver rodando. `total` é a duração esperada.
    fn progress(&self, ui: &mut Ui, total: Duration, name: impl FnOnce(usize, f64) -> String) {
        let Some(running) = &self.running else { return };
        card(ui, |ui| {
            let done = running.started.elapsed().as_secs_f64() / total.as_secs_f64();
            title(ui, &name(running.phase.load(Ordering::Relaxed), done), tr("em andamento"));
            bar(ui, Some(done), 12.0, palette(ui).blue.solid);
            ui.add_space(8.0);
            if button(ui, tr("Cancelar")).clicked() {
                running.control.cancel();
            }
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}

#[derive(Default)]
pub struct BenchState {
    /// Qual dos dois está na tela.
    show_gpu: bool,
    cpu: Job<BenchResult>,
    gpu: Job<GpuBenchResult>,
}

impl BenchState {
    pub fn results(&self) -> Benches {
        Benches { cpu: self.cpu.result(), gpu: self.gpu.result() }
    }

    pub fn poll(&mut self) {
        self.cpu.poll();
        self.gpu.poll();
    }

    /// Um de cada vez, para um não atrapalhar a medida do outro.
    fn busy(&self) -> bool {
        self.cpu.running.is_some() || self.gpu.running.is_some()
    }
}

impl Drop for BenchState {
    fn drop(&mut self) {
        self.cpu.cancel();
        self.gpu.cancel();
    }
}

/// Devolve `true` se o usuário pediu para ver o relatório.
pub fn show(ui: &mut Ui, s: &Snapshot, state: &mut BenchState, gpu: &mut usize) -> bool {
    let mut open_report = false;
    let (mut start, busy) = (false, state.busy());
    let (name, about, again) = if state.show_gpu {
        let about = tr("Três cálculos em Vulkan, sem abrir janela. Dura cerca de 10 segundos.");
        (tr("Benchmark de GPU"), about, state.gpu.outcome.is_some())
    } else {
        let about = tr("Um cálculo fixo em uma thread e depois em todas. Dura cerca de 10 segundos.");
        (tr("Benchmark de CPU"), about, state.cpu.outcome.is_some())
    };
    header(ui, name, about, |ui| {
        open_report = button(ui, tr("Ver relatório"))
            .on_hover_text(tr("O resultado entra no relatório do sistema."))
            .clicked();
        if !busy {
            start = primary_button(ui, if again { tr("Rodar de novo") } else { tr("Iniciar") }).clicked();
        }
        segmented(ui, &mut state.show_gpu, &[(false, "CPU".to_owned()), (true, "GPU".to_owned())]);
    });
    if state.show_gpu {
        show_gpu(ui, s, state, gpu, start);
    } else {
        show_cpu(ui, s, state, start);
    }
    open_report
}

fn score(ui: &mut Ui, value: f64) {
    ui.add(Label::new(bold(format!("{value:.0}")).size(48.0)).extend());
}

fn show_gpu(ui: &mut Ui, s: &Snapshot, state: &mut BenchState, selected: &mut usize, start: bool) {
    let gpus = &s.info.gpus;
    let Some(gpu) = gpus.get((*selected).min(gpus.len().saturating_sub(1))) else {
        card(ui, |ui| {
            muted(ui, tr("Nenhuma GPU encontrada no barramento PCI."));
        });
        return;
    };
    if gpus.len() > 1 && !state.busy() {
        segmented(ui, selected, &graphics::labels(gpus));
    }
    if start {
        let gpu = gpu.clone();
        state.gpu.start(ui.ctx(), move |control, phase| {
            gpu_bench::run(&gpu, GPU_PHASE, control, |n| phase.store(n, Ordering::Relaxed))
        });
    }
    state.gpu.progress(ui, GPU_PHASE.mul_f64(gpu_bench::PHASES as f64 * 1.1), |phase, _| {
        gpu_bench::phase_name(phase).to_string()
    });
    let result = match &state.gpu.outcome {
        Some(Ok(r)) => Some(r),
        Some(Err(e)) => {
            card(ui, |ui| {
                ui.label(e.to_string());
            });
            None
        }
        None => None,
    };
    if let Some(r) = result {
        card(ui, |ui| {
            muted(ui, tr("Pontuação"));
            score(ui, r.score);
            muted(ui, tr("1000 pontos equivalem à GPU integrada do Core i3-1115G4"));
        });
    }
    cards(ui, "gpu-about", 300.0, &[1.0; 2], |ui, i| match i {
        0 => {
            title(ui, tr("Resultado"), "");
            let rate = |of: fn(&GpuBenchResult) -> String| result.map_or_else(|| "N/A".into(), of);
            fields(ui, |ui| {
                text(ui, "GPU", result.map_or(&gpu.name, |r| &r.gpu));
                let value = rate(|r| format!("{} GFLOPS", number(r.rates.gflops, 0)));
                text(ui, tr("Ponto flutuante"), value);
                text(ui, tr("Inteiros"), rate(|r| format!("{} GIOPS", number(r.rates.giops, 0))));
                text(ui, tr("Cópia de memória"), rate(|r| gbs(&r.rates.copy_gbs)));
                text(ui, tr("Driver"), rate(|r| r.driver.clone()));
                text(ui, tr("Versão"), gpu_bench::VERSION);
            });
        }
        _ => {
            title(ui, tr("O que é medido"), "");
            muted(
                ui,
                tr(
                    "Contas com float de 32 bits, contas com inteiros de 32 bits e cópia de memória da GPU. A pontuação é a média geométrica das três. Os resultados são conferidos, e uma divergência indica GPU instável.",
                ),
            );
        }
    });
}

fn show_cpu(ui: &mut Ui, s: &Snapshot, state: &mut BenchState, start: bool) {
    if start {
        state.cpu.start(ui.ctx(), |control, _| bench::run(PHASE, control));
    }
    state.cpu.progress(ui, PHASE.mul_f64(2.1), |_, done| {
        if done < 0.52 { "Single-thread" } else { "Multi-thread" }.to_owned()
    });
    let p = palette(ui);
    match &state.cpu.outcome {
        Some(Ok(r)) => {
            let top = r.multi_score.max(r.single_score).max(1.0);
            cards(ui, "scores", 260.0, &[1.0; 2], |ui, i| {
                let (label, points, detail) = match i {
                    0 => (
                        "Single-thread",
                        r.single_score,
                        tr("1000 pontos equivalem a um Pentium 4 de 3,0 GHz (estimativa)").to_owned(),
                    ),
                    _ => ("Multi-thread", r.multi_score, t!("{0} threads", r.threads).to_string()),
                };
                muted(ui, label);
                score(ui, points);
                bar(ui, Some(points / top), 11.0, p.blue.solid);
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
                let result = state.cpu.result();
                let pentiums = result.as_ref().map_or_else(
                    || "N/A".into(),
                    |r| t!("{0} Pentium 4", number(r.single_score / PENTIUM4_SCORE, 1)).to_string(),
                );
                text(ui, tr("Um núcleo"), pentiums);
                let gain = result.map_or_else(|| "N/A".into(), |r| format!("{}×", number(r.scaling, 2)));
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
            ui.add_space(6.0);
            muted(
                ui,
                tr(
                    "O Pentium 4 não foi medido: a escala usa a razão entre ele e o Core i3-1115G4 no PassMark.",
                ),
            );
        }
    });
}
