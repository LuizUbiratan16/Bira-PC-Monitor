//! Monta em um diretório temporário um `/proc` e `/sys` de uma máquina completa: CPU, memória,
//! SMBIOS, SPD, placa-mãe, três GPUs (Intel, AMD e NVIDIA), sensores e RAPL.
//!
//! A árvore é criada por código porque os nomes têm `:` e links simbólicos, que o Git não leva
//! para o Windows. Nada aqui veio com número de série.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

const CPUINFO: &str = include_str!("../fixtures/cpuinfo-tigerlake.txt");
const MEMINFO: &str = include_str!("../fixtures/meminfo.txt");
const FDINFO: &str = include_str!("../fixtures/fdinfo-i915.txt");
const RESOURCE: &str = include_str!("../fixtures/resource-tgl-igpu.txt");
const SPD: &[u8] = include_bytes!("../../../core/tests/fixtures/spd-ddr4-sodimm.bin");

const PCI_IDS: &str = "1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t73bf  Navi 21 [Radeon RX 6900 XT]
10de  NVIDIA Corporation
\t2504  GA106 [GeForce RTX 3060]
8086  Intel Corporation
\t9a14  11th Gen Core Processor Host Bridge
\t9a78  Tiger Lake-LP GT2 [UHD Graphics G4]
\ta082  Tiger Lake-LP LPC Controller
";

const NVIDIA_SMI: &str = "#!/bin/sh
echo 'NVIDIA GeForce RTX 3060, 94.06.25.00.5C, 550.54.14, 12288, 1024, 7, 2, 1320, 7300, 2100, 45, [N/A], 38.51, 170.00'
";

struct Tree<'a>(&'a Path);

impl Tree<'_> {
    fn bytes(&self, path: &str, content: &[u8]) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn file(&self, path: &str, content: &str) {
        self.bytes(path, content.as_bytes());
    }

    fn link(&self, path: &str, target: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, path).unwrap();
    }

    fn pci(&self, address: &str, class: &str, vendor: &str, device: &str, driver: Option<&str>) {
        let dir = format!("sys/bus/pci/devices/{address}");
        self.file(&format!("{dir}/class"), class);
        self.file(&format!("{dir}/vendor"), vendor);
        self.file(&format!("{dir}/device"), device);
        if let Some(driver) = driver {
            self.link(&format!("{dir}/driver"), &format!("../../drivers/{driver}"));
        }
    }
}

/// Uma estrutura SMBIOS: bytes fixos seguidos das strings.
fn structure(kind: u8, len: usize, set: &[(usize, &[u8])], strings: &[&str]) -> Vec<u8> {
    let mut body = vec![0u8; len];
    body[0] = kind;
    body[1] = len as u8;
    for (at, bytes) in set {
        body[*at..*at + bytes.len()].copy_from_slice(bytes);
    }
    for s in strings {
        body.extend(s.as_bytes());
        body.push(0);
    }
    if strings.is_empty() {
        body.push(0);
    }
    body.push(0);
    body
}

fn smbios() -> Vec<u8> {
    let module = |locator: &str, size: u16| {
        structure(
            17,
            0x28,
            &[
                (0x0C, &size.to_le_bytes()),
                (0x0E, &[0x0D]),
                (0x10, &[1]),
                (0x12, &[0x1A]),
                (0x15, &3200u16.to_le_bytes()),
                (0x17, &[2]),
                (0x1A, &[3]),
                (0x1B, &[1]),
                (0x20, &2667u16.to_le_bytes()),
                (0x26, &1200u16.to_le_bytes()),
            ],
            &[locator, "ADATA", "AD4S320038G22-BHYD"],
        )
    };
    let array = [(5, &[3u8][..]), (6, &[3]), (7, &(64u32 << 20).to_le_bytes()), (0x0D, &[2, 0])];
    let mut table = structure(16, 0x17, &array, &[]);
    table.extend(module("Controller0-ChannelA-DIMM0", 8192));
    table.extend(module("Controller1-ChannelA-DIMM0", 0));
    table.extend(structure(127, 4, &[], &[]));
    table
}

