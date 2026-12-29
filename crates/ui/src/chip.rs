//! Mapa do chip: os cores do processador e as caches que eles dividem.

use std::collections::BTreeMap;

use bira_pc_monitor_core::{
    Metric,
    cpu::{CacheInfo, CacheKind, CoreKind, CoreLive, CpuInfo, cache_size},
    format::{mhz, percent},
    i18n::tr,
    t,
};
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Sense, Shape, Stroke, Ui, pos2, text::LayoutJob, vec2,
};

use crate::{
    theme::{Palette, Tone, bold_font, palette},
    widgets::{card, cards, columns_for},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Core {
    pub cpus: Vec<usize>,
    pub kind: Option<CoreKind>,
    /// Nome e tamanho em KiB de cada L1.
    pub l1: Vec<(String, u64)>,
}

/// Cores que dividem a mesma L2.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    pub cores: Vec<Core>,
    pub l2_kib: Option<u64>,
}

/// Cores do mesmo tipo dentro de um bloco do chip.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub kind: Option<CoreKind>,
    pub clusters: Vec<Cluster>,
}

impl Zone {
    fn cores(&self) -> usize {
        self.clusters.iter().map(|c| c.cores.len()).sum()
    }
}

/// Cores que dividem a mesma L3, mais os do mesmo processador que não a alcançam.
#[derive(Debug, Clone, PartialEq)]
pub struct Die {
    pub package: i64,
    pub l3_kib: Option<u64>,
    pub zones: Vec<Zone>,
    pub outside: Vec<Zone>,
}

impl Die {
    fn all(&self) -> impl Iterator<Item = &Zone> {
        self.zones.iter().chain(&self.outside)
    }

    pub fn cores(&self) -> usize {
        self.all().map(Zone::cores).sum()
    }

    fn threads(&self) -> usize {
        self.all().flat_map(|z| &z.clusters).flat_map(|c| &c.cores).map(|c| c.cpus.len()).sum()
    }
}

/// Instância de cache que atende uma CPU: a linha em `caches`, a instância nela e o tamanho.
fn cache_of(caches: &[CacheInfo], level: u32, cpu: usize) -> Option<((usize, usize), u64)> {
    caches
        .iter()
        .enumerate()
        .filter(|(_, c)| c.level == level && c.kind != CacheKind::Instruction)
        .find_map(|(line, c)| Some(((line, c.groups.iter().position(|g| g.contains(&cpu))?), c.size_kib)))
}

pub fn dies(cpu: &CpuInfo) -> Vec<Die> {
    let mut cores: Vec<(i64, i64, Core)> = Vec::new();
    for c in &cpu.topology {
        match cores.iter_mut().find(|(package, core, _)| (*package, *core) == (c.package, c.core)) {
            Some((_, _, core)) => core.cpus.push(c.cpu),
            None => {
                let l1 = cpu.caches.iter().filter(|x| x.level == 1);
                let l1 = l1.filter(|x| x.groups.iter().any(|g| g.contains(&c.cpu)));
                let l1 = l1.map(|x| (x.label(), x.size_kib)).collect();
                cores.push((c.package, c.core, Core { cpus: vec![c.cpu], kind: c.kind, l1 }));
            }
        }
    }

    // Processador e L3 (`None` por último), depois tipo de core, depois L2.
    type Id = Option<(usize, usize)>;
    type Key = (i64, bool, Id);
    let mut dies: BTreeMap<Key, Die> = BTreeMap::new();
    let mut l2_ids: BTreeMap<Key, Vec<(Option<CoreKind>, Id)>> = BTreeMap::new();
    for (package, _, core) in cores {
        let l3 = cache_of(&cpu.caches, 3, core.cpus[0]);
        let l2 = cache_of(&cpu.caches, 2, core.cpus[0]);
        let key = (package, l3.is_none(), l3.map(|x| x.0));
        let die = dies.entry(key).or_insert_with(|| Die {
            package,
            l3_kib: l3.map(|x| x.1),
            zones: Vec::new(),
            outside: Vec::new(),
        });
        let zone = match die.zones.iter().position(|z| z.kind == core.kind) {
            Some(i) => i,
            None => {
                die.zones.push(Zone { kind: core.kind, clusters: Vec::new() });
                die.zones.len() - 1
            }
        };
        // Cada cluster guarda a L2 dele, na ordem em que aparece.
        let ids = l2_ids.entry(key).or_default();
        let id = l2.map(|x| x.0);
        let kind = core.kind;
        let nth = ids.iter().filter(|i| i.0 == kind).position(|i| id.is_some() && i.1 == id);
        match nth {
            Some(n) => die.zones[zone].clusters[n].cores.push(core),
            None => {
                ids.push((kind, id));
                die.zones[zone].clusters.push(Cluster { cores: vec![core], l2_kib: l2.map(|x| x.1) });
            }
        }
    }

    let mut list: Vec<Die> = Vec::new();
    for mut die in dies.into_values() {
        die.zones.sort_by_key(|z| z.kind);
        match list.last_mut() {
            Some(last) if die.l3_kib.is_none() && last.package == die.package => last.outside = die.zones,
            _ => list.push(die),
        }
    }
    list
}

