//! Tema do sistema pelo portal XDG, lido com o `gdbus` do GLib.
//!
//! No Linux o winit não informa o tema, então o egui sozinho cairia sempre no escuro.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
};

use eframe::egui::{self, Theme};

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const UNKNOWN: u8 = u8::MAX;

pub struct SystemTheme {
    scheme: Arc<AtomicU8>,
    monitor: Option<Child>,
}

impl SystemTheme {
    /// Consulta em segundo plano e acompanha as mudanças.
    pub fn watch(ctx: &egui::Context) -> Self {
        let scheme = Arc::new(AtomicU8::new(UNKNOWN));
        let update = {
            let (scheme, ctx) = (scheme.clone(), ctx.clone());
            move |value: u8| {
                scheme.store(value, Ordering::Relaxed);
                ctx.request_repaint();
            }
        };
        // O monitor começa antes da consulta, para não perder uma mudança entre os dois.
        let mut monitor = gdbus("monitor").stdout(Stdio::piped()).spawn().ok();
        let output = monitor.as_mut().and_then(|m| m.stdout.take());
        thread::spawn(move || {
            if let Some(value) = query() {
                update(value);
            }
            for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                if let Some(value) = parse_change(&line) {
                    update(value);
                }
            }
        });
        Self { scheme, monitor }
    }

    /// `None` se o portal não respondeu.
    pub fn current(&self) -> Option<Theme> {
        match self.scheme.load(Ordering::Relaxed) {
            UNKNOWN => None,
            1 => Some(Theme::Dark),
            _ => Some(Theme::Light),
        }
    }
}

impl Drop for SystemTheme {
    fn drop(&mut self) {
        if let Some(monitor) = &mut self.monitor {
            let _ = monitor.kill();
            let _ = monitor.wait();
        }
    }
}

fn gdbus(action: &str) -> Command {
    let mut command = Command::new("gdbus");
    command.args([action, "--session", "--dest", NAME, "--object-path", PATH]);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    command
}

fn query() -> Option<u8> {
    let out = gdbus("call")
        .args(["--method", "org.freedesktop.portal.Settings.Read"])
        .args(["org.freedesktop.appearance", "color-scheme"])
        .output()
        .ok()?;
    out.status.success().then(|| parse_value(&String::from_utf8_lossy(&out.stdout)))?
}

/// 0 é "sem preferência", 1 é escuro e 2 é claro.
fn parse_value(text: &str) -> Option<u8> {
    let digits = text.rsplit_once("uint32 ")?.1;
    digits.chars().next()?.to_digit(3).map(|d| d as u8)
}

fn parse_change(line: &str) -> Option<u8> {
    let relevant = line.contains("SettingChanged")
        && line.contains("'org.freedesktop.appearance'")
        && line.contains("'color-scheme'");
    relevant.then(|| parse_value(line))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gdbus_output() {
        assert_eq!(parse_value("(<<uint32 1>>,)\n"), Some(1));
        let signal = "/org/freedesktop/portal/desktop: org.freedesktop.portal.Settings.SettingChanged \
                      ('org.freedesktop.appearance', 'color-scheme', <uint32 2>)";
        assert_eq!(parse_change(signal), Some(2));
        assert_eq!(parse_change(&signal.replace("color-scheme", "contrast")), None);
        assert_eq!(parse_change("The name org.freedesktop.portal.Desktop is owned by :1.24"), None);
    }
}