fn cpus(t: &Tree) {
    t.file("proc/cpuinfo", CPUINFO);
    t.file("proc/meminfo", MEMINFO);
    t.file("proc/sys/kernel/osrelease", "6.12.1-fixture\n");
    let mut stat = "cpu  400 0 200 3200 100 0 0 0\n".to_owned();
    for cpu in 0..4 {
        stat += &format!("cpu{cpu} 100 0 50 800 25 0 0 0\n");
        let dir = format!("sys/devices/system/cpu/cpu{cpu}");
        t.file(&format!("{dir}/topology/core_id"), &format!("{}\n", cpu / 2));
        t.file(&format!("{dir}/topology/physical_package_id"), "0\n");
        let siblings = format!("{},{}\n", cpu % 2, cpu % 2 + 2);
        let caches = [
            ("Data", "1", "48K", "12", "64", siblings.clone()),
            ("Instruction", "1", "32K", "8", "64", siblings.clone()),
            ("Unified", "2", "1280K", "20", "1024", siblings),
            ("Unified", "3", "6M", "12", "8192", "0-3\n".into()),
        ];
        for (i, (kind, level, size, ways, sets, shared)) in caches.into_iter().enumerate() {
            let index = format!("{dir}/cache/index{i}");
            t.file(&format!("{index}/type"), kind);
            t.file(&format!("{index}/level"), level);
            t.file(&format!("{index}/size"), size);
            t.file(&format!("{index}/ways_of_associativity"), ways);
            t.file(&format!("{index}/number_of_sets"), sets);
            t.file(&format!("{index}/coherency_line_size"), "64");
            t.file(&format!("{index}/shared_cpu_list"), &shared);
        }
        let freq = format!("{dir}/cpufreq");
        // A última CPU não tem clock no cpufreq e cai no /proc/cpuinfo.
        if cpu < 3 {
            t.file(&format!("{freq}/scaling_cur_freq"), &format!("{}\n", 1_200_000 + cpu * 100_000));
        }
        for (file, value) in [
            ("base_frequency", "3000000"),
            ("cpuinfo_min_freq", "400000"),
            ("cpuinfo_max_freq", "4100000"),
            ("scaling_driver", "intel_pstate"),
            ("scaling_governor", "powersave"),
            ("energy_performance_preference", "balance_performance"),
        ] {
            t.file(&format!("{freq}/{file}"), value);
        }
    }
    t.file("proc/stat", &stat);
}

fn board(t: &Tree) {
    for (field, value) in [
        ("sys_vendor", "HP"),
        ("product_name", "HP 250 G8 Notebook PC"),
        ("board_vendor", "HP"),
        ("board_name", "881D"),
        ("board_version", "50.34"),
        ("bios_vendor", "Insyde"),
        ("bios_version", "F.63"),
        ("bios_date", "08/24/2023"),
        ("bios_release", "15.63"),
        ("ec_firmware_release", "To be filled by O.E.M."),
        ("chassis_type", "10"),
    ] {
        t.file(&format!("sys/class/dmi/id/{field}"), value);
    }
    t.bytes("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", &[6, 0, 0, 0, 1]);
    t.bytes("sys/firmware/dmi/tables/DMI", &smbios());
    t.file("sys/bus/i2c/devices/0-0050/name", "ee1004");
    t.bytes("sys/bus/i2c/devices/0-0050/eeprom", SPD);
}

