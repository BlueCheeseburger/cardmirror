//! Settings → General → Performance benchmark (`src/editor/benchmark.ts` and
//! `benchmark-ui.ts`): scrolls, jumps and cuts a card in the real window and
//! grades the result. The desktop edits the open document and puts it back
//! afterwards; here the run has a copy in a tab of its own, so the document
//! itself, its file and a shared session never see any of it.
//!
//! One `tick` per frame. A step's time runs from just before the edit to the
//! start of the next frame, when the picture with it is on screen.

use std::time::{Duration, Instant};

use cardmirror_core::{Doc, Evidence, Kind, Marks, Para, Pos, Selection};
use eframe::egui::{self, pos2, vec2, Color32, RichText, Stroke};
use serde::Deserialize;

use crate::editor::{CondenseMode, Editor, ShrinkMode};

/// Between steps, so the run can be followed. Never counted.
const STEP_PAUSE: Duration = Duration::from_millis(650);
/// Between marks of a sweep.
const MARK_PAUSE: Duration = Duration::from_millis(18);
const SCROLL_FOR: Duration = Duration::from_millis(4000);
const JUMPS: [f32; 6] = [0.12, 0.3, 0.5, 0.68, 0.85, 0.95];
const LONG_MS: f32 = 50.0;

const EDITS: [&str; 12] = [
    "New heading at top",
    "Type in heading",
    "New tag",
    "Type in tag",
    "Type a cite line",
    "Cite mark on author/date",
    "Paste a multi-paragraph card",
    "Condense (clean up the paste)",
    "Underline (avg per mark)",
    "Emphasis (avg per mark)",
    "Highlight (avg per mark)",
    "Shrink the card",
];

/// The card that gets cut: runs of text with their marks (u, e, h; c in the cite).
#[derive(Deserialize)]
struct Sample {
    paras: Vec<Vec<(String, String)>>,
    cite: Vec<(String, String)>,
}

fn sample() -> Sample {
    serde_json::from_str(include_str!("../assets/benchmark-sample.json")).expect("the sample card is valid")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub fps: u32,
    pub low_fps: u32,
    pub p99_ms: f32,
    pub jank: usize,
}

