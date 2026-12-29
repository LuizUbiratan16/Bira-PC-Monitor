//! Camada de abstração de hardware.
//!
//! Cada sistema operacional implementa uma trait por subsistema e as reúne em um [`Backend`], que
//! é a [`Source`] do [`bira_core::Monitor`]. Uma métrica que a plataforma não oferece vira
//! [`bira_core::Metric::na`] com o motivo; nunca zero.
//!
//! Os ids dos sensores de CPU, memória e GPU são gerados aqui, iguais em todas as plataformas,
//! porque a UI os usa para desenhar os gráficos.

mod collectors;

use std::time::Instant;

use bira_core::{
    Collector, Metric, Result, Source, StaticInfo,
    board::BoardInfo,
    cpu::{CpuInfo, CpuLive},
    gpu::{GpuInfo, GpuLive},
    i18n::Text,
    memory::{self, MemoryLive},
    pci::PciDevice,
    sensors::Reading,
    smbios,
    spd::SpdReport,
};

pub trait CpuProvider: Send {
    /// Identificação, lida uma vez, antes da primeira amostra.
    fn info(&mut self) -> Result<CpuInfo>;
    fn sample(&mut self, now: Instant) -> Result<CpuLive>;
}

pub trait MemoryProvider: Send {
    /// RAM que o sistema operacional enxerga.
    fn usable_mib(&mut self) -> Metric<u64>;
    fn sample(&mut self, now: Instant) -> Result<MemoryLive>;
    /// Quem não tem acesso ao SPD devolve um relatório vazio com o motivo em `notes`.
    fn spd(&mut self) -> SpdReport;
}

pub trait FirmwareProvider: Send {
    /// Tabela SMBIOS bruta; quem interpreta é o core.
    fn smbios_table(&mut self) -> Result<Vec<u8>>;
    fn board(&mut self, pci: &[PciDevice]) -> BoardInfo;
}

pub trait PciProvider: Send {
    fn devices(&mut self) -> Result<Vec<PciDevice>>;
}

/// Backend de uma GPU. Sobrescreve apenas o que sabe ler.
pub trait GpuProbe: Send {
    fn name(&self) -> &'static str;
    /// Completa a identificação, uma vez.
    fn describe(&mut self, _info: &mut GpuInfo) {}
    /// Lê as métricas do ciclo.
    fn sample(&mut self, now: Instant, live: &mut GpuLive);
    /// Se temperatura, ventoinha e potência já entram na tabela de sensores por outro provider.
    fn sensors_listed_elsewhere(&self) -> bool {
        false
    }
}

pub trait GpuProvider: Send {
    /// As GPUs encontradas, na ordem em que serão numeradas.
    fn discover(&mut self, pci: &[PciDevice]) -> Vec<(GpuInfo, Box<dyn GpuProbe>)>;
}

/// Sensores que não são de CPU, memória ou GPU, como o hwmon e o RAPL do Linux.
pub trait SensorProvider: Send {
    fn name(&self) -> Text;
    fn sample(&mut self, now: Instant, out: &mut Vec<Reading>) -> Result<()>;
}

/// Tudo o que uma plataforma fornece.
pub struct Backend {
    /// Versão do sistema, como o release do kernel.
    pub system: String,
    pub cpu: Box<dyn CpuProvider>,
    pub memory: Box<dyn MemoryProvider>,
    pub firmware: Box<dyn FirmwareProvider>,
    pub pci: Box<dyn PciProvider>,
    pub gpu: Box<dyn GpuProvider>,
    pub sensors: Vec<Box<dyn SensorProvider>>,
}

impl Source for Backend {
    fn open(mut self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)> {
        let mut cpu = self.cpu.info()?;
        // Sem a lista PCI o restante continua valendo.
        let devices = self.pci.devices().unwrap_or_default();
        let spd = self.memory.spd();
        let table = self.firmware.smbios_table();
        cpu.add_smbios(table.as_deref().map_err(Clone::clone));
        let memory =
            memory::build_info(self.memory.usable_mib(), &spd, table.and_then(|t| smbios::parse(&t)));
        let board = self.firmware.board(&devices);
        let (mut gpus, probes): (Vec<GpuInfo>, Vec<_>) = self.gpu.discover(&devices).into_iter().unzip();

        gpus.iter_mut().for_each(|g| g.complete(&memory));

        let mut collectors: Vec<Box<dyn Collector>> = vec![
            Box::new(collectors::Cpu(self.cpu)),
            Box::new(collectors::Memory(self.memory)),
            Box::new(collectors::Gpu(probes)),
        ];
        for sensor in self.sensors {
            collectors.push(Box::new(collectors::Sensors(sensor)));
        }
        Ok((StaticInfo { kernel: self.system, cpu, board, memory, spd, gpus }, collectors))
    }
}
