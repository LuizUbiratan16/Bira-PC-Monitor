//! Leituras de sensores e as estatísticas acumuladas sobre elas.

use std::collections::{HashMap, VecDeque};

use serde::Serialize;

use crate::{
    Metric,
    i18n::{Text, number},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Kind {
    Temperature,
    Power,
    Voltage,
    Current,
    Fan,
    FanDuty,
    Clock,
    Load,
}

impl Kind {
    pub fn unit(self) -> &'static str {
        match self {
            Self::Temperature => "°C",
            Self::Power => "W",
            Self::Voltage => "V",
            Self::Current => "A",
            Self::Fan => "RPM",
            Self::FanDuty | Self::Load => "%",
            Self::Clock => "MHz",
        }
    }

    pub fn decimals(self) -> usize {
        match self {
            Self::Voltage | Self::Current => 3,
            Self::Power => 2,
            Self::Temperature | Self::Load => 1,
            Self::Fan | Self::FanDuty | Self::Clock => 0,
        }
    }

    pub fn format(self, value: f64) -> String {
        format!("{} {}", number(value, self.decimals()), self.unit())
    }
}

/// Uma leitura deste ciclo. `id` é estável entre ciclos.
#[derive(Debug, Clone)]
pub struct Reading {
    pub id: String,
    pub group: Text,
    pub label: Text,
    pub kind: Kind,
    pub value: Metric<f64>,
}

impl Reading {
    pub fn new(
        id: impl Into<String>,
        group: impl Into<Text>,
        label: impl Into<Text>,
        kind: Kind,
        value: Metric<f64>,
    ) -> Self {
        Self { id: id.into(), group: group.into(), label: label.into(), kind, value }
    }
}

/// Leitura com estatísticas desde o início (ou desde o último "zerar").
#[derive(Debug, Clone, Serialize)]
pub struct SensorRow {
    pub id: String,
    pub group: Text,
    pub label: Text,
    pub kind: Kind,
    pub unit: &'static str,
    pub current: Metric<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub average: Option<f64>,
    #[serde(skip)]
    pub history: Vec<f32>,
}

pub const HISTORY_LEN: usize = 120;

#[derive(Default)]
struct Stats {
    min: f64,
    max: f64,
    sum: f64,
    count: u64,
    history: VecDeque<f32>,
}

/// Mantém mínimo, máximo, média e histórico de cada sensor.
#[derive(Default)]
pub struct Tracker {
    stats: HashMap<String, Stats>,
}

impl Tracker {
    pub fn reset(&mut self) {
        self.stats.clear();
    }

    pub fn update(&mut self, readings: Vec<Reading>) -> Vec<SensorRow> {
        readings
            .into_iter()
            .map(|r| {
                if let Some(v) = r.value.value.filter(|v| v.is_finite()) {
                    let s = self.stats.entry(r.id.clone()).or_insert_with(|| Stats {
                        min: v,
                        max: v,
                        ..Stats::default()
                    });
                    s.min = s.min.min(v);
                    s.max = s.max.max(v);
                    s.sum += v;
                    s.count += 1;
                    if s.history.len() == HISTORY_LEN {
                        s.history.pop_front();
                    }
                    s.history.push_back(v as f32);
                }
                let s = self.stats.get(&r.id);
                SensorRow {
                    unit: r.kind.unit(),
                    min: s.map(|s| s.min),
                    max: s.map(|s| s.max),
                    average: s.map(|s| s.sum / s.count as f64),
                    history: s.map(|s| s.history.iter().copied().collect()).unwrap_or_default(),
                    id: r.id,
                    group: r.group,
                    label: r.label,
                    kind: r.kind,
                    current: r.value,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_keeps_extremes_and_survives_gaps() {
        let mut t = Tracker::default();
        let mut push = |v: Metric<f64>| {
            t.update(vec![Reading::new("a", Text::raw("g"), Text::raw("l"), Kind::Temperature, v)]).remove(0)
        };
        push(Metric::ok(50.0));
        push(Metric::ok(70.0));
        let row = push(Metric::na(Text::raw("sumiu")));
        assert_eq!((row.min, row.max, row.average), (Some(50.0), Some(70.0), Some(60.0)));
        assert_eq!(row.current.value, None);
        for i in 0..200 {
            push(Metric::ok(f64::from(i)));
        }
        assert_eq!(push(Metric::ok(1.0)).history.len(), HISTORY_LEN);
    }
}
