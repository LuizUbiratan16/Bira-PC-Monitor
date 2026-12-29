//! Benchmark de GPU: o que ele mede e como vira pontuação. Quem roda na GPU é o `bira-gpu-common`.

use serde::Serialize;

use crate::i18n::Text;

pub const VERSION: &str = "bira-gpu-bench-1";

/// O que vale 1000 pontos: a GPU integrada do Core i3-1115G4, medida com o driver Mesa 26.3.
const REFERENCE: Rates = Rates { gflops: 762.0, giops: 372.0, copy_gbs: 11.1 };

/// O que se mediu, por segundo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rates {
    /// Bilhões de operações com `float` de 32 bits.
    pub gflops: f64,
    /// Bilhões de operações com inteiros de 32 bits.
    pub giops: f64,
    /// Gigabytes copiados dentro da memória da GPU.
    pub copy_gbs: f64,
}

impl Rates {
    /// Média geométrica das três medidas sobre a referência: nenhuma domina as outras.
    pub fn score(&self) -> f64 {
        let r = REFERENCE;
        1000.0
            * ((self.gflops / r.gflops) * (self.giops / r.giops) * (self.copy_gbs / r.copy_gbs))
                .powf(1.0 / 3.0)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuBenchResult {
    pub version: &'static str,
    pub gpu: String,
    pub driver: String,
    pub score: f64,
    #[serde(flatten)]
    pub rates: Rates,
    pub seconds_per_phase: f64,
}

/// As fases, na ordem em que rodam.
pub const PHASES: usize = 3;

pub fn phase_name(phase: usize) -> Text {
    match phase {
        0 => t!("Ponto flutuante"),
        1 => t!("Inteiros"),
        _ => t!("Cópia de memória"),
    }
}

/// O que `hash.comp` calcula para uma invocação. A CPU refaz uma amostra para conferir a GPU.
pub fn expected_hash(index: u32, seed: u32, rounds: u32) -> u32 {
    (0..4).fold(0, |hash, lane| {
        let start = index.wrapping_mul(4).wrapping_add(lane) ^ seed;
        hash ^ (0..rounds).fold(start, |mut x, _| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_scores_a_thousand() {
        assert!((REFERENCE.score() - 1000.0).abs() < 1e-6);
        let double = Rates {
            gflops: REFERENCE.gflops * 2.0,
            giops: REFERENCE.giops * 2.0,
            copy_gbs: REFERENCE.copy_gbs * 2.0,
        };
        assert!((double.score() - 2000.0).abs() < 1e-6);
    }

    #[test]
    fn hash_depends_on_everything() {
        let base = expected_hash(7, 1, 64);
        assert_eq!(base, expected_hash(7, 1, 64));
        assert!(
            base != expected_hash(8, 1, 64)
                && base != expected_hash(7, 100, 64)
                && base != expected_hash(7, 1, 65)
        );
    }
}