pub enum View<'a> {
    /// Barras de uso ou de clock, com a altura dada.
    Threads {
        cores: &'a [CoreLive],
        clock: bool,
        max_mhz: f64,
        bar: f32,
    },
    Caches,
}

const CORE_GAP: f32 = 6.0;
const CLUSTER_GAP: f32 = 12.0;
const ZONE_GAP: f32 = 20.0;
const PAD: f32 = 9.0;
const TITLE: f32 = 30.0;
const L1: f32 = 45.0;
const L2: f32 = 50.0;
const L3: f32 = 50.0;

impl View<'_> {
    /// Margem dentro do bloco de cada core.
    fn pad(&self) -> f32 {
        if matches!(self, View::Caches) { 6.0 } else { PAD }
    }

    fn core_height(&self, core_l1: usize) -> f32 {
        match self {
            View::Threads { bar, .. } => 2.0 * PAD + bar + 40.0,
            View::Caches => 2.0 * self.pad() + 18.0 + core_l1 as f32 * (L1 + 6.0),
        }
    }

    fn min_core(&self, cluster: &Cluster) -> f32 {
        match self {
            View::Threads { .. } => {
                let threads = cluster.cores.iter().map(|c| c.cpus.len()).max().unwrap_or(1) as f32;
                (2.0 * PAD + threads * 36.0 + (threads - 1.0) * 5.0).max(56.0)
            }
            // O texto da L2 precisa caber embaixo de um core sozinho.
            View::Caches if cluster.cores.len() == 1 => 90.0,
            View::Caches => 63.0,
        }
    }

    fn l2_height(&self, cluster: &Cluster) -> f32 {
        if matches!(self, View::Caches) && cluster.l2_kib.is_some() { L2 + 7.0 } else { 0.0 }
    }

    fn min_cluster(&self, c: &Cluster) -> f32 {
        c.cores.len() as f32 * (self.min_core(c) + CORE_GAP) - CORE_GAP
    }

    fn min_zone(&self, z: &Zone) -> f32 {
        z.clusters.iter().map(|c| self.min_cluster(c) + CLUSTER_GAP).sum::<f32>() - CLUSTER_GAP
    }
}

/// Itens por linha, em linhas cheias, dado o tamanho mínimo de cada um.
fn per_row(width: f32, item: f32, gap: f32, count: usize) -> usize {
    let fit = (((width + gap) / (item + gap)) as usize).clamp(1, count.max(1));
    count.div_ceil(count.div_ceil(fit).max(1)).max(1)
}

fn split(width: f32, gap: f32, columns: usize) -> f32 {
    (width - gap * (columns - 1) as f32) / columns as f32
}

