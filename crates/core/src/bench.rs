//! Benchmark de CPU determinístico.
//!
//! Cada unidade de trabalho faz sempre as mesmas contas e devolve a mesma soma de verificação.
//! O score é proporcional a unidades por segundo e só é comparável entre execuções com a mesma
//! [`VERSION`] e o mesmo perfil de compilação (release).

use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{CollectError, Result};

pub const VERSION: &str = "bira-bench-2";

/// Pontos de um núcleo do Pentium 4 de 3,0 GHz, a referência da escala.
pub const PENTIUM4_SCORE: f64 = 1000.0;

/// Unidades por segundo de um núcleo do Core i3-1115G4 a 4,1 GHz, medidas.
const I3_UNITS_PER_SECOND: f64 = 1425.0;

/// Quantas vezes o Core i3-1115G4 supera o Pentium 4 de 3,0 GHz em um núcleo.
///
/// É uma estimativa: não há um Pentium 4 à mão para medir. Vem do Single Thread Rating do PassMark
/// (cpubenchmark.net, fim de 2026): 2532 contra 528.
const I3_OVER_PENTIUM4: f64 = 2532.0 / 528.0;

/// Unidades por segundo que valem [`PENTIUM4_SCORE`].
const REFERENCE_UNITS_PER_SECOND: f64 = I3_UNITS_PER_SECOND / I3_OVER_PENTIUM4;

/// Soma esperada de uma unidade em qualquer CPU com ponto flutuante IEEE 754.
const EXPECTED: u64 = 8_242_435_022_309_410_314;

#[derive(Debug, Clone, Serialize)]
pub struct BenchResult {
    pub version: &'static str,
    pub single_score: f64,
    pub multi_score: f64,
    pub threads: usize,
    /// Quantas vezes o multi-thread supera o single-thread.
    pub scaling: f64,
    pub seconds_per_phase: f64,
    /// Falso se o binário não foi compilado com otimizações.
    pub optimized: bool,
}

/// Uma unidade: mistura inteira, crivo de primos, Mandelbrot e produto de matrizes.
pub fn work_unit(seed: u64) -> u64 {
    let mut hash = seed ^ 0x9E37_79B9_7F4A_7C15;
    let mut mix = |v: u64| {
        hash ^= v;
        hash = hash.wrapping_mul(0xBF58_476D_1CE4_E5B9).rotate_left(27);
    };

    let mut x = 0x2545_F491_4F6C_DD1D_u64;
    for _ in 0..100_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        mix(x);
    }

    let mut composite = [false; 32_768];
    for i in 2..composite.len() {
        if !composite[i] {
            mix(i as u64);
            for j in (i * i..composite.len()).step_by(i) {
                composite[j] = true;
            }
        }
    }

    for py in 0..32 {
        for px in 0..32 {
            let (cx, cy) = (f64::from(px) / 16.0 - 1.5, f64::from(py) / 16.0 - 1.0);
            let (mut a, mut b, mut n) = (0.0_f64, 0.0_f64, 0u64);
            while n < 256 && a * a + b * b <= 4.0 {
                (a, b) = (a * a - b * b + cx, 2.0 * a * b + cy);
                n += 1;
            }
            mix(n);
        }
    }

    const N: usize = 48;
    let mut m = [[0.0_f64; N]; N];
    let mut p = [[0.0_f64; N]; N];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = ((i * 7 + j * 13) % 17) as f64 / 17.0;
        }
    }
    for i in 0..N {
        for k in 0..N {
            for j in 0..N {
                p[i][j] += m[i][k] * m[k][j];
            }
        }
    }
    for row in &p {
        mix(row.iter().sum::<f64>().to_bits());
    }
    hash
}

/// Permite cancelar o benchmark de outra thread.
#[derive(Debug, Clone, Default)]
pub struct Control {
    cancel: Arc<AtomicBool>,
}

impl Control {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

fn phase(threads: usize, duration: Duration, control: &Control) -> Result<f64> {
    let units = AtomicU64::new(0);
    let corrupted = AtomicBool::new(false);
    let start = Instant::now();
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while start.elapsed() < duration && !control.is_cancelled() {
                    if work_unit(black_box(0)) != EXPECTED {
                        corrupted.store(true, Ordering::Relaxed);
                        return;
                    }
                    units.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    if control.is_cancelled() {
        return Err(CollectError::Unsupported(t!("benchmark cancelado")));
    }
    if corrupted.into_inner() {
        return Err(CollectError::Unsupported(t!(
            "a soma de verificação divergiu: a CPU pode estar instável (overclock ou undervolt)"
        )));
    }
    let rate = units.into_inner() as f64 / start.elapsed().as_secs_f64();
    Ok(rate / REFERENCE_UNITS_PER_SECOND * PENTIUM4_SCORE)
}

/// Bloqueia por cerca de `2 × duration`. Rode fora da thread da UI.
pub fn run(duration: Duration, control: &Control) -> Result<BenchResult> {
    let threads = thread::available_parallelism().map_or(1, usize::from);
    // Aquecimento curto para o clock subir.
    phase(1, duration / 10, control)?;
    let single_score = phase(1, duration, control)?;
    let multi_score = phase(threads, duration, control)?;
    Ok(BenchResult {
        version: VERSION,
        single_score,
        multi_score,
        threads,
        scaling: multi_score / single_score.max(f64::MIN_POSITIVE),
        seconds_per_phase: duration.as_secs_f64(),
        optimized: !cfg!(debug_assertions),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_is_deterministic() {
        assert_eq!(work_unit(0), EXPECTED);
        assert_ne!(work_unit(1), EXPECTED);
    }

    #[test]
    fn a_short_run_scores_every_phase() {
        let result = run(Duration::from_millis(200), &Control::default()).unwrap();
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["version"], VERSION);
    }

    #[test]
    fn cancel_stops_early() {
        let control = Control::default();
        control.cancel();
        let start = Instant::now();
        assert!(run(Duration::from_secs(30), &control).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
