//! Transforma os providers em [`Collector`]s e gera as leituras com ids fixos.

use std::time::Instant;

use bira_core::{
    Collector, Live, Metric, Result,
    gpu::GpuLive,
    i18n::Text,
    sensors::{Kind, Reading},
    t,
};

use crate::{CpuProvider, GpuProbe, MemoryProvider, SensorProvider};

pub struct Cpu(pub Box<dyn CpuProvider>);

impl Collector for Cpu {
    fn name(&self) -> Text {
        Text::raw("CPU")
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        let cpu = self.0.sample(now)?;
        let mut push = |id: String, label: Text, kind, value: &Metric<f64>| {
            out.readings.push(Reading::new(id, Text::raw("CPU"), label, kind, value.clone()));
        };
        push("cpu.load".into(), t!("Uso total"), Kind::Load, &cpu.load_percent);
        for core in &cpu.cores {
            let n = core.cpu;
            push(format!("cpu.{n}.load"), t!("Uso CPU {0}", n), Kind::Load, &core.load_percent);
            push(format!("cpu.{n}.clock"), t!("Clock CPU {0}", n), Kind::Clock, &core.mhz);
        }
        out.cpu = cpu;
        Ok(())
    }
}

pub struct Memory(pub Box<dyn MemoryProvider>);

impl Collector for Memory {
    fn name(&self) -> Text {
        t!("Memória")
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        out.memory = self.0.sample(now)?;
        out.readings.push(Reading::new(
            "mem.used",
            t!("Memória"),
            t!("Uso da RAM"),
            Kind::Load,
            out.memory.used_percent.clone(),
        ));
        Ok(())
    }
}

pub struct Gpu(pub Vec<Box<dyn GpuProbe>>);

impl Collector for Gpu {
    fn name(&self) -> Text {
        Text::raw("GPU")
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        for (i, probe) in self.0.iter_mut().enumerate() {
            let mut live = GpuLive::default();
            probe.sample(now, &mut live);
            let group = Text::raw(format!("GPU {i}"));
            let mut push = |id: &str, label: Text, kind, value: &Metric<f64>| {
                out.readings.push(Reading::new(format!("gpu.{i}.{id}"), &group, label, kind, value.clone()));
            };
            push("load", t!("Uso"), Kind::Load, &live.load_percent);
            push("core", t!("Clock do núcleo"), Kind::Clock, &live.core_mhz);
            push("memory", t!("Clock da memória"), Kind::Clock, &live.memory_mhz);
            if !probe.sensors_listed_elsewhere() {
                push("temp", t!("Temperatura"), Kind::Temperature, &live.temperature_c);
                push("fan", t!("Ventoinha"), Kind::FanDuty, &live.fan_percent);
                push("power", t!("Potência"), Kind::Power, &live.power_w);
            }
            out.gpus.push(live);
        }
        Ok(())
    }
}

pub struct Sensors(pub Box<dyn SensorProvider>);

impl Collector for Sensors {
    fn name(&self) -> Text {
        self.0.name()
    }

    fn collect(&mut self, now: Instant, out: &mut Live) -> Result<()> {
        self.0.sample(now, &mut out.readings)
    }
}