/// Desenha com `paint`, ou só mede. Devolve a altura.
struct Map<'a> {
    ui: &'a Ui,
    view: &'a View<'a>,
    palette: &'static Palette,
    paint: bool,
}

impl Map<'_> {
    fn text(&self, area: Rect, align: Align2, text: String, font: FontId, color: Color32) {
        let mut job = LayoutJob::simple_singleline(text, font, color);
        job.wrap.max_width = area.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = self.ui.painter().layout_job(job);
        let at = align.align_size_within_rect(galley.size(), area).min;
        self.ui.painter().galley(at, galley, color);
    }

    fn block(&self, rect: Rect, title: String, detail: String, fill: Color32, on: Color32) {
        self.ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
        let inner = rect.shrink2(vec2(11.0, 6.0));
        self.text(inner, Align2::LEFT_TOP, title, bold_font(14.5), on);
        self.text(inner, Align2::LEFT_BOTTOM, detail, FontId::proportional(12.0), on);
    }

    fn core(&self, core: &Core, rect: Rect) {
        let p = self.palette;
        let Tone { solid, soft } = p.tone(core.kind);
        let painter = self.ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), soft);
        let inner = rect.shrink(self.view.pad());
        match self.view {
            View::Caches => {
                let cpus: Vec<_> = core.cpus.iter().map(ToString::to_string).collect();
                let name = Rect::from_min_size(inner.min, vec2(inner.width(), 18.0));
                let small = FontId::proportional(12.5);
                self.text(
                    name,
                    Align2::LEFT_CENTER,
                    format!("CPU {}", cpus.join(", ")),
                    small.clone(),
                    p.muted,
                );
                for (i, (label, kib)) in core.l1.iter().enumerate() {
                    let top = inner.top() + 24.0 + i as f32 * (L1 + 6.0);
                    let slot = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), L1));
                    painter.rect_filled(slot, CornerRadius::same(7), p.background);
                    let slot = slot.shrink2(vec2(5.0, 4.0));
                    self.text(slot, Align2::LEFT_TOP, label.clone(), small.clone(), solid);
                    self.text(slot, Align2::LEFT_BOTTOM, cache_size(*kib), bold_font(12.5), p.text);
                }
            }
            View::Threads { cores, clock, max_mhz, bar } => {
                let width = split(inner.width(), 5.0, core.cpus.len());
                for (i, cpu) in core.cpus.iter().enumerate() {
                    let left = inner.left() + i as f32 * (width + 5.0);
                    let column = Rect::from_min_size(pos2(left, inner.top()), vec2(width, inner.height()));
                    let live = cores.iter().find(|c| c.cpu == *cpu);
                    let value = live.map(|c| if *clock { &c.mhz } else { &c.load_percent });
                    let number = value.and_then(|m| m.value);
                    let track = Rect::from_min_size(column.min, vec2(width, *bar));
                    painter.rect_filled(track, CornerRadius::same(6), p.background);
                    if let Some(v) = number {
                        let fraction = v / if *clock { *max_mhz } else { 100.0 };
                        let mut fill = track;
                        let height = track.height() * fraction.clamp(0.0, 1.0) as f32;
                        fill.set_top(track.bottom() - height.max(2.0));
                        painter.rect_filled(fill, CornerRadius::same(6), solid);
                    }
                    let label = match number {
                        Some(v) if *clock => format!("{v:.0}"),
                        Some(v) => format!("{v:.0}%"),
                        None => "N/A".to_owned(),
                    };
                    let line = |n: f32, h| {
                        Rect::from_min_size(pos2(left - 2.0, track.bottom() + n), vec2(width + 4.0, h))
                    };
                    let size = if *clock && width < 44.0 { 11.5 } else { 13.0 };
                    let color = if number.is_some() { p.text } else { p.muted };
                    self.text(line(4.0, 18.0), Align2::CENTER_CENTER, label, bold_font(size), color);
                    let small = FontId::proportional(12.0);
                    self.text(line(22.0, 16.0), Align2::CENTER_CENTER, cpu.to_string(), small, p.muted);
                    let id = self.ui.scope_id().with(("thread", *cpu));
                    self.ui.interact(column, id, Sense::hover()).on_hover_ui(|ui| thread_tip(ui, *cpu, live));
                }
            }
        }
    }

    fn cluster(&self, c: &Cluster, min: eframe::egui::Pos2, width: f32) -> f32 {
        let columns = per_row(width, self.view.min_core(c), CORE_GAP, c.cores.len());
        let w = split(width, CORE_GAP, columns);
        let h = self.view.core_height(c.cores.iter().map(|x| x.l1.len()).max().unwrap_or(0));
        let rows = c.cores.len().div_ceil(columns) as f32;
        let height = rows * (h + CORE_GAP) - CORE_GAP;
        if self.paint {
            for (i, core) in c.cores.iter().enumerate() {
                let at = vec2((i % columns) as f32 * (w + CORE_GAP), (i / columns) as f32 * (h + CORE_GAP));
                self.core(core, Rect::from_min_size(min + at, vec2(w, h)));
            }
            if let (View::Caches, Some(l2)) = (self.view, c.l2_kib) {
                let rect = Rect::from_min_size(min + vec2(0.0, height + 7.0), vec2(width, L2));
                let solid = self.palette.tone(c.cores[0].kind).solid;
                self.block(
                    rect,
                    format!("L2, {}", cache_size(l2)),
                    shared(c.cores.len(), rect.width()),
                    solid,
                    self.palette.on_tone,
                );
            }
        }
        height + self.view.l2_height(c)
    }

    fn zone(&self, z: &Zone, title: Option<(String, String)>, min: eframe::egui::Pos2, width: f32) -> f32 {
        let mut y = min.y;
        if let Some((name, detail)) = title {
            if self.paint {
                let color = self.palette.tone(z.kind).solid;
                let area = Rect::from_min_size(min, vec2(width, 20.0));
                self.text(area, Align2::LEFT_CENTER, name.clone(), bold_font(15.0), color);
                let used = crate::widgets::text_width(self.ui, &name, bold_font(15.0)) + 7.0;
                let small = FontId::proportional(13.0);
                if used + crate::widgets::text_width(self.ui, &detail, small.clone()) <= width + ZONE_GAP {
                    let area =
                        Rect::from_min_size(min + vec2(used, 0.0), vec2(width + ZONE_GAP - used, 20.0));
                    self.text(area, Align2::LEFT_CENTER, detail, small, self.palette.muted);
                }
            }
            y += TITLE;
        }
        let widest = z.clusters.iter().map(|c| self.view.min_cluster(c)).fold(0.0, f32::max);
        let columns = if self.view.min_zone(z) <= width {
            z.clusters.len()
        } else {
            per_row(width, widest, CLUSTER_GAP, z.clusters.len())
        };
        // Em uma linha só, cada cluster ganha largura conforme os cores que tem.
        let usable = width - CLUSTER_GAP * (columns - 1) as f32;
        let total: f32 = z.clusters.iter().map(|c| self.view.min_cluster(c)).sum();
        for row in z.clusters.chunks(columns) {
            let (mut x, mut tallest) = (min.x, 0.0_f32);
            for c in row {
                let w = if columns == z.clusters.len() {
                    usable * self.view.min_cluster(c) / total
                } else {
                    usable / columns as f32
                };
                tallest = tallest.max(self.cluster(c, pos2(x, y), w));
                x += w + CLUSTER_GAP;
            }
            y += tallest + CLUSTER_GAP;
        }
        y - CLUSTER_GAP - min.y
    }

    fn no_l3(&self, rect: Rect) {
        let p = self.palette;
        let r = rect.shrink(0.5);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        self.ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(1.0, p.muted), 4.0, 4.0));
        let inner = rect.shrink2(vec2(11.0, 6.0));
        self.text(
            inner,
            Align2::LEFT_CENTER,
            tr("Sem acesso ao L3").into(),
            FontId::proportional(13.0),
            p.muted,
        );
    }

    /// `largest` é a maior L3 do processador: a largura do bloco mostra a proporção entre elas.
    fn die(&self, die: &Die, name: &Name, largest: u64, min: eframe::egui::Pos2, width: f32) -> f32 {
        let caches = matches!(self.view, View::Caches);
        let zones: Vec<&Zone> = die.all().collect();
        let least: f32 = zones.iter().map(|z| self.view.min_zone(z)).sum();
        let one_row = least + ZONE_GAP * (zones.len() - 1) as f32 <= width;
        let usable = if one_row { width - ZONE_GAP * (zones.len() - 1) as f32 } else { width };
        let l3_block = |y: f32, w: f32| {
            let Some(kib) = die.l3_kib.filter(|_| caches) else { return 0.0 };
            if self.paint {
                let w = w * (kib as f32 / largest.max(1) as f32).max(0.2);
                let rect = Rect::from_min_size(pos2(min.x, y), vec2(w, L3));
                let cores = die.zones.iter().map(Zone::cores).sum();
                let title =
                    format!("L3, {}{}", cache_size(kib), if name.stacked { " 3D V-Cache" } else { "" });
                self.block(rect, title, shared(cores, w), self.palette.l3, self.palette.on_l3);
            }
            L3 + 10.0
        };

        if one_row {
            let share = |z: &Zone| usable * self.view.min_zone(z) / least;
            let height = zones
                .iter()
                .map(|z| Map { paint: false, ..*self }.zone(z, Some(name.of(z)), min, share(z)))
                .fold(0.0, f32::max);
            let (mut x, mut inside) = (min.x, min.x);
            for (i, z) in zones.iter().enumerate() {
                self.zone(z, Some(name.of(z)), pos2(x, min.y), share(z));
                x += share(z);
                if i < die.zones.len() {
                    inside = x;
                }
                x += ZONE_GAP;
            }
            let y = min.y + height + 10.0;
            let l3 = l3_block(y, inside - min.x);
            if caches && self.paint && !die.outside.is_empty() && die.l3_kib.is_some() {
                self.no_l3(Rect::from_min_max(pos2(inside + ZONE_GAP, y), pos2(min.x + width, y + L3)));
            }
            return height + l3;
        }
        let mut y = min.y;
        for z in &die.zones {
            y += self.zone(z, Some(name.of(z)), pos2(min.x, y), width) + 16.0;
        }
        y -= 6.0;
        let l3 = l3_block(y, width);
        y += if l3 > 0.0 { l3 + 6.0 } else { 6.0 };
        for z in &die.outside {
            y += self.zone(z, Some(name.of(z)), pos2(min.x, y), width) + 10.0;
            if caches && die.l3_kib.is_some() {
                if self.paint {
                    self.no_l3(Rect::from_min_size(pos2(min.x, y), vec2(width, 34.0)));
                }
                y += 34.0 + 10.0;
            }
        }
        y - 10.0 - min.y
    }
}

