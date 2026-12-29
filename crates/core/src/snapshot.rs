use std::{sync::Arc, time::Instant};

use serde::Serialize;

use crate::{
    Metric, Result,
    board::BoardInfo,
    cpu::{CpuInfo, CpuLive},
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    memory::{MemoryInfo, MemoryLive},
    sensors::{Reading, SensorRow},
    spd::SpdReport,
};

/// Coletor periódico. Cada um preenche a sua parte de [`Live`].
///
/// Uma métrica ausente vira [`crate::Metric::na`]; `Err` significa que o coletor inteiro falhou
/// neste ciclo. Um erro ou pânico aqui não afeta os demais coletores.
pub trait Collector: Send {
    fn name(&self) -> Text;
    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()>;
}

/// Dados que mudam a cada ciclo.
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub cpu: CpuLive,
    pub memory: MemoryLive,
    pub gpus: Vec<GpuLive>,
    pub readings: Vec<Reading>,
}

impl Live {
    /// Junta a parte preenchida por um coletor.
    pub(crate) fn merge(&mut self, part: Live) {
        if part.cpu != CpuLive::default() {
            self.cpu = part.cpu;
        }
        if part.memory != MemoryLive::default() {
            self.memory = part.memory;
        }
        self.gpus.extend(part.gpus);
        self.readings.extend(part.readings);
    }

    /// A mesma forma, com todos os valores indisponíveis: um dado antigo não é um dado atual.
    pub(crate) fn unavailable(&self, reason: &Text) -> Live {
        Live {
            cpu: if self.cpu == CpuLive::default() {
                CpuLive::default()
            } else {
                self.cpu.unavailable(reason)
            },
            memory: if self.memory == MemoryLive::default() {
                MemoryLive::default()
            } else {
                MemoryLive::unavailable(reason)
            },
            gpus: self.gpus.iter().map(|_| GpuLive::unavailable(reason)).collect(),
            readings: self
                .readings
                .iter()
                .map(|r| Reading { value: Metric::na(reason), ..r.clone() })
                .collect(),
        }
    }
}

/// Dados que só mudam com outro hardware, ou com uma nova permissão.
#[derive(Debug, Clone, Serialize)]
pub struct StaticInfo {
    pub kernel: String,
    pub cpu: CpuInfo,
    pub board: BoardInfo,
    pub memory: MemoryInfo,
    pub spd: SpdReport,
    pub gpus: Vec<GpuInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub sequence: u64,
    pub taken_at: String,
    /// Tempo gasto na coleta deste ciclo.
    pub collect_ms: f64,
    #[serde(rename = "static")]
    pub info: Arc<StaticInfo>,
    pub cpu: CpuLive,
    pub memory: MemoryLive,
    pub gpus: Vec<GpuLive>,
    pub sensors: Vec<SensorRow>,
    /// Falhas de coletores inteiros neste ciclo.
    pub errors: Vec<Text>,
}

impl Snapshot {
    pub fn sensor(&self, id: &str) -> Option<&SensorRow> {
        self.sensors.iter().find(|s| s.id == id)
    }
}
