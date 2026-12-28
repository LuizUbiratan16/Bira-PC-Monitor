//! Sensores do hwmon (a mesma fonte do `lm-sensors`) e potência do RAPL.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    CollectError, Collector, Live, Metric, Result, SysRoot,
    i18n::{Text, number},
    sysfs::{file_name, link_name, list, read, read_num},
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

/// Um arquivo `*_input` do hwmon.
#[derive(Debug, Clone)]
pub struct Channel {
    pub id: String,
    pub group: Text,
    pub label: Text,
    pub kind: Kind,
    path: PathBuf,
    device: PathBuf,
}

impl Channel {
    pub fn read(&self) -> Metric<f64> {
        // Ler um dispositivo suspenso poderia ligá-lo só para medir.
        if is_suspended(&self.device) {
            return Metric::na(t!("dispositivo suspenso para economizar energia; a leitura o acordaria"));
        }
        Metric::from(read_num::<f64>(&self.path)).map(|raw| raw * scale(self.kind))
    }
}

pub(crate) fn is_suspended(device: &std::path::Path) -> bool {
    read(&device.join("power/runtime_status")).is_ok_and(|s| s == "suspended")
}

/// Fator das unidades do hwmon para as exibidas.
fn scale(kind: Kind) -> f64 {
    match kind {
        Kind::Temperature | Kind::Voltage | Kind::Current => 1e-3,
        Kind::Power | Kind::Clock => 1e-6,
        Kind::FanDuty => 100.0 / 255.0,
        Kind::Fan | Kind::Load => 1.0,
    }
}

fn channel_kind(file: &str) -> Option<(Kind, &str)> {
    if let Some(number) = file.strip_prefix("pwm") {
        return number.chars().all(|c| c.is_ascii_digit()).then_some((Kind::FanDuty, file));
    }
    let (stem, field) = file.split_once('_')?;
    let kind = match stem.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "temp" => Kind::Temperature,
        "fan" => Kind::Fan,
        "in" => Kind::Voltage,
        "curr" => Kind::Current,
        "power" => Kind::Power,
        "freq" => Kind::Clock,
        _ => return None,
    };
    (field == "input" || (kind == Kind::Power && field == "average")).then_some((kind, stem))
}

/// Nome legível dos chips mais comuns.
fn chip_title(name: &str) -> &str {
    match name {
        "coretemp" => "CPU (coretemp)",
        "k10temp" => "CPU (k10temp)",
        "zenpower" => "CPU (zenpower)",
        "acpitz" => "ACPI",
        "amdgpu" => "GPU (amdgpu)",
        "i915" => "GPU (i915)",
        "xe" => "GPU (xe)",
        "nouveau" => "GPU (nouveau)",
        other => other,
    }
}

/// Lista os canais de um diretório `hwmonN`.
pub fn hwmon_channels(dir: &std::path::Path) -> Vec<Channel> {
    let name = read(&dir.join("name")).unwrap_or_else(|_| "hwmon".into());
    let device_link = dir.join("device");
    // Distingue chips iguais, como dois NVMe. O número do hwmon muda entre boots.
    let instance = link_name(&device_link).unwrap_or_else(|| file_name(dir));
    let title = chip_title(&name);
    let group = Text::raw(if ["nvme", "drivetemp", "spd5118", "jc42"].contains(&name.as_str()) {
        format!("{title} ({instance})")
    } else {
        title.to_owned()
    });
    let files = list(dir);
    let mut channels: Vec<Channel> = Vec::new();
    for path in &files {
        let file = file_name(path);
        let Some((kind, stem)) = channel_kind(&file) else { continue };
        let id = format!("hwmon.{name}.{instance}.{stem}");
        // power1_average e power1_input descrevem o mesmo canal.
        if channels.iter().any(|c| c.id == id) {
            continue;
        }
        let label = read(&dir.join(format!("{stem}_label")))
            .ok()
            .filter(|l| !l.is_empty())
            .map(Text::from)
            .unwrap_or_else(|| default_label(kind, stem));
        channels.push(Channel {
            id,
            group: group.clone(),
            label,
            kind,
            path: path.clone(),
            device: device_link.clone(),
        });
    }
    channels
}

fn default_label(kind: Kind, stem: &str) -> Text {
    let number = stem.trim_start_matches(|c: char| !c.is_ascii_digit()).to_owned();
    match kind {
        Kind::Temperature => t!("Temperatura {0}", number),
        Kind::Power => t!("Potência {0}", number),
        Kind::Voltage => t!("Tensão {0}", number),
        Kind::Current => t!("Corrente {0}", number),
        Kind::Fan => t!("Ventoinha {0}", number),
        Kind::FanDuty => Text::raw(format!("PWM {number}")),
        Kind::Clock => t!("Clock {0}", number),
        Kind::Load => t!("Uso {0}", number),
    }
}

pub fn discover_hwmon(root: &SysRoot) -> Vec<Channel> {
    list(&root.path("/sys/class/hwmon")).iter().flat_map(|d| hwmon_channels(d)).collect()
}

