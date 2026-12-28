mod app;
mod export;
mod screenshots;
mod tabs;
mod widgets;

use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use corez_core::{SysRoot, bench, collect_once, report};
use eframe::egui;

use crate::export::Format;

const HELP: &str = "\
CoreZ: inspeção e telemetria de hardware para Linux

Uso: corez [opções]

Sem opções, abre a interface gráfica.

  --report ARQUIVO     Salva o relatório em ARQUIVO (.json ou .pdf) e sai; use - para
                       imprimir o JSON no terminal
  --bench              Roda o benchmark de CPU (sozinho ou junto com --report)
  --screenshots DIR    Salva uma imagem de cada aba em DIR e sai
  -h, --help           Mostra esta ajuda
  -V, --version        Mostra a versão";

#[derive(Default)]
struct Args {
    report: Option<PathBuf>,
    bench: bool,
    screenshots: Option<PathBuf>,
}

fn parse_args() -> Result<Option<Args>> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("corez {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--bench" => args.bench = true,
            "--report" => {
                let path = PathBuf::from(it.next().context("--report precisa de um arquivo .json ou .pdf")?);
                let known = path.extension().is_some_and(|e| e == "json" || e == "pdf");
                if !known && path.as_os_str() != "-" {
                    bail!("--report precisa de um arquivo .json ou .pdf");
                }
                args.report = Some(path);
            }
            "--screenshots" => {
                args.screenshots = Some(it.next().context("--screenshots precisa de um diretório")?.into());
            }
            other => bail!("opção desconhecida: {other}\n\n{HELP}"),
        }
    }
    Ok(Some(args))
}

fn main() -> Result<()> {
    let Some(args) = parse_args()? else { return Ok(()) };
    if args.report.is_some() || args.bench {
        return headless(&args);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CoreZ")
            .with_app_id("corez")
            .with_inner_size([860.0, 680.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "corez",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(&cc.egui_ctx, args.screenshots)?))),
    )
    .map_err(|e| anyhow::anyhow!("não foi possível abrir a janela: {e}"))
}

fn headless(args: &Args) -> Result<()> {
    let result = if args.bench {
        eprintln!("Benchmark em andamento, cerca de {} s...", 2 * tabs::bench::PHASE.as_secs());
        Some(bench::run(tabs::bench::PHASE, &bench::Control::default())?)
    } else {
        None
    };
    let Some(path) = &args.report else {
        if let Some(r) = result {
            println!("{}", serde_json::to_string_pretty(&r)?);
        }
        return Ok(());
    };
    let snapshot = collect_once(SysRoot::default(), 2, Duration::from_secs(1))?;
    if path.as_os_str() == "-" {
        println!("{}", report::to_json(&snapshot, result.as_ref())?);
        return Ok(());
    }
    let format = if path.extension().is_some_and(|e| e == "pdf") { Format::Pdf } else { Format::Json };
    export::write_new(path, format, &snapshot, result.as_ref())?;
    println!("Relatório salvo em {}", path.display());
    Ok(())
}
