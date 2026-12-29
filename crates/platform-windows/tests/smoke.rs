//! Abre o backend na máquina que roda o teste. Exige CPU e memória; o resto pode ser N/A com motivo.
#![cfg(windows)]

use std::time::Duration;

use bira_core::collect_once;
use bira_platform_windows::Host;

#[test]
fn real_machine_answers_without_administrator() {
    let s = collect_once(Host::default(), 3, Duration::from_millis(300)).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);

    let cpu = &s.info.cpu;
    assert_ne!(cpu.name, "N/A");
    assert!(cpu.cores >= 1 && cpu.threads >= cpu.cores);
    assert_eq!(cpu.threads, cpu.topology.len());
    assert_eq!(cpu.threads, s.cpu.cores.len());
    if cfg!(target_arch = "x86_64") {
        assert!(cpu.instructions.iter().any(|i| i == "SSE2"), "{:?}", cpu.instructions);
        assert!(cpu.x86_level.is_available());
    }

    let load = s.cpu.load_percent.value.unwrap();
    assert!((0.0..=100.0).contains(&load), "{load}");
    for core in &s.cpu.cores {
        match core.load_percent.value {
            Some(load) => assert!((0.0..=100.0).contains(&load), "CPU {}: {load}", core.cpu),
            None => assert!(core.load_percent.note.is_some()),
        }
        if let Some(mhz) = core.mhz.value {
            assert!((0.0..10_000.0).contains(&mhz), "CPU {}: {mhz}", core.cpu);
        }
    }

    let memory = &s.memory;
    let (total, used) = (memory.total_mib.value.unwrap(), memory.used_mib.value.unwrap());
    assert!(used > 0.0 && used < total);
    assert_eq!(s.info.memory.usable_mib.value, Some(total as u64));
    assert!(s.sensor("cpu.0.load").is_some() && s.sensor("mem.used").is_some());

    let board = &s.info.board;
    assert!(board.tpm.value.is_some() || board.tpm.note.is_some());
    for device in &board.devices {
        assert!(!device.name.is_empty() && device.id.len() == 9, "{device:?}");
    }

    // A versão completa, com o número da compilação.
    assert!(s.info.kernel.split('.').count() >= 3, "{}", s.info.kernel);
}

/// Sem GPU, como nas máquinas do CI, a lista fica vazia e o teste não confere nada.
#[test]
fn every_gpu_metric_has_a_value_or_a_reason() {
    let s = collect_once(Host::default(), 3, Duration::from_millis(300)).unwrap();
    assert_eq!(s.info.gpus.len(), s.gpus.len());
    for (g, live) in s.info.gpus.iter().zip(&s.gpus) {
        println!("{g:#?}\n{live:#?}");
        assert!(!g.name.is_empty() && g.backend.starts_with("WDDM"));
        for metric in [
            &live.load_percent,
            &live.memory_load_percent,
            &live.vram_used_mib,
            &live.shared_used_mib,
            &live.core_mhz,
            &live.memory_mhz,
            &live.temperature_c,
            &live.hotspot_c,
            &live.memory_temperature_c,
            &live.fan_rpm,
            &live.fan_percent,
            &live.power_w,
        ] {
            assert!(metric.value.is_some() || metric.note.is_some(), "{live:?}");
        }
        if let Some(load) = live.load_percent.value {
            assert!((0.0..=100.0).contains(&load), "{load}");
        }
    }
}
