//! Modo `--screenshots`: percorre as abas, salva um PNG de cada uma e fecha a janela.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

use anyhow::{Context, Result};
use eframe::egui;

use crate::tabs::Tab;

pub struct Screenshots {
    dir: PathBuf,
    next: usize,
    /// Snapshots a esperar antes da próxima captura, para os gráficos terem histórico.
    wait: u32,
    pending: Option<Receiver<Arc<egui::ColorImage>>>,
}

impl Screenshots {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, next: 0, wait: 25, pending: None }
    }

    pub fn tab(&self) -> Tab {
        Tab::ALL[self.next.min(Tab::ALL.len() - 1)]
    }

    pub fn on_snapshot(&mut self) {
        self.wait = self.wait.saturating_sub(1);
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        if self.next >= Tab::ALL.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some(image) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if let Err(e) = self.save(&image) {
                eprintln!("{e:#}");
            }
            self.next += 1;
            self.wait = 2;
            self.pending = None;
        } else if self.wait == 0 && self.pending.is_none() {
            let (tx, rx) = channel();
            self.pending = Some(rx);
            ctx.request_screenshot(move |image| {
                let _ = tx.send(image);
            });
        }
        ctx.request_repaint();
    }

    fn save(&self, img: &egui::ColorImage) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let name = format!("{}-{}.png", self.next + 1, self.tab().id());
        let path = self.dir.join(name);
        image::save_buffer(
            &path,
            img.as_raw(),
            img.width() as u32,
            img.height() as u32,
            image::ExtendedColorType::Rgba8,
        )
        .with_context(|| bira_pc_monitor_core::t!("não foi possível gravar {0}", path.display().to_string()))
    }
}