fn gpus(t: &Tree) {
    t.file("usr/share/hwdata/pci.ids", PCI_IDS);
    t.pci("0000:00:00.0", "0x060000", "0x8086", "0x9a14", None);
    t.pci("0000:00:1f.0", "0x060100", "0x8086", "0xa082", None);

    let intel = "sys/bus/pci/devices/0000:00:02.0";
    t.pci("0000:00:02.0", "0x030000", "0x8086", "0x9a78", Some("i915"));
    t.file(&format!("{intel}/revision"), "0x01");
    t.file(&format!("{intel}/subsystem_vendor"), "0x103c");
    t.file(&format!("{intel}/subsystem_device"), "0x881d");
    t.file(&format!("{intel}/resource"), RESOURCE);
    t.file(&format!("{intel}/drm/card0/gt_RP0_freq_mhz"), "1250");
    t.file(&format!("{intel}/drm/card0/gt_act_freq_mhz"), "0");
    t.link("proc/1234/fd/3", "/dev/dri/renderD128");
    t.file("proc/1234/fdinfo/3", FDINFO);

    let amd = "sys/bus/pci/devices/0000:03:00.0";
    t.pci("0000:03:00.0", "0x030000", "0x1002", "0x73bf", Some("amdgpu"));
    for (file, value) in [
        ("vbios_version", "113-D4120100-100"),
        ("mem_info_vram_total", "17163091968"),
        ("mem_info_vram_used", "1073741824"),
        ("mem_info_gtt_used", "268435456"),
        ("gpu_busy_percent", "37"),
        ("pp_dpm_sclk", "0: 500Mhz *\n1: 2575Mhz\n"),
        ("pp_dpm_mclk", "0: 96Mhz *\n1: 1000Mhz\n"),
        ("current_link_speed", "16.0 GT/s PCIe"),
        ("current_link_width", "16"),
        ("max_link_speed", "16.0 GT/s PCIe"),
        ("max_link_width", "16"),
        ("drm/card1/dev", "226:1"),
    ] {
        t.file(&format!("{amd}/{file}"), value);
    }
    for (file, value) in [
        ("name", "amdgpu"),
        ("temp1_input", "52000"),
        ("temp1_label", "edge"),
        ("temp2_input", "61000"),
        ("temp2_label", "junction"),
        ("temp3_input", "58000"),
        ("temp3_label", "mem"),
        ("fan1_input", "900"),
        ("pwm1", "64"),
        ("power1_average", "35000000"),
        ("power1_cap", "255000000"),
        ("freq1_input", "500000000"),
        ("freq1_label", "sclk"),
    ] {
        t.file(&format!("{amd}/hwmon/hwmon3/{file}"), value);
    }

    t.pci("0000:04:00.0", "0x030000", "0x10de", "0x2504", Some("nvidia"));
    t.file("sys/module/nvidia/version", "550.54.14");
    t.file("usr/bin/nvidia-smi", NVIDIA_SMI);
    fs::set_permissions(t.0.join("usr/bin/nvidia-smi"), fs::Permissions::from_mode(0o755)).unwrap();

    t.file("usr/lib/libcuda.so.1", "");
    t.file("dev/kfd", "");
    t.file("etc/OpenCL/vendors/intel.icd", "");
}

fn sensors(t: &Tree) {
    for (path, value) in [
        ("hwmon0/name", "coretemp"),
        ("hwmon0/temp1_input", "58000"),
        ("hwmon0/temp1_label", "Package id 0"),
        ("hwmon1/name", "nvme"),
        ("hwmon1/temp1_input", "48850"),
        ("hwmon1/temp1_label", "Composite"),
        ("hwmon2/name", "BAT1"),
        ("hwmon2/in0_input", "12688"),
    ] {
        t.file(&format!("sys/class/hwmon/{path}"), value);
    }
    t.link("sys/class/hwmon/hwmon1/device", "../../nvme0");
    for (dir, name) in [("intel-rapl:0", "package-0"), ("intel-rapl:0:0", "core")] {
        let dir = format!("sys/class/powercap/{dir}");
        t.file(&format!("{dir}/name"), name);
        t.file(&format!("{dir}/energy_uj"), "123456789");
        t.file(&format!("{dir}/max_energy_range_uj"), "262143328850");
    }
    let dir = "sys/class/powercap/intel-rapl:0";
    for (i, (name, max, limit)) in
        [("long_term", "28000000", "17000000"), ("short_term", "0", "35000000")].iter().enumerate()
    {
        t.file(&format!("{dir}/constraint_{i}_name"), name);
        t.file(&format!("{dir}/constraint_{i}_max_power_uw"), max);
        t.file(&format!("{dir}/constraint_{i}_power_limit_uw"), limit);
    }
}

pub fn build(root: &Path) {
    let tree = Tree(root);
    cpus(&tree);
    board(&tree);
    gpus(&tree);
    sensors(&tree);
}