#[derive(Default)]
pub struct Results {
    pub scroll: Option<(FrameStats, Vec<f32>)>,
    pub jumps: Vec<f32>,
    pub edits: Vec<(&'static str, Option<f32>)>,
    pub relayout: Option<f32>,
    /// Frames that kept the app busy for more than 50 ms.
    pub long: Vec<f32>,
    pub headings: usize,
    pub cards: usize,
    pub chars: usize,
    pub score: u32,
}

fn round1(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

fn sorted(v: &[f32]) -> Vec<f32> {
    let mut v = v.to_vec();
    v.sort_by(f32::total_cmp);
    v
}

fn pct(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((p / 100.0) * (sorted.len() - 1) as f32).round() as usize]
}

pub fn frame_stats(intervals: &[f32]) -> FrameStats {
    let v = sorted(&intervals.iter().copied().filter(|x| *x > 0.0 && *x < 1000.0).collect::<Vec<_>>());
    if v.is_empty() {
        return FrameStats::default();
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let (median, p99) = (pct(&v, 50.0), pct(&v, 99.0));
    FrameStats { fps: (1000.0 / mean).round() as u32, low_fps: (1000.0 / p99).round() as u32, p99_ms: round1(p99), jank: v.iter().filter(|x| **x > 1.5 * median).count() }
}

/// 0 to 100: smooth scrolling counts most, then the edits, the relayout and
/// the jumps, each against a fixed time that earns full marks.
fn score(r: &Results) -> u32 {
    let fps = |f: u32| 100.0 * (f as f32 / 60.0).min(1.0);
    let latency = |ms: f32, full: f32| if ms <= full { 100.0 } else { 100.0 * full / ms };
    let mut parts: Vec<(f32, f32)> = Vec::new();
    if let Some((s, _)) = &r.scroll {
        parts.push((0.6 * fps(s.low_fps) + 0.4 * fps(s.fps), 45.0));
    }
    if !r.edits.is_empty() {
        parts.push((latency(r.edits.iter().filter_map(|e| e.1).sum(), 600.0), 30.0));
    }
    if let Some(ms) = r.relayout {
        parts.push((latency(ms, 250.0), 15.0));
    }
    if !r.jumps.is_empty() {
        parts.push((latency(pct(&sorted(&r.jumps), 50.0), 250.0), 10.0));
    }
    let weight: f32 = parts.iter().map(|p| p.1).sum();
    if weight == 0.0 { 0 } else { (parts.iter().map(|(s, w)| s * w).sum::<f32>() / weight).round() as u32 }
}

#[derive(Clone, Copy, Debug)]
enum At {
    Warm(u8),
    Scroll { start: Instant, last: Instant },
    /// Back at the top before jump `i`, then the jump, then a hold on it.
    JumpFrom { i: usize, until: Instant },
    JumpSettle { i: usize, start: Instant, still: u8, last: f32 },
    /// Edit `k` is named; it runs next frame, and is timed the frame after.
    Edit { k: usize, until: Instant },
    EditTimed { k: usize, start: Instant, ok: bool },
    /// Mark `m` of a sweep.
    Mark { k: usize, m: usize, until: Instant },
    MarkTimed { k: usize, m: usize, start: Instant },
    Relayout { until: Instant },
    RelayoutTimed { start: Instant },
    Done,
}

pub struct Bench {
    /// The window and tab of the copy, and the tab to go back to.
    pub win: u64,
    pub uid: u64,
    pub back: u64,
    pub results: Results,
    pub label: String,
    at: At,
    headings: Vec<usize>,
    intervals: Vec<f32>,
    spans: Vec<(Pos, Pos)>,
    sweep_ms: f32,
    sample: Sample,
}

/// The card's paragraphs in the document: heading, tag, cite, then the body.
const BODY: usize = 3;

impl Bench {
    pub fn new(doc: &Doc, win: u64, uid: u64, back: u64) -> Self {
        let headings: Vec<usize> = doc.paras.iter().enumerate().filter(|(_, p)| p.kind.outline_level().is_some()).map(|(i, _)| i).collect();
        let results = Results {
            headings: headings.len(),
            cards: doc.paras.iter().filter(|p| p.kind == Kind::Tag).count(),
            chars: doc.paras.iter().map(|p| p.len()).sum(),
            ..Default::default()
        };
        Bench { win, uid, back, results, label: "Warming up…".into(), at: At::Warm(3), headings, intervals: Vec::new(), spans: Vec::new(), sweep_ms: 0.0, sample: sample() }
    }

    pub fn done(&self) -> bool {
        matches!(self.at, At::Done)
    }

    /// How long the app worked on the frame just drawn.
    pub fn worked(&mut self, ms: f32) {
        if !self.done() && ms > LONG_MS {
            self.results.long.push(ms);
        }
    }

    /// The next step, at the start of a frame. `shrink`: the normal size and
    /// whether protected text stays full size.
    pub fn tick(&mut self, e: &mut Editor, now: Instant, shrink: (f32, bool)) {
        let ms = |since: Instant| now.duration_since(since).as_secs_f32() * 1000.0;
        self.at = match self.at {
            At::Warm(0) => {
                self.label = "Scrolling…".into();
                e.scroll_frac = Some(0.0);
                At::Scroll { start: now, last: now }
            }
            At::Warm(n) => At::Warm(n - 1),
            At::Scroll { start, last } => {
                self.intervals.push(ms(last));
                let frac = now.duration_since(start).as_secs_f32() / SCROLL_FOR.as_secs_f32();
                e.scroll_frac = Some(frac.min(1.0));
                if frac < 1.0 {
                    At::Scroll { start, last: now }
                } else {
                    // The first two are the start itself and settling in.
                    let frames: Vec<f32> = self.intervals.iter().skip(2).copied().collect();
                    self.results.scroll = Some((frame_stats(&frames), frames));
                    self.jump_from(0, e, now)
                }
            }
            At::JumpFrom { until, .. } if now < until => self.at,
            At::JumpFrom { i, .. } => {
                self.label = format!("Navigating {}/{}…", i + 1, JUMPS.len());
                e.scroll_to_para = Some(self.headings[(JUMPS[i] * (self.headings.len() - 1) as f32) as usize]);
                At::JumpSettle { i, start: now, still: 0, last: f32::NAN }
            }
            At::JumpSettle { i, start, still, last } => {
                let top = e.scroll_top();
                let still = if (top - last).abs() < 0.5 { still + 1 } else { 0 };
                if still < 5 && ms(start) < 5000.0 {
                    At::JumpSettle { i, start, still, last: top }
                } else {
                    self.results.jumps.push(round1(ms(start)));
                    self.jump_from(i + 1, e, now + STEP_PAUSE)
                }
            }
            At::Edit { until, .. } if now < until => self.at,
            At::Edit { k: k @ 8..=10, .. } => {
                self.spans = self.spans_for(&e.doc, ["u", "e", "h"][k - 8]);
                self.sweep_ms = 0.0;
                At::Mark { k, m: 0, until: now }
            }
            At::Edit { k, .. } => {
                let start = Instant::now();
                let ok = self.edit(k, e, shrink);
                At::EditTimed { k, start, ok }
            }
            At::EditTimed { k, start, ok } => {
                self.results.edits.push((EDITS[k], ok.then(|| round1(ms(start)))));
                self.next_edit(k + 1, now)
            }
            At::Mark { until, .. } if now < until => self.at,
            At::Mark { k, m, .. } => match self.spans.get(m) {
                Some(&(a, b)) => {
                    let start = Instant::now();
                    e.sel = Selection { anchor: a, head: b };
                    e.scroll_to_cursor = true;
                    match k {
                        8 => e.toggle_evidence(Evidence::Underline),
                        9 => e.toggle_evidence(Evidence::Emphasis),
                        _ => {
                            e.toggle_mark(|m| m.highlight.is_some(), |m, on| m.highlight = on.then(|| "yellow".into()));
                        }
                    }
                    At::MarkTimed { k, m, start }
                }
                None => {
                    let n = self.spans.len();
                    self.results.edits.push((EDITS[k], (n > 0).then(|| round1(self.sweep_ms / n as f32))));
                    self.next_edit(k + 1, now)
                }
            },
            At::MarkTimed { k, m, start } => {
                self.sweep_ms += ms(start);
                At::Mark { k, m: m + 1, until: now + MARK_PAUSE }
            }
            At::Relayout { until } if now < until => self.at,
            At::Relayout { .. } => {
                e.relayout();
                At::RelayoutTimed { start: Instant::now() }
            }
            At::RelayoutTimed { start } => {
                self.results.relayout = Some(round1(ms(start)));
                self.results.score = score(&self.results);
                At::Done
            }
            At::Done => At::Done,
        };
    }

    fn jump_from(&mut self, i: usize, e: &mut Editor, now: Instant) -> At {
        // Too few headings to jump between, or all jumps made.
        if self.headings.len() < 4 || i >= JUMPS.len() {
            e.scroll_frac = Some(0.0);
            return self.next_edit(0, now);
        }
        if i == 0 {
            e.scroll_frac = Some(0.0);
            return At::JumpFrom { i, until: now + STEP_PAUSE / 2 };
        }
        At::JumpFrom { i, until: now }
    }

    fn next_edit(&mut self, k: usize, now: Instant) -> At {
        match EDITS.get(k) {
            Some(l) => {
                self.label = (*l).into();
                At::Edit { k, until: now + STEP_PAUSE }
            }
            None => {
                self.label = "Relayout…".into();
                At::Relayout { until: now + STEP_PAUSE }
            }
        }
    }

    /// The card's body paragraphs that hold text, in order.
    fn body(&self, doc: &Doc) -> Vec<usize> {
        let texts: Vec<String> = self.sample.paras.iter().map(|p| p.iter().map(|r| r.0.as_str()).collect()).collect();
        (BODY..doc.paras.len()).filter(|&i| doc.paras[i].len() > 0).take(texts.len()).collect()
    }

    /// Where the marks with `code` go: each run's words, found in its
    /// paragraph after the condense.
    fn spans_for(&self, doc: &Doc, code: &str) -> Vec<(Pos, Pos)> {
        let mut out = Vec::new();
        for (para, runs) in self.body(doc).into_iter().zip(&self.sample.paras) {
            let text = doc.paras[para].text();
            let mut from = 0;
            for (run, codes) in runs.iter().filter(|r| !r.0.is_empty()) {
                let Some(at) = text[from..].find(run.as_str()).map(|i| i + from) else { continue };
                from = at + run.len();
                if codes.contains(code) {
                    let chars = |b: usize| text[..b].chars().count();
                    out.push((Pos::new(para, chars(at)), Pos::new(para, chars(from))));
                }
            }
        }
        out
    }

    fn edit(&self, k: usize, e: &mut Editor, (normal_pt, protect): (f32, bool)) -> bool {
        let text = |runs: &[(String, String)]| runs.iter().map(|r| r.0.as_str()).collect::<String>();
        let caret_after = |e: &mut Editor, i: usize| {
            e.sel = Selection::caret(Pos::new(i, e.doc.paras[i].len()));
            e.scroll_to_cursor = true;
        };
        let select_body = |e: &mut Editor| {
            if let (Some(&a), Some(&b)) = (self.body(&e.doc).first(), self.body(&e.doc).last()) {
                e.sel = Selection { anchor: Pos::new(a, 0), head: Pos::new(b, e.doc.paras[b].len()) };
                e.scroll_to_cursor = true;
            }
        };
        match k {
            0 => {
                e.insert_blocks_before(0, &[Para::text_para(Kind::Pocket, "Benchmark")]);
                caret_after(e, 0);
            }
            1 => e.insert_text(" — Pocket"),
            2 => {
                e.insert_blocks_before(1, &[Para::text_para(Kind::Tag, "Benchmark Tag")]);
                caret_after(e, 1);
            }
            3 => e.insert_text(" — Smith 2024"),
            4 => {
                e.insert_blocks_before(2, &[Para::text_para(Kind::Normal, &text(&self.sample.cite))]);
                caret_after(e, 2);
            }
            5 => {
                let mut at = 0;
                for (run, code) in &self.sample.cite {
                    let n = run.chars().count();
                    if code.contains('c') {
                        e.sel = Selection { anchor: Pos::new(2, at), head: Pos::new(2, at + n) };
                        e.toggle_evidence(Evidence::Cite);
                    }
                    at += n;
                }
            }
            6 => {
                // A messy fresh paste: blank lines between the paragraphs.
                let blank = || Para::text_para(Kind::Normal, "");
                let mut paras = Vec::new();
                for p in &self.sample.paras {
                    if !paras.is_empty() {
                        paras.extend([blank(), blank()]);
                    }
                    paras.push(Para::text_para(Kind::Normal, &text(p)));
                }
                e.insert_blocks_before(BODY, &paras);
                e.sel = Selection::caret(Pos::new(BODY, 0));
            }
            7 => {
                select_body(e);
                e.paragraph_integrity = true;
                return e.condense_cmd(CondenseMode::Default).is_none();
            }
            _ => {
                select_body(e);
                return e.shrink(ShrinkMode::Smart, normal_pt, protect).is_none();
            }
        }
        true
    }

    /// The pill in the corner while it runs.
    pub fn chip(&self, ctx: &egui::Context, still: bool) {
        egui::Area::new(egui::Id::new("bench-chip")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0)).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(20, 22, 26, 235)).corner_radius(100).inner_margin(egui::Margin::symmetric(13, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(9.0, 9.0), egui::Sense::hover());
                    let t = if still { 1.0 } else { ((ui.input(|i| i.time) / 0.9 * std::f64::consts::TAU).sin() * 0.5 + 0.5) as f32 };
                    ui.painter().circle_filled(r.center(), 4.5 * (0.85 + 0.3 * t), Color32::from_rgb(0, 255, 102).gamma_multiply(0.35 + 0.65 * t));
                    ui.label(RichText::new(format!("Benchmarking — {}", self.label)).size(13.6).color(Color32::from_rgb(0xea, 0xea, 0xea)));
                });
            });
        });
    }
}