fn thread_tip(ui: &mut Ui, cpu: usize, live: Option<&CoreLive>) {
    ui.label(crate::theme::bold(format!("CPU {cpu}")));
    let Some(live) = live else { return };
    let line = |ui: &mut Ui, label: &str, m: &Metric<f64>, format: fn(&f64) -> String| {
        let value = m.value.as_ref().map_or_else(|| "N/A".to_owned(), format);
        ui.label(format!("{label}: {value}"));
        if let Some(note) = &m.note {
            ui.weak(note.to_string());
        }
    };
    line(ui, tr("Uso"), &live.load_percent, percent);
    line(ui, tr("Clock"), &live.mhz, mhz);
}

/// Em blocos estreitos fica só a contagem, para o texto não ser cortado.
fn shared(cores: usize, width: f32) -> String {
    match cores {
        1 => tr("deste núcleo").into(),
        _ if width < 165.0 => count_cores(cores),
        _ => t!("dividido por {0} núcleos", cores).to_string(),
    }
}

pub fn count_cores(n: usize) -> String {
    if n == 1 { tr("1 núcleo").into() } else { t!("{0} núcleos", n).to_string() }
}

/// Como cada bloco do chip aparece nos títulos.
struct Name {
    title: Option<String>,
    detail: String,
    /// L3 empilhada (3D V-Cache).
    stacked: bool,
}

