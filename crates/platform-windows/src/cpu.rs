//! Processador: topologia do Windows, registro, CPUID e contadores de desempenho.

use std::{collections::BTreeMap, ptr::null_mut, time::Instant};

use bira_core::{
    CollectError, Metric, Result,
    cpu::{CoreLive, CpuInfo, CpuLive, instruction_sets, x86_level},
    cpu_names, smbios, t,
};
use bira_hardware_hal::CpuProvider;
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, FILETIME, GetLastError},
    System::{
        Power::{CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation},
        SystemInformation::{GetLogicalProcessorInformationEx, RelationAll},
        Threading::GetSystemTimes,
    },
};

use crate::{
    board::raw_table,
    cpuid,
    parse::{Topology, busy_percent, parse_instance, parse_microcode},
    pdh::{Counter, Query},
    win::{self, last_error},
};

const KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

fn topology() -> Result<Topology> {
    const NAME: &str = "GetLogicalProcessorInformationEx";
    let mut size = 0;
    // SAFETY: com tamanho zero a função só informa quanto precisa.
    let ok = unsafe { GetLogicalProcessorInformationEx(RelationAll, null_mut(), &mut size) };
    // SAFETY: lê o erro da chamada anterior.
    if ok != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return Err(last_error(NAME));
    }
    // Alocado em u64 para respeitar o alinhamento dos registros.
    let mut data = vec![0_u64; (size as usize).div_ceil(8)];
    // SAFETY: o buffer tem pelo menos `size` bytes.
    if unsafe { GetLogicalProcessorInformationEx(RelationAll, data.as_mut_ptr().cast(), &mut size) } == 0 {
        return Err(last_error(NAME));
    }
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).take(size as usize).collect();
    let topology = Topology::parse(&bytes);
    if topology.cpus.is_empty() {
        return Err(CollectError::parse(NAME, t!("nenhum processador listado")));
    }
    Ok(topology)
}

/// Clock nominal de cada CPU. Só cobre o grupo de processadores da thread, até 64 CPUs.
fn nominal_clocks(topology: &Topology) -> BTreeMap<usize, f64> {
    let empty = PROCESSOR_POWER_INFORMATION::default();
    let mut list = vec![empty; topology.cpus.len()];
    let size = size_of_val(list.as_slice()) as u32;
    // SAFETY: o buffer tem uma estrutura por CPU lógica, como a função exige.
    let status = unsafe {
        CallNtPowerInformation(ProcessorInformation, std::ptr::null(), 0, list.as_mut_ptr().cast(), size)
    };
    if status != 0 {
        return BTreeMap::new();
    }
    list.iter()
        .filter(|p| p.MaxMhz > 0)
        .filter_map(|p| Some((topology.index(0, p.Number as usize)?, f64::from(p.MaxMhz))))
        .collect()
}

fn system_times() -> Result<(u64, u64, u64)> {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    // SAFETY: os três ponteiros são de variáveis locais.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return Err(last_error("GetSystemTimes"));
    }
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Ok((ticks(idle), ticks(kernel), ticks(user)))
}

struct Counters {
    query: Query,
    time: Counter,
    performance: Counter,
}

impl Counters {
    fn open() -> Result<Self> {
        let query = Query::open()?;
        let time = query.add(r"\Processor Information(*)\% Processor Time")?;
        let performance = query.add(r"\Processor Information(*)\% Processor Performance")?;
        // Primeira amostra das taxas; a próxima já tem valor.
        query.collect()?;
        Ok(Self { query, time, performance })
    }
}

#[derive(Default)]
pub struct WindowsCpu {
    topology: Topology,
    nominal: BTreeMap<usize, f64>,
    bus_mhz: Metric<f64>,
    counters: Option<Result<Counters>>,
    previous: Option<(u64, u64, u64)>,
}

impl WindowsCpu {
    /// Uso e desempenho, em % do clock nominal, de cada CPU.
    fn per_cpu(&mut self) -> Result<[BTreeMap<usize, f64>; 2]> {
        let counters = match self.counters.get_or_insert_with(Counters::open) {
            Ok(c) => c,
            Err(e) => return Err(e.clone()),
        };
        counters.query.collect()?;
        let read = |counter| -> Result<BTreeMap<usize, f64>> {
            let values = counters.query.values(counter)?;
            Ok(values
                .iter()
                .filter_map(|(name, value)| {
                    let (group, number) = parse_instance(name)?;
                    Some((self.topology.index(group, number)?, *value))
                })
                .collect())
        };
        Ok([read(counters.time)?, read(counters.performance)?])
    }
}