const NOTES: [(&str, &str); 6] = [
    ("Score", "A 0–100 grade: frame-rate smoothness (weighted heaviest) plus the operation latencies, each scored against a fixed reference and blended. Higher is better — around 100 is a healthy, smooth machine. Most reliable for comparing runs on the same machine and display."),
    ("1% low FPS", "Frame rate during the worst 1% of frames (from the p99 frame time). A better gauge of perceived smoothness than the average — the slow frames are the ones you feel."),
    ("p99 frame time", "99% of frames were drawn at least this fast. Lower is smoother."),
    ("Jank frames", "Frames that took more than 1.5× the median frame time — the visible hitches during a scroll."),
    ("Relayout", "Time to lay out the entire document again and draw it; a proxy for the layout half of opening it."),
    ("Long tasks", "Frames that kept the app busy for more than 50 ms (they block input) over the whole run."),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Open,
    Close,
    Again,
}

/// The results card.
pub fn results_dialog(ctx: &egui::Context, r: &Results) -> Answer {
    let t = crate::chrome::tokens(ctx);
    let mut answer = Answer::Open;
    let screen = ctx.screen_rect();
    let w = 640.0_f32.min(screen.width() * 0.92) - 48.0;
    let frame = egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0_f32, t.divider)).corner_radius(12).inner_margin(egui::Margin { left: 24, right: 24, top: 20, bottom: 24 });
    let modal = egui::Modal::new(egui::Id::new("bench-results")).frame(frame).show(ctx, |ui| {
        ui.set_width(w);
        ui.label(crate::chrome::bold("Benchmark results").size(18.4).color(t.text));
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(crate::chrome::bold(&r.score.to_string()).size(51.2).color(t.accent));
            noted(ui, "SCORE", "Score", 11.2, t.text_muted, false);
        });
        ui.add_space(14.0);
        let ms = |v: f32| format!("{v} ms");
        egui::ScrollArea::vertical().max_height((screen.height() * 0.85 - 220.0).max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some((s, _)) = &r.scroll {
                section(ui, "Scroll", &[("Avg FPS", s.fps.to_string()), ("1% low FPS", s.low_fps.to_string()), ("p99 frame time", ms(s.p99_ms)), ("Jank frames", s.jank.to_string())]);
            }
            if r.jumps.is_empty() {
                section(ui, "Navigation", &[("Not run", "needs ≥4 headings".into())]);
            } else {
                let v = sorted(&r.jumps);
                section(ui, "Navigation", &[("Median jump", ms(pct(&v, 50.0))), ("p90 jump", ms(pct(&v, 90.0))), ("Jumps", v.len().to_string())]);
            }
            let edits: Vec<(&str, String)> = r.edits.iter().map(|(l, v)| (*l, v.map_or("—".into(), ms))).collect();
            section(ui, "Editing & card-cutting", &edits);
            section(ui, "Relayout", &[("Full document", r.relayout.map_or("—".into(), ms))]);
            section(ui, "Long tasks", &[("Count", r.long.len().to_string()), ("Total", ms(r.long.iter().sum::<f32>().round())), ("Longest", ms(r.long.iter().copied().fold(0.0, f32::max).round()))]);
            section(ui, "Document", &[("Headings", thousands(r.headings)), ("Cards", thousands(r.cards)), ("Characters", thousands(r.chars))]);
            if let Some((_, frames)) = r.scroll.as_ref().filter(|s| s.1.len() > 2) {
                graph(ui, frames);
            }
            rule(ui);
            ui.label(crate::chrome::bold("Notes").size(13.1).color(t.text));
            for (i, (label, text)) in NOTES.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.add_sized([14.0, 15.0], egui::Label::new(crate::chrome::bold(&(i + 1).to_string()).size(12.2).color(t.accent)));
                    ui.add(egui::Label::new(RichText::new(format!("{label} — {text}")).size(12.2).color(t.text_muted)).wrap());
                });
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("Self-reported by CardMirror's own renderer; frame rate is capped by your display's refresh rate.").size(11.5).color(t.text_muted)).wrap());
        });
        ui.add_space(16.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::chrome::primary_button(ui, "Close", true).clicked() {
                answer = Answer::Close;
            }
            if ui.button("Run again").clicked() {
                answer = Answer::Again;
            }
        });
    });
    if answer == Answer::Open && modal.should_close() { Answer::Close } else { answer }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn rule(ui: &mut egui::Ui) {
    let t = crate::chrome::tokens_ui(ui);
    ui.add_space(8.0);
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, t.divider));
    ui.add_space(8.0);
}

