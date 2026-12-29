mod app;
mod chip;
mod export;
mod help;
mod screenshots;
mod settings;
#[cfg(target_os = "linux")]
mod system_theme;
mod tabs;
mod theme;
mod widgets;

use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use bira_pc_monitor_core::{
    Platform, bench, collect_once, gpu_bench,
    i18n::{self, Language, language, tr},
    report::{self, Benches},
    t,
};
use eframe::egui;

use crate::{
    export::Format,
    settings::{Settings, Theme},
};

#[derive(Default)]
struct Args {
    help: bool,
    version: bool,
    report: Option<PathBuf>,
    bench: bool,
    gpu_bench: bool,
    screenshots: Option<PathBuf>,
}

/// `--lang` e `--theme` alteram `settings` sem gravar o arquivo.
fn parse_args(settings: &mut Settings) -> Result<Args> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => args.help = true,
            "-V" | "--version" => args.version = true,
            "--bench" => args.bench = true,
            "--gpu-bench" => args.gpu_bench = true,
            "--report" => {
                let known = |p: &PathBuf| {
                    p.as_os_str() == "-" || p.extension().is_some_and(|e| e == "json" || e == "pdf")
                };
                let path = it.next().map(PathBuf::from).filter(known);
                args.report = Some(path.context(tr("--report precisa de um arquivo .json ou .pdf"))?);
            }
            "--screenshots" => {
                args.screenshots =
                    Some(it.next().context(tr("--screenshots precisa de um diretório"))?.into());
            }
            "--lang" => {
                let language = it.next().and_then(|l| Language::parse(&l));
                settings.language = Some(language.context(tr("--lang precisa de pt, en, fr ou de"))?);
                i18n::set_language(settings.language());
            }
            "--theme" => {
                let theme = it.next().and_then(|t| Theme::parse(&t));
                settings.theme = theme.context(tr("--theme precisa de system, light ou dark"))?;
            }
            other => {
                bail!("{}\n\n{}", t!("opção desconhecida: {0}", other.to_owned()), help::text(language()))
            }
        }
    }
    Ok(args)
}

fn main() -> Result<()> {
    let mut settings = Settings::load(settings::path().as_deref());
    i18n::set_language(settings.language());
    let args = parse_args(&mut settings)?;
    if args.help {
        println!("{}", help::text(language()));
        return Ok(());
    }
    if args.version {
        println!("bira-pc-monitor {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.report.is_some() || args.bench || args.gpu_bench {
        return headless(&args);
    }
    #[cfg(windows)]
    hide_own_console();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Bira PC Monitor")
            .with_app_id("bira-pc-monitor")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "bira-pc-monitor",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(&cc.egui_ctx, settings, settings::path(), args.screenshots)?))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{}", t!("não foi possível abrir a janela: {0}", e.to_string())))
}

/// Aberto pelo Explorer, o programa ganha um console só dele, que ficaria atrás da janela. Aberto por
/// um terminal, o console é do terminal e continua valendo.
#[cfg(windows)]
fn hide_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut processes = [0_u32; 2];
    // SAFETY: a lista tem o tamanho informado; soltar o console não invalida nada que a UI use.
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

fn headless(args: &Args) -> Result<()> {
    let mut benches = Benches::default();
    let phase = tabs::bench::PHASE;
    if args.bench {
        eprintln!("{}", t!("Benchmark em andamento, cerca de {0} s...", 2 * phase.as_secs()));
        benches.cpu = Some(bench::run(phase, &bench::Control::default())?);
    }
    let gather = || collect_once(Platform::default(), 2, Duration::from_secs(1));
    if args.gpu_bench {
        let phase = tabs::bench::GPU_PHASE;
        // A primeira GPU, que é a que a aba Gráficos abre.
        let snapshot = gather()?;
        let gpu = snapshot.info.gpus.first().context(tr("Nenhuma GPU encontrada no barramento PCI."))?;
        let seconds = gpu_bench::PHASES as u64 * phase.as_secs();
        eprintln!("{}", t!("Benchmark em andamento, cerca de {0} s...", seconds));
        benches.gpu = Some(gpu_bench::run(gpu, phase, &bench::Control::default(), |_| {})?);
    }
    let Some(path) = &args.report else {
        println!("{}", serde_json::to_string_pretty(&benches)?);
        return Ok(());
    };
    let snapshot = gather()?;
    if path.as_os_str() == "-" {
        println!("{}", report::to_json(&snapshot, &benches)?);
        return Ok(());
    }
    let format = if path.extension().is_some_and(|e| e == "pdf") { Format::Pdf } else { Format::Json };
    export::write_new(path, format, &snapshot, &benches)?;
    println!("{}", t!("Relatório salvo em {0}", path.display().to_string()));
    Ok(())
}