impl Name {
    fn of(&self, z: &Zone) -> (String, String) {
        let shared = z.clusters.iter().filter(|c| c.cores.len() > 1).count();
        let detail = if shared > 1 {
            t!("{0} núcleos em {1} grupos", z.cores(), z.clusters.len()).to_string()
        } else {
            count_cores(z.cores())
        };
        match (z.kind, &self.title) {
            (Some(kind), None) => (kind_name(kind).into(), detail),
            (Some(kind), Some(title)) => (format!("{title}, {}", kind_name(kind)), detail),
            (None, title) => (title.clone().unwrap_or_default(), self.detail.clone()),
        }
    }
}

pub fn kind_name(kind: CoreKind) -> &'static str {
    match kind {
        CoreKind::Performance => tr("Núcleos P"),
        CoreKind::Efficiency => tr("Núcleos E"),
        CoreKind::LowPower => "LP-E",
    }
}

/// Os blocos da AMD com L3 própria são CCDs desde o Zen 3 (family 25). Antes havia duas L3 por CCD.
fn is_ccd(cpu: &CpuInfo) -> bool {
    cpu.vendor == "AuthenticAMD" && cpu.family.value.is_some_and(|f| f >= 25)
}

fn names(cpu: &CpuInfo, dies: &[Die]) -> Vec<Name> {
    let largest = dies.iter().filter_map(|d| d.l3_kib).max();
    dies.iter()
        .enumerate()
        .map(|(i, die)| {
            let siblings = dies.iter().filter(|d| d.package == die.package).count();
            let number = dies[..i].iter().filter(|d| d.package == die.package).count();
            let mut parts = Vec::new();
            if cpu.sockets > 1 {
                parts.push(format!("Socket {}", die.package));
            }
            if siblings > 1 {
                parts.push(if is_ccd(cpu) {
                    format!("CCD {number}")
                } else {
                    t!("Bloco {0}", number).to_string()
                });
            }
            let (cores, threads) = (die.cores(), die.threads());
            let hybrid = die.all().any(|z| z.kind.is_some());
            let title = match parts.is_empty() {
                false => Some(parts.join(", ")),
                true if hybrid => None,
                true if cores == 1 => Some(tr("Núcleo único").into()),
                true => Some(tr("Núcleos").into()),
            };
            let threads = t!("{0} threads", threads).to_string();
            Name {
                title,
                detail: if cores == 1 { threads } else { format!("{}, {threads}", count_cores(cores)) },
                stacked: cpu.name.contains("X3D") && die.l3_kib == largest,
            }
        })
        .collect()
}