/// A label, with its footnote number raised after it if it has one.
fn noted(ui: &mut egui::Ui, text: &str, label: &str, size: f32, color: Color32, bold: bool) {
    let t = crate::chrome::tokens_ui(ui);
    let family = if bold { crate::chrome::bold_family() } else { egui::FontFamily::Proportional };
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: egui::FontId::new(size, family), color, ..Default::default() });
    if let Some(i) = NOTES.iter().position(|n| n.0 == label) {
        job.append(&(i + 1).to_string(), 2.0, egui::TextFormat { font_id: egui::FontId::new(size * 0.62, crate::chrome::bold_family()), color: t.accent, valign: egui::Align::TOP, ..Default::default() });
    }
    ui.label(job);
}

fn section(ui: &mut egui::Ui, title: &str, rows: &[(&str, String)]) {
    let t = crate::chrome::tokens_ui(ui);
    if title != "Scroll" {
        rule(ui);
    }
    noted(ui, title, title, 13.1, t.text, true);
    for (label, value) in rows {
        ui.horizontal(|ui| {
            noted(ui, label, label, 13.6, t.text_muted, false);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                ui.label(crate::chrome::bold(value).size(13.6).color(t.text));
            });
        });
    }
}

/// The worst frame of each stretch, so a hitch shows however long the run was.
fn worst(frames: &[f32], points: usize) -> Vec<f32> {
    let n = points.min(frames.len());
    let per = frames.len() as f32 / n as f32;
    (0..n).map(|i| frames[(i as f32 * per) as usize..(((i + 1) as f32 * per) as usize).min(frames.len())].iter().copied().fold(0.0, f32::max)).collect()
}

