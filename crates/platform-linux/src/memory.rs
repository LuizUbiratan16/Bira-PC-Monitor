//! Memória: `/proc/meminfo` e a EEPROM SPD.

use std::time::Instant;

use bira_core::{Metric, Result, memory::MemoryLive, spd::SpdReport};
use bira_hardware_hal::MemoryProvider;

use crate::{
    SysRoot,
    parse::{live_from, parse_meminfo},
    spd,
    sysfs::read,
};

pub struct LinuxMemory {
    pub root: SysRoot,
}

impl MemoryProvider for LinuxMemory {
    fn usable_mib(&mut self) -> Metric<u64> {
        read(&self.root.path("/proc/meminfo"))
            .and_then(|t| parse_meminfo(&t).map(|m| m["MemTotal"] / 1024))
            .into()
    }

    fn sample(&mut self, _now: Instant) -> Result<MemoryLive> {
        let text = read(&self.root.path("/proc/meminfo"))?;
        Ok(live_from(&parse_meminfo(&text)?))
    }

    fn spd(&mut self) -> SpdReport {
        spd::read_all(&self.root)
    }
}