/// Um cartão por bloco do chip. Blocos iguais ficam lado a lado se couberem inteiros.
pub fn show(ui: &mut Ui, cpu: &CpuInfo, dies: &[Die], view: &View) {
    if dies.len() == 1 {
        card(ui, |ui| show_die(ui, cpu, dies, 0, view));
        return;
    }
    let (widest, columns) = columns(ui, dies, view);
    let weights = vec![1.0; dies.len()];
    // Sem caber dois inteiros, um embaixo do outro.
    let min = if columns == 1 { f32::MAX / 4.0 } else { widest + 42.0 };
    cards(ui, "dies", min, &weights, |ui, i| show_die(ui, cpu, dies, i, view));
}

/// Largura do cartão mais largo e quantos cabem lado a lado.
fn columns(ui: &Ui, dies: &[Die], view: &View) -> (f32, usize) {
    let widest = dies.iter().map(|d| d.all().map(|z| view.min_zone(z)).sum::<f32>()).fold(0.0, f32::max);
    (widest, columns_for(ui, widest + 42.0, dies.len()))
}

/// Em quantas linhas de cartões [`show`] desenha os blocos.
pub fn rows(ui: &Ui, dies: &[Die], view: &View) -> usize {
    dies.len().div_ceil(columns(ui, dies, view).1).max(1)
}

