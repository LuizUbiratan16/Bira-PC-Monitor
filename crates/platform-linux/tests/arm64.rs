//! Identificação em Linux ARM64, sobre fixtures no formato do kernel. Nenhum hardware ARM foi usado
//! para gravá-las: isto é "testado", não "validado".

#![cfg(target_os = "linux")]

use std::{fs, path::Path, time::Duration};

use bira_core::{Snapshot, collect_once};
use bira_platform_linux::SysRoot;

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn collect(cpuinfo: &str, cpus: usize, extra: &[(&str, &str)]) -> Snapshot {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(root, "proc/cpuinfo", cpuinfo);
    write(root, "proc/meminfo", include_str!("fixtures/meminfo.txt"));
    let mut stat = "cpu  1 0 1 8 0 0 0 0\n".to_owned();
    for cpu in 0..cpus {
        stat += &format!("cpu{cpu} 1 0 1 8 0 0 0 0\n");
        let dir = format!("sys/devices/system/cpu/cpu{cpu}");
        write(root, &format!("{dir}/topology/core_id"), &cpu.to_string());
        // Sem ACPI, o kernel informa o pacote como -1.
        write(root, &format!("{dir}/topology/physical_package_id"), "-1");
        write(root, &format!("{dir}/cpufreq/scaling_cur_freq"), "1500000");
        write(root, &format!("{dir}/cpufreq/cpuinfo_max_freq"), "2400000");
    }
    write(root, "proc/stat", &stat);
    for (path, content) in extra {
        write(root, path, content);
    }
    collect_once(SysRoot::isolated(root), 2, Duration::from_millis(1)).unwrap()
}

#[test]
fn single_core_type_with_a_device_tree_board() {
    let s = collect(
        include_str!("fixtures/cpuinfo-arm64-cortex-a76.txt"),
        4,
        &[("sys/firmware/devicetree/base/model", "Raspberry Pi 5 Model B Rev 1.0\0")],
    );
    let cpu = &s.info.cpu;
    assert_eq!((cpu.name.as_str(), cpu.vendor.as_str()), ("Cortex-A76", "ARM"));
    assert_eq!((cpu.sockets, cpu.cores, cpu.threads), (1, 4, 4));
    assert!(cpu.instructions.iter().any(|i| i == "NEON"));
    assert!(cpu.instructions.iter().any(|i| i == "LSE"));
    // Sem valor não é zero: cada campo diz por que não há.
    for metric in [&cpu.family, &cpu.model, &cpu.stepping] {
        assert!(metric.value.is_none());
        assert!(metric.note.as_ref().unwrap().to_string().contains("arquitetura"));
    }
    assert!(cpu.bus_mhz.value.is_none() && cpu.tdp_w.value.is_none() && cpu.base_mhz.value.is_none());
    assert!(cpu.codename.note.as_ref().unwrap().to_string().contains("ARM"));
    assert_eq!(cpu.max_mhz.value, Some(2400.0));
    assert_eq!(s.cpu.fastest_mhz.value, Some(1500.0));
    assert_eq!(s.info.board.system_name.value.as_deref(), Some("Raspberry Pi 5 Model B Rev 1.0"));
    assert!(s.info.board.vendor.value.is_none());
    assert!(s.info.gpus.is_empty());
}

#[test]
fn big_little_lists_each_core_type() {
    let s = collect(include_str!("fixtures/cpuinfo-arm64-biglittle.txt"), 8, &[]);
    assert_eq!(s.info.cpu.name, "4 × Cortex-A55 + 4 × Cortex-A76");
    assert!(s.info.board.system_name.value.is_none());
}

#[test]
fn unknown_parts_and_bare_cpuinfo_are_not_blank() {
    let unknown = "processor : 0\nCPU implementer : 0x99\nCPU part : 0x123\n";
    let cpu = collect(unknown, 1, &[]).info.cpu.clone();
    assert_eq!((cpu.name.as_str(), cpu.vendor.as_str()), ("ARM 0x99/0x123", "0x99"));

    let cpu = collect("processor : 0\n", 1, &[]).info.cpu.clone();
    assert_eq!((cpu.name.as_str(), cpu.vendor.as_str()), ("N/A", "N/A"));
}

#[cfg(not(target_arch = "aarch64"))]
#[test]
fn intel_hybrid_cores_and_shared_caches() {
    use bira_core::cpu::CoreKind::{Efficiency, LowPower, Performance};
    // Um P-core, um E-core na mesma L3 e um LP-E fora dela.
    let shared = [("cpu0", "0-1"), ("cpu1", "0-1")];
    let files: Vec<(String, &str)> = shared
        .iter()
        .flat_map(|(cpu, list)| {
            let dir = format!("sys/devices/system/cpu/{cpu}/cache/index3");
            [("level", "3"), ("type", "Unified"), ("size", "12288K"), ("shared_cpu_list", *list)]
                .map(|(file, value)| (format!("{dir}/{file}"), value))
        })
        .chain([("sys/devices/cpu_atom/cpus".to_owned(), "1-2")])
        .collect();
    let extra: Vec<(&str, &str)> = files.iter().map(|(path, value)| (path.as_str(), *value)).collect();
    let cpu = collect(include_str!("fixtures/cpuinfo-tigerlake.txt"), 3, &extra).info.cpu.clone();
    let kinds: Vec<_> = cpu.topology.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [Some(Performance), Some(Efficiency), Some(LowPower)]);
    assert_eq!((cpu.caches.len(), cpu.caches[0].groups.clone()), (1, vec![vec![0, 1]]));
}