/// Canais cuja leitura bloqueia, em geral por passar pelo firmware (WMI ou EC).
///
/// Lidos em uma thread à parte e com menos frequência, para não atrasar o ciclo inteiro.
#[derive(Default)]
struct SlowChannels {
    /// Último valor e quanto a leitura demorou, por id.
    values: HashMap<String, (Metric<f64>, Duration)>,
    started: Option<Instant>,
    pending: Option<Receiver<SlowBatch>>,
}

type SlowBatch = Vec<(String, Metric<f64>, Duration)>;

fn timed_read(channel: &Channel) -> (Metric<f64>, Duration) {
    let start = Instant::now();
    let value = channel.read();
    (value, start.elapsed())
}

impl SlowChannels {
    const THRESHOLD: Duration = Duration::from_millis(20);
    const INTERVAL: Duration = Duration::from_secs(10);

    fn refresh(&mut self, now: Instant, channels: &[Channel]) {
        match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(batch)) => {
                self.values.extend(batch.into_iter().map(|(id, value, took)| (id, (value, took))));
                self.pending = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.pending = None,
            Some(Err(TryRecvError::Empty)) => return,
            None => {}
        }
        if self.started.is_some_and(|t| now.duration_since(t) < Self::INTERVAL) {
            return;
        }
        let slow: Vec<Channel> =
            channels.iter().filter(|c| self.values.contains_key(&c.id)).cloned().collect();
        if slow.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let worker = thread::Builder::new().name("corez-lentos".into()).spawn(move || {
            let batch = slow
                .iter()
                .map(|c| {
                    let (value, took) = timed_read(c);
                    (c.id.clone(), value, took)
                })
                .collect();
            let _ = tx.send(batch);
        });
        if worker.is_ok() {
            self.pending = Some(rx);
            self.started = Some(now);
        }
    }

    fn read(&mut self, now: Instant, channel: &Channel) -> Metric<f64> {
        if let Some((value, took)) = self.values.get(&channel.id) {
            return match value.value {
                Some(v) => Metric::noted(
                    v,
                    t!(
                        "atualizado a cada {0} s, porque o firmware leva {1} ms para responder",
                        Self::INTERVAL.as_secs(),
                        took.as_millis()
                    ),
                ),
                None => value.clone(),
            };
        }
        let (value, took) = timed_read(channel);
        if took >= Self::THRESHOLD {
            self.values.insert(channel.id.clone(), (value.clone(), took));
            self.started.get_or_insert(now);
        }
        value
    }
}

pub struct HwmonCollector {
    root: SysRoot,
    channels: Vec<Channel>,
    discovered: Option<Instant>,
    slow: SlowChannels,
}

impl HwmonCollector {
    /// Intervalo para notar dispositivos conectados ou removidos.
    const REDISCOVER: Duration = Duration::from_secs(10);

    pub fn new(root: SysRoot) -> Self {
        Self { root, channels: Vec::new(), discovered: None, slow: SlowChannels::default() }
    }
}

impl Collector for HwmonCollector {
    fn name(&self) -> Text {
        t!("Sensores (hwmon)")
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        if self.discovered.is_none_or(|t| now.duration_since(t) >= Self::REDISCOVER) {
            self.channels = discover_hwmon(&self.root);
            self.discovered = Some(now);
        }
        if self.channels.is_empty() {
            return Err(CollectError::Unsupported(t!(
                "nenhum sensor em /sys/class/hwmon (comum em máquinas virtuais)"
            )));
        }
        self.slow.refresh(now, &self.channels);
        for c in &self.channels {
            let value = self.slow.read(now, c);
            out.readings.push(Reading::new(c.id.clone(), c.group.clone(), c.label.clone(), c.kind, value));
        }
        Ok(())
    }
}

struct RaplDomain {
    id: String,
    label: Text,
    energy: PathBuf,
    range_uj: u64,
    previous: Option<(Instant, u64)>,
}

/// Potência do processador, derivada do contador de energia.
pub struct RaplCollector {
    domains: Vec<RaplDomain>,
}

impl RaplCollector {
    pub fn new(root: &SysRoot) -> Self {
        let domains = list(&root.path("/sys/class/powercap"))
            .into_iter()
            .filter(|p| file_name(p).starts_with("intel-rapl:"))
            .filter_map(|dir| {
                let name = read(&dir.join("name")).ok()?;
                let label = match name.as_str() {
                    "core" => t!("Cores"),
                    "uncore" => Text::raw("Uncore (iGPU)"),
                    "dram" => Text::raw("DRAM"),
                    "psys" => t!("Plataforma"),
                    other => match other.strip_prefix("package-") {
                        Some(n) => t!("Pacote {0}", n.to_owned()),
                        None => Text::raw(other),
                    },
                };
                Some(RaplDomain {
                    id: format!("rapl.{}", file_name(&dir).trim_start_matches("intel-rapl:")),
                    label,
                    range_uj: read_num(&dir.join("max_energy_range_uj")).unwrap_or(0),
                    energy: dir.join("energy_uj"),
                    previous: None,
                })
            })
            .collect();
        Self { domains }
    }
}