/// Desenha um bloco dentro de um cartão já aberto.
pub fn show_die(ui: &mut Ui, cpu: &CpuInfo, dies: &[Die], index: usize, view: &View) {
    let names = names(cpu, dies);
    let largest = dies.iter().filter_map(|d| d.l3_kib).max().unwrap_or(0);
    let width = ui.available_width();
    let min = ui.cursor().min;
    let map = |ui: &Ui, paint| {
        Map { ui, view, palette: palette(ui), paint }.die(&dies[index], &names[index], largest, min, width)
    };
    let height = map(ui, false);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        map(ui, true);
    }
}

#[cfg(test)]
mod tests {
    use bira_pc_monitor_core::cpu::LogicalCpu;

    use super::*;

    fn cache(level: u32, kind: CacheKind, size_kib: u64, groups: Vec<Vec<usize>>) -> CacheInfo {
        CacheInfo {
            level,
            kind,
            size_kib,
            instances: groups.len(),
            ways: Metric::ok(8),
            sets: Metric::ok(64),
            line_bytes: Metric::ok(64),
            shared_by: groups[0].len(),
            groups,
        }
    }

    fn cpu(name: &str, topology: Vec<LogicalCpu>, caches: Vec<CacheInfo>) -> CpuInfo {
        let na = || Metric::na(t!("sem mensagem"));
        let text = || Metric::<String>::na(t!("sem mensagem"));
        CpuInfo {
            name: name.into(),
            vendor: "AuthenticAMD".into(),
            architecture: "x86_64".into(),
            codename: text(),
            lithography: text(),
            family: Metric::ok(26),
            model: Metric::ok(68),
            stepping: Metric::ok(0),
            microcode: text(),
            sockets: 1,
            cores: topology.iter().map(|c| c.core).max().unwrap_or(0) as usize + 1,
            threads: topology.len(),
            tdp_w: na(),
            power_limit_long_w: na(),
            power_limit_short_w: na(),
            base_mhz: Metric::ok(4300.0),
            min_mhz: na(),
            max_mhz: Metric::ok(5700.0),
            bus_mhz: na(),
            scaling_driver: text(),
            x86_level: text(),
            instructions: vec!["SSE".into()],
            caches,
            topology,
        }
    }

    fn pairs(cpus: std::ops::Range<usize>) -> Vec<Vec<usize>> {
        cpus.step_by(2).map(|n| vec![n, n + 1]).collect()
    }

    fn smt(threads: usize) -> Vec<LogicalCpu> {
        (0..threads).map(|n| LogicalCpu { cpu: n, package: 0, core: n as i64 / 2, kind: None }).collect()
    }

    /// Dois CCDs com L3 de tamanhos diferentes.
    fn ryzen() -> CpuInfo {
        use CacheKind::*;
        cpu(
            "AMD Ryzen 9 9950X3D 16-Core Processor",
            smt(32),
            vec![
                cache(1, Data, 48, pairs(0..32)),
                cache(1, Instruction, 32, pairs(0..32)),
                cache(2, Unified, 1024, pairs(0..32)),
                cache(3, Unified, 98304, vec![(0..16).collect()]),
                cache(3, Unified, 32768, vec![(16..32).collect()]),
            ],
        )
    }