impl CpuProvider for WindowsCpu {
    fn info(&mut self) -> Result<CpuInfo> {
        self.topology = topology()?;
        self.nominal = nominal_clocks(&self.topology);
        // Abrir os contadores pode demorar; aqui não atrasa o primeiro ciclo.
        self.counters = Some(Counters::open());
        self.previous = system_times().ok();

        let id = cpuid::read(&self.topology);
        let arm = cfg!(target_arch = "aarch64");
        let vendor = win::registry_text(KEY, "VendorIdentifier").unwrap_or_else(|_| "N/A".into());
        let names = id
            .family
            .zip(id.model)
            .zip(id.stepping)
            .and_then(|((family, model), stepping)| cpu_names::lookup(&vendor, family, model, stepping));
        let not_here = t!("não se aplica a esta arquitetura");
        let unknown = if arm {
            t!("o Windows não informa o codinome do chip")
        } else {
            t!("este family/model não está na tabela de codinomes do Bira PC Monitor")
        };
        let needs_driver = t!("fica em registradores MSR, que no Windows só um driver de kernel pode ler");
        // O Hyper-V, que a segurança do Windows costuma ligar, zera a folha 0x16. Resta o firmware.
        let firmware = raw_table().and_then(|t| smbios::processor_clocks(&t)).unwrap_or_default();
        let nominal = |cpuid: Option<f64>, firmware: Option<u16>, missing| match (cpuid, firmware) {
            (Some(mhz), _) => {
                Metric::noted(mhz, t!("valor nominal informado pelo CPUID 0x16, não uma medição"))
            }
            (None, Some(mhz)) => Metric::noted(
                f64::from(mhz),
                t!("valor nominal informado pelo firmware no SMBIOS, não uma medição"),
            ),
            (None, None) => Metric::na(missing),
        };
        self.bus_mhz = nominal(id.bus_mhz, firmware.bus, t!("nem o CPUID 0x16 nem o SMBIOS informam o bus"));

        Ok(CpuInfo {
            name: win::registry_text(KEY, "ProcessorNameString").unwrap_or_else(|_| "N/A".into()),
            vendor,
            architecture: std::env::consts::ARCH.to_owned(),
            codename: Metric::from_option(names.map(|n| n.0.to_owned()), &unknown),
            lithography: Metric::from_option(names.map(|n| n.1.to_owned()), unknown),
            family: Metric::from_option(id.family, &not_here),
            model: Metric::from_option(id.model, &not_here),
            stepping: Metric::from_option(id.stepping, &not_here),
            microcode: match win::registry_binary(KEY, "Update Revision") {
                Ok(raw) => Metric::from_option(
                    parse_microcode(&raw),
                    t!("o Windows não informa a revisão do microcode"),
                ),
                Err(_) => Metric::na(t!("o Windows não informa a revisão do microcode")),
            },
            sockets: self.topology.sockets.max(1),
            cores: self.topology.cores,
            threads: self.topology.cpus.len(),
            tdp_w: Metric::na(&needs_driver),
            power_limit_long_w: Metric::na(&needs_driver),
            power_limit_short_w: Metric::na(&needs_driver),
            base_mhz: match self.nominal.values().copied().reduce(f64::max) {
                Some(mhz) => Metric::noted(mhz, t!("clock nominal informado pelo Windows")),
                None => Metric::na(t!("o Windows não informou o clock nominal")),
            },
            min_mhz: Metric::na(t!("o Windows não informa o clock mínimo")),
            max_mhz: nominal(
                id.max_mhz,
                firmware.max,
                t!("nem o CPUID 0x16 nem o SMBIOS informam o clock máximo"),
            ),
            bus_mhz: self.bus_mhz.clone(),
            uncore_min_mhz: Metric::na(&needs_driver),
            uncore_max_mhz: Metric::na(&needs_driver),
            // O encaixe e a tensão vêm do SMBIOS, em `CpuInfo::add_smbios`.
            package: Metric::default(),
            firmware_volts: Metric::default(),
            scaling_driver: Metric::na(t!("o Windows não informa o driver de clock")),
            x86_level: Metric::from_option(x86_level(&id.flags).map(|l| format!("x86-64-v{l}")), not_here),
            instructions: instruction_sets(&id.flags),
            caches: self.topology.caches.clone(),
            topology: self.topology.cpus.clone(),
        })
    }

    fn sample(&mut self, _now: Instant) -> Result<CpuLive> {
        let times = system_times()?;
        let load = self.previous.replace(times).and_then(|before| busy_percent(before, times));
        let waiting = t!("aguardando a segunda amostra para calcular o uso");

        let per_cpu = self.per_cpu();
        let value = |which: usize, cpu: usize| -> Metric<f64> {
            match &per_cpu {
                Ok(maps) => Metric::from_option(maps[which].get(&cpu).copied(), &waiting),
                Err(e) => Metric::na(e),
            }
        };
        let cores: Vec<CoreLive> = self
            .topology
            .cpus
            .iter()
            .map(|c| CoreLive {
                cpu: c.cpu,
                load_percent: value(0, c.cpu).map(|v| v.clamp(0.0, 100.0)),
                mhz: match (value(1, c.cpu), self.nominal.get(&c.cpu)) {
                    (Metric { value: Some(percent), .. }, Some(nominal)) => Metric::noted(
                        percent * nominal / 100.0,
                        t!("média do intervalo: clock nominal × % de desempenho medido pelo Windows"),
                    ),
                    (Metric { value: Some(_), .. }, None) => {
                        Metric::na(t!("o Windows não informou o clock nominal"))
                    }
                    (missing, _) => missing,
                },
            })
            .collect();

        let fastest = cores.iter().filter_map(|c| c.mhz.value).reduce(f64::max);
        Ok(CpuLive {
            load_percent: Metric::from_option(load, waiting),
            fastest_mhz: Metric::from_option(fastest, t!("nenhum core informa o clock atual")),
            multiplier: match (fastest, self.bus_mhz.value) {
                (Some(mhz), Some(bus)) => Metric::noted(mhz / bus, t!("clock atual ÷ bus nominal")),
                (None, _) => Metric::na(t!("nenhum core informa o clock atual")),
                (_, None) => Metric::na(t!("depende do bus, que esta CPU não informa")),
            },
            governor: match win::power_plan() {
                Ok(plan) => Metric::noted(plan, t!("plano de energia ativo do Windows")),
                Err(e) => Metric::na(e),
            },
            energy_preference: Metric::na(t!("ajuste do Linux; no Windows vale o plano de energia")),
            cores,
        })
    }
}