fn graph(ui: &mut egui::Ui, frames: &[f32]) {
    let t = crate::chrome::tokens_ui(ui);
    ui.add_space(16.0);
    ui.label(RichText::new("Scroll frame times (lower is smoother; line = 60 fps / 16.7 ms)").size(12.0).color(t.text_muted));
    let w = ui.available_width() - 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, w * 140.0 / 760.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, Color32::from_rgb(0x1b, 0x1d, 0x22));
    let series = worst(frames, w as usize);
    let max = series.iter().copied().fold(33.0, f32::max);
    let y = |ms: f32| rect.max.y - (ms / max) * (rect.height() - 8.0) - 4.0;
    p.extend(egui::Shape::dashed_line(&[pos2(rect.min.x, y(16.7)), pos2(rect.max.x, y(16.7))], Stroke::new(1.0_f32, Color32::from_rgb(0x3a, 0x7d, 0x44)), 4.0, 4.0));
    let step = rect.width() / (series.len() - 1).max(1) as f32;
    let points = series.iter().enumerate().map(|(i, ms)| pos2(rect.min.x + i as f32 * step, y(*ms))).collect();
    p.add(egui::Shape::line(points, Stroke::new(1.5_f32, Color32::from_rgb(0x7f, 0xd1, 0xff))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_times_become_the_rates_people_know() {
        let mut v = vec![10.0; 198];
        v.extend([40.0, 40.0]);
        let s = frame_stats(&v);
        assert_eq!((s.fps, s.low_fps, s.p99_ms, s.jank), (97, 100, 10.0, 2));
        v.push(40.0);
        assert_eq!(frame_stats(&v).low_fps, 25, "one more slow frame reaches the worst 1%");
        assert_eq!(frame_stats(&[]), FrameStats::default());
        assert_eq!(worst(&[1.0, 9.0, 2.0, 3.0], 2), [9.0, 3.0]);
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
    }

    #[test]
    fn a_smooth_quick_run_scores_100_and_slow_edits_cost_their_share() {
        let mut r = Results { scroll: Some((FrameStats { fps: 120, low_fps: 60, ..Default::default() }, vec![])), jumps: vec![90.0], edits: vec![("a", Some(300.0)), ("b", None)], relayout: Some(100.0), ..Default::default() };
        assert_eq!(score(&r), 100);
        r.edits = vec![("a", Some(1200.0))];
        assert_eq!(score(&r), 85);
        assert_eq!(score(&Results::default()), 0);
    }

    /// The whole run on a real editor, without a window: every step works, and
    /// the card comes out cut as the sample says.
    #[test]
    fn the_run_cuts_the_sample_card() {
        let mut paras = vec![Para::text_para(Kind::Normal, "loose text")];
        for i in 0..6 {
            paras.push(Para::text_para(Kind::Block, &format!("Block {i}")));
        }
        let doc = Doc::new(paras);
        let mut b = Bench::new(&doc, 0, 1, 2);
        assert_eq!((b.results.headings, b.results.cards), (6, 0));
        let mut e = Editor::new(doc, egui::Id::new("bench-test"));
        let mut now = Instant::now();
        for _ in 0..20_000 {
            if b.done() {
                break;
            }
            now += Duration::from_millis(16);
            b.tick(&mut e, now, (11.0, true));
        }
        assert!(b.done(), "stopped at {:?}", b.at);
        assert_eq!(b.results.edits.iter().map(|x| x.0).collect::<Vec<_>>(), EDITS);
        assert!(b.results.edits.iter().all(|x| x.1.is_some()), "{:?}", b.results.edits);
        assert_eq!(b.results.jumps.len(), 6);
        assert_eq!(e.doc.paras[0].text(), "Benchmark — Pocket");
        assert_eq!(e.doc.paras[1].text(), "Benchmark Tag — Smith 2024");
        let marked = |i: usize, f: &dyn Fn(&Marks) -> bool| e.doc.paras[i].runs.iter().filter(|r| f(&r.marks)).map(|r| r.text.as_str()).collect::<String>();
        let want = |i: usize, code: &str| b.sample.paras[i].iter().filter(|r| r.1.contains(code)).map(|r| r.0.as_str()).collect::<String>();
        for i in 0..b.sample.paras.len() {
            assert_eq!(marked(BODY + i, &|m| m.highlight.is_some()), want(i, "h"), "highlight in paragraph {i}");
        }
        assert_eq!(e.doc.paras[BODY + b.sample.paras.len()].text(), "loose text", "the blank lines are gone and what followed is untouched");
    }
}
