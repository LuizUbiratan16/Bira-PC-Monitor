//! Teste de referência do Linux: o JSON coletado de uma máquina montada em fixtures precisa ser
//! idêntico ao gravado antes da refatoração multiplataforma.
//!
//! Para aceitar uma mudança intencional: `UPDATE_GOLDEN=1 cargo test`.

#![cfg(target_os = "linux")]

mod fixture_tree;

use std::{path::Path, time::Duration};

use bira_core::{collect_once, report};
use bira_platform_linux::SysRoot;

#[test]
fn linux_snapshot_matches_the_golden_file() {
    let tmp = tempfile::tempdir().unwrap();
    fixture_tree::build(tmp.path());
    let snapshot = collect_once(SysRoot::isolated(tmp.path()), 2, Duration::from_millis(20)).unwrap();

    let json = report::to_json(&snapshot, &report::Benches::default()).unwrap();
    let mut json: serde_json::Value =
        serde_json::from_str(&json.replace(tmp.path().to_str().unwrap(), "<root>")).unwrap();
    // O que muda entre execuções, versões e máquinas.
    for key in ["taken_at", "collect_ms", "generator"] {
        json.as_object_mut().unwrap().remove(key);
    }
    json["static"]["cpu"].as_object_mut().unwrap().remove("architecture");
    let got = serde_json::to_string_pretty(&json).unwrap() + "\n";

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/linux-snapshot.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let mut want = std::fs::read_to_string(&path).expect("gere com UPDATE_GOLDEN=1");
    let mut got = got;
    // Sem a feature, o motivo da falta do Vulkan é outro; o resto precisa ser igual.
    if !cfg!(feature = "vulkan") {
        (got, want) = (without_vulkan(&got), without_vulkan(&want));
    }
    let differs = got.lines().zip(want.lines()).position(|(a, b)| a != b);
    assert!(
        got == want,
        "o JSON mudou, a partir da linha {}:\n  agora: {}\n  antes: {}",
        differs.map_or(0, |i| i + 1),
        differs.map_or("", |i| got.lines().nth(i).unwrap()),
        differs.map_or("", |i| want.lines().nth(i).unwrap()),
    );
}

fn without_vulkan(json: &str) -> String {
    let mut json: serde_json::Value = serde_json::from_str(json).unwrap();
    for gpu in json["static"]["gpus"].as_array_mut().unwrap() {
        gpu.as_object_mut().unwrap().remove("vulkan");
    }
    serde_json::to_string_pretty(&json).unwrap() + "\n"
}