/// Potência média em watts, tratando a volta do contador ao zero.
pub fn energy_to_watts(before_uj: u64, after_uj: u64, range_uj: u64, elapsed: Duration) -> Option<f64> {
    let delta = match after_uj.checked_sub(before_uj) {
        Some(d) => d,
        None => (range_uj.checked_sub(before_uj)?).checked_add(after_uj)?,
    };
    let secs = elapsed.as_secs_f64();
    (secs > 0.0).then(|| delta as f64 / 1e6 / secs)
}

impl Collector for RaplCollector {
    fn name(&self) -> Text {
        t!("Potência (RAPL)")
    }

    fn collect(&mut self, _now: Instant, out: &mut Live) -> Result<()> {
        for d in &mut self.domains {
            let value = match read_num::<u64>(&d.energy) {
                Ok(energy) => {
                    let now = Instant::now();
                    let watts = d.previous.and_then(|(t, before)| {
                        energy_to_watts(before, energy, d.range_uj, now.duration_since(t))
                    });
                    d.previous = Some((now, energy));
                    Metric::from_option(watts, t!("aguardando a segunda amostra do contador de energia"))
                }
                Err(e) if e.is_permission() => Metric::na(t!(
                    "{0}. O kernel restringe este contador por causa do ataque PLATYPUS; o README explica como liberar",
                    &e
                )),
                Err(e) => Metric::na(e),
            };
            out.readings.push(Reading::new(
                d.id.clone(),
                t!("Potência (RAPL)"),
                d.label.clone(),
                Kind::Power,
                value,
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn hwmon_tree() {
        let tmp = tempfile::tempdir().unwrap();
        // Conteúdo lido de um notebook real (coretemp e hp-wmi).
        let files = [
            ("hwmon0/name", "coretemp"),
            ("hwmon0/temp1_input", "58000\n"),
            ("hwmon0/temp1_label", "Package id 0\n"),
            ("hwmon0/temp1_max", "100000\n"),
            ("hwmon1/name", "hp"),
            ("hwmon1/fan1_input", "2100\n"),
            ("hwmon1/pwm1", "128\n"),
            ("hwmon1/pwm1_enable", "2\n"),
            ("hwmon2/name", "amdgpu"),
            ("hwmon2/power1_average", "35000000\n"),
            ("hwmon2/power1_input", "36000000\n"),
            ("hwmon2/freq1_input", "2400000000\n"),
            ("hwmon2/in0_input", "lixo\n"),
        ];
        for (name, content) in files {
            let path = tmp.path().join("sys/class/hwmon").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let channels = discover_hwmon(&SysRoot::new(tmp.path()));
        let read: Vec<_> =
            channels.iter().map(|c| (c.label.to_string(), c.kind, c.read().value.map(f64::round))).collect();
        assert_eq!(
            read.iter().map(|(l, k, v)| (l.as_str(), *k, *v)).collect::<Vec<_>>(),
            [
                ("Package id 0", Kind::Temperature, Some(58.0)),
                ("Ventoinha 1", Kind::Fan, Some(2100.0)),
                ("PWM 1", Kind::FanDuty, Some(50.0)),
                ("Clock 1", Kind::Clock, Some(2400.0)),
                ("Tensão 0", Kind::Voltage, None),
                ("Potência 1", Kind::Power, Some(35.0)),
            ]
        );
    }

    #[test]
    fn slow_channels_leave_the_main_cycle() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("name"), "hp").unwrap();
        std::fs::write(tmp.path().join("fan1_input"), "900").unwrap();
        let channels = hwmon_channels(tmp.path());
        let start = Instant::now();
        let mut slow = SlowChannels::default();
        slow.values.insert(channels[0].id.clone(), (Metric::ok(100.0), Duration::from_millis(200)));
        slow.started = Some(start);

        // Dentro do intervalo, devolve o valor guardado sem reler o arquivo.
        slow.refresh(start, &channels);
        let cached = slow.read(start, &channels[0]);
        assert_eq!(cached.value, Some(100.0));
        assert!(cached.note.unwrap().to_string().contains("200 ms"));

        let later = start + SlowChannels::INTERVAL;
        slow.refresh(later, &channels);
        thread::sleep(Duration::from_millis(200));
        slow.refresh(later, &channels);
        assert_eq!(slow.read(later, &channels[0]).value, Some(900.0));
    }

    #[test]
    fn rapl_wraps_around() {
        let s = Duration::from_secs(2);
        assert_eq!(energy_to_watts(0, 30_000_000, 0, s), Some(15.0));
        assert_eq!(energy_to_watts(90_000_000, 10_000_000, 100_000_000, s), Some(10.0));
        assert_eq!(energy_to_watts(5, 1, 0, s), None);
        assert_eq!(energy_to_watts(0, 1, 0, Duration::ZERO), None);
    }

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