    /// Um core com duas threads, sem L3.
    fn pentium() -> CpuInfo {
        let caches =
            vec![cache(1, CacheKind::Data, 16, pairs(0..2)), cache(2, CacheKind::Unified, 1024, pairs(0..2))];
        cpu("Intel(R) Pentium(R) 4 CPU 3.20GHz", smt(2), caches)
    }

    /// 2 P com duas threads, 8 E em dois grupos e 2 LP-E sem L3, com as CPUs fora de ordem.
    fn meteor_lake() -> CpuInfo {
        use CacheKind::*;
        let mut topology = Vec::new();
        for (core, cpus) in [vec![0, 1], vec![10, 11]].into_iter().enumerate() {
            let kind = Some(CoreKind::Performance);
            topology.extend(cpus.into_iter().map(|cpu| LogicalCpu {
                cpu,
                package: 0,
                core: core as i64,
                kind,
            }));
        }
        for n in (2..10).chain(12..14) {
            let kind = Some(if n < 10 { CoreKind::Efficiency } else { CoreKind::LowPower });
            topology.push(LogicalCpu { cpu: n, package: 0, core: n as i64, kind });
        }
        topology.sort_by_key(|c| c.cpu);
        let small = (2..10).chain(12..14).map(|n| vec![n]).collect();
        cpu(
            "Intel(R) Core(TM) Ultra 7 165U",
            topology,
            vec![
                cache(1, Data, 48, vec![vec![0, 1], vec![10, 11]]),
                cache(1, Data, 32, small),
                cache(
                    2,
                    Unified,
                    2048,
                    vec![vec![0, 1], vec![2, 3, 4, 5], vec![6, 7, 8, 9], vec![10, 11], vec![12, 13]],
                ),
                cache(3, Unified, 12288, vec![(0..12).collect()]),
            ],
        )
    }

    #[test]
    fn hybrid_chip_separates_types_and_clusters() {
        let list = dies(&meteor_lake());
        assert_eq!(list.len(), 1);
        let shape = |zones: &[Zone]| -> Vec<(Option<CoreKind>, Vec<usize>)> {
            zones.iter().map(|z| (z.kind, z.clusters.iter().map(|c| c.cores.len()).collect())).collect()
        };
        use CoreKind::{Efficiency, LowPower, Performance};
        assert_eq!(shape(&list[0].zones), [(Some(Performance), vec![1, 1]), (Some(Efficiency), vec![4, 4])]);
        assert_eq!(shape(&list[0].outside), [(Some(LowPower), vec![2])]);
        assert_eq!(list[0].zones[0].clusters[1].cores[0].cpus, [10, 11]);
        assert_eq!(list[0].zones[1].clusters[0].cores[0].l1, [("L1d".to_owned(), 32)]);
    }

    #[test]
    fn each_l3_is_a_block() {
        let info = ryzen();
        let list = dies(&info);
        let sizes: Vec<_> = list.iter().map(|d| (d.l3_kib, d.cores(), d.threads())).collect();
        assert_eq!(sizes, [(Some(98304), 8, 16), (Some(32768), 8, 16)]);
        let names = names(&info, &list);
        assert_eq!(names[1].title.as_deref(), Some("CCD 1"));
        assert_eq!((names[0].stacked, names[1].stacked), (true, false));
    }

    #[test]
    fn old_single_core_and_unknown_caches() {
        let mut info = pentium();
        let list = dies(&info);
        assert_eq!((list.len(), list[0].cores(), list[0].l3_kib), (1, 1, None));
        // Sem saber quem divide cada cache, os cores continuam no mapa.
        info.caches.clear();
        assert_eq!(dies(&info)[0].cores(), 1);
        info.topology.clear();
        assert!(dies(&info).is_empty());
    }

    #[test]
    fn rows_are_full() {
        assert_eq!(per_row(1000.0, 100.0, 10.0, 8), 8);
        assert_eq!(per_row(700.0, 100.0, 10.0, 8), 4, "6 + 2 vira 4 + 4");
        assert_eq!(per_row(50.0, 100.0, 10.0, 8), 1);
    }
}
