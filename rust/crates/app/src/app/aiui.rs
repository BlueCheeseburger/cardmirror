//! AI features in the editor (`src/editor/ai/*`): the settings, the edit
//! leases that hold a region while a model call is in flight, the working
//! tint and pill, and the commands that start a call and apply its answer
//! (Format Cite From Selection, Repair OCR/PDF Text, Repair Formatting).
//! The prompts, parsing and apply steps are `core::aicite` / `core::airepair`;
//! the network half is `crate::ai`.

use std::collections::BTreeSet;

use eframe::egui::{self, Id};
use serde::{Deserialize, Serialize};

use cardmirror_core::aicite::{self, AiCite};
use cardmirror_core::aiedit::Coordinator;
use cardmirror_core::airepair::{self, CardAnalysis, FormatPlan};
use cardmirror_core::edit::Pos;
use cardmirror_core::llm::*;
use cardmirror_core::model::{Doc, Para};

use super::{App, Tab};
use crate::ai::AiEvent;

/// Settings → AI (`aiFeaturesEnabled`, `aiProvider`, the keys, the model
/// overrides, `aiMaxTokens`, the cite prompt and its presets).
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct AiSettings {
    pub enabled: bool,
    /// "anthropic" (default), "openrouter" or "gemini".
    pub provider: String,
    pub anthropic_key: String,
    pub openrouter_key: String,
    pub gemini_key: String,
    pub openrouter_model: String,
    pub gemini_model: String,
    pub model_override: String,
    pub max_tokens: u32,
    /// Your own cite-creator prompt (empty = the built-in one).
    pub cite_prompt: String,
    /// Named prompts to switch between (`aiCitePromptPresets`, up to 12).
    pub cite_presets: Vec<(String, String)>,
    /// The preset in use (None = the built-in prompt).
    pub cite_active: Option<usize>,
    /// Translate: "auto" (default), "mymemory", "anthropic" (the AI provider) or "google".
    pub tr_provider: String,
    pub tr_target: String,
    pub tr_source: String,
    pub my_memory_email: String,
    pub google_key: String,
    /// Leave off the "TRANSLATION BY" marker.
    pub tr_no_marker: bool,
    /// Clod mode (`clodEnabled`) and its persona: name, pronouns ("he", "she", "they", "it" or "custom"),
    /// the custom set, your own activity lists per period (empty = built-in) and the period hours.
    pub clod_enabled: bool,
    pub persona_name: String,
    pub pronouns: String,
    pub custom_pronouns: cardmirror_core::clod::Pronouns,
    pub activities: [Vec<String>; 4],
    pub ranges: Vec<(u32, u32)>,
}

/// Per-tab lease bookkeeping.
#[derive(Default)]
pub struct Leases {
    pub co: Coordinator,
    /// The paragraphs as of the last frame the leases were reconciled with.
    snap: Vec<Para>,
    changes: u64,
    remote: u64,
}

/// What a call in flight will do with its answer.
pub(super) enum Work {
    /// `all`: one step of Reformat Every Cite.
    Cite { all: bool },
    Repair(Box<RepairState>),
    Format(Box<FormatState>),
    /// Image AI: alt text, or a table (`repair`: the second, text-only pass).
    Alt,
    Table { repair: bool },
}

struct RepairState {
    /// The leased region, edited here and written back once.
    mini: Doc,
    pass: u8,
    applied: usize,
    skipped: usize,
    cleaned: usize,
    first_returned: usize,
}

struct FormatState {
    mini: Doc,
    groups: Vec<Vec<usize>>,
    next: usize,
    results: Vec<(CardAnalysis, FormatPlan)>,
}

pub struct Task {
    call: u64,
    tab: u64,
    lease: u64,
    label: &'static str,
    work: Work,
    /// Characters of the reply streamed so far (shown in the pill).
    streamed: usize,
}

/// A Reformat Every Cite pass (`runReformatAllCites`).
struct Pass {
    tab: u64,
    /// The next paragraph to look at.
    cursor: usize,
    n: usize,
    total: usize,
    done: usize,
    failed: usize,
    skipped: usize,
    unstyled: usize,
    cancelled: bool,
    halted: bool,
    capped: bool,
    /// Failures since the last success; three end the pass.
    streak: usize,
}

const FAILURE_STREAK_LIMIT: usize = 3;

#[derive(Default)]
pub struct AiState {
    pub hub: crate::ai::AiHub,
    tasks: Vec<Task>,
    pass: Option<Pass>,
    /// The confirm dialog's cite count.
    confirm_all: Option<(u64, usize)>,
    pub tr: super::translate::TrState,
    pub ask: super::askai::AskState,
    pub clean: super::voiceclean::CleanState,
    pub image: super::imageai::ImageState,
    pub clod: super::clodui::ClodState,
}

/// A cite paragraph with something in it.
fn is_cite_para(p: &Para) -> bool {
    p.kind == cardmirror_core::model::Kind::Normal && p.has_cite() && !p.text().trim().is_empty()
}

fn today() -> (i32, u32, u32) {
    // Days since the epoch to a civil date (UTC is close enough for a prompt's "today").
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86400).unwrap_or(0) as i64;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((y + (m <= 2) as i64) as i32, m as u32, d as u32)
}

impl AiState {
    pub fn hub_call(&mut self, cfg: AiConfig, req: Request, temperature: Option<f64>, stream: bool, ctx: &egui::Context) -> u64 {
        self.hub.call(cfg, req, temperature, stream, ctx)
    }
}

impl App {
    /// The client's settings as they stand (the card cutter's key and model
    /// stand in until the AI section has its own).
    pub fn ai_config(&self) -> AiConfig {
        let s = &self.settings.ai;
        let provider = Provider::parse(&s.provider);
        AiConfig {
            enabled: s.enabled,
            provider,
            anthropic_key: if s.anthropic_key.trim().is_empty() { self.settings.anthropic_api_key.clone() } else { s.anthropic_key.clone() },
            openrouter_key: s.openrouter_key.clone(),
            gemini_key: s.gemini_key.clone(),
            openrouter_model: s.openrouter_model.clone(),
            gemini_model: s.gemini_model.clone(),
            model_override: if s.model_override.trim().is_empty() { self.settings.ai_model.clone() } else { s.model_override.clone() },
            max_tokens: s.max_tokens,
        }
    }

    /// `aiGateToast`: say why AI can't run, or let it.
    pub fn ai_gate(&mut self, ctx: &egui::Context) -> bool {
        match self.ai_config().blocked() {
            Some(m) => {
                self.say(m, ctx);
                false
            }
            None => true,
        }
    }

    fn cite_prompt_in_use(&self) -> String {
        let s = &self.settings.ai;
        let t = match s.cite_active.and_then(|i| s.cite_presets.get(i)) {
            Some((_, p)) if !p.trim().is_empty() => p.clone(),
            _ if s.cite_active.is_none() && !s.cite_prompt.trim().is_empty() => s.cite_prompt.clone(),
            _ => aicite::DEFAULT_AI_CITE_PROMPT.to_string(),
        };
        aicite::resolve_cite_prompt(&t, today())
    }

    /// `aiCitePromptDefault` / `aiCitePromptPresetN`.
    pub fn ai_cite_preset(&mut self, n: Option<usize>, ctx: &egui::Context) {
        match n {
            None => {
                self.settings.ai.cite_active = None;
                self.say("Cite prompt: built-in default", ctx);
            }
            Some(i) => match self.settings.ai.cite_presets.get(i).map(|p| p.0.clone()) {
                Some(name) => {
                    self.settings.ai.cite_active = Some(i);
                    self.say(format!("Cite prompt: {name}"), ctx);
                }
                None => self.say(format!("No cite-prompt preset {} \u{2014} add one under Settings \u{2192} AI.", i + 1), ctx),
            },
        }
    }

    /// Claim `[from, to]` of the active tab for a call; false (and a notice) when another call holds it.
    pub(super) fn ai_claim(&mut self, ti: usize, from: Pos, to: Pos, label: &str, ctx: &egui::Context) -> Option<u64> {
        let tab = &mut self.tabs[ti];
        let id = tab.leases.co.claim(from, to, label);
        match id {
            Some(_) => {
                tab.leases.snap = tab.editor.doc.paras.clone();
                tab.leases.changes = tab.editor.changes;
                tab.leases.remote = tab.editor.remote_gen;
            }
            None => self.say("Another AI edit is working on this selection \u{2014} try again in a moment.", ctx),
        }
        id
    }

    pub(super) fn ai_start(&mut self, ti: usize, work: Work, lease: u64, label: &'static str, req: Request, temperature: Option<f64>, ctx: &egui::Context) {
        let cfg = self.ai_config();
        let call = self.ai.hub.call(cfg, req, temperature, false, ctx);
        let tab = self.tabs[ti].uid;
        self.ai.tasks.push(Task { call, tab, lease, label, work, streamed: 0 });
    }

    fn selection_range(&self) -> (Pos, Pos) {
        let s = &self.tabs[self.active].editor.sel;
        (s.anchor.min(s.head), s.anchor.max(s.head))
    }

    // ------------------------------------------------------------ commands

    /// `aiCreateCite`.
    pub fn ai_create_cite(&mut self, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let (from, to) = self.selection_range();
        if from == to {
            self.say("Select some citation info first.", ctx);
            return;
        }
        let raw = self.tabs[self.active].editor.doc.text_in(from, to).trim().to_string();
        if raw.is_empty() {
            self.say("Selection has no text to format.", ctx);
            return;
        }
        let Some(lease) = self.ai_claim(self.active, from, to, "cite", ctx) else { return };
        let req = Request { system: Some(self.cite_prompt_in_use()), messages: vec![Message::user(raw)], ..Default::default() };
        self.ai_start(self.active, Work::Cite { all: false }, lease, "Formatting the cite", req, None, ctx);
    }

    /// `repairText`.
    pub fn ai_repair_text(&mut self, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let (from, to) = self.selection_range();
        if from == to {
            self.say("Select the text to repair first.", ctx);
            return;
        }
        let doc = &self.tabs[self.active].editor.doc;
        let mut mini = Doc::new(doc.slice(from, to));
        if airepair::flatten(&mini.paras).text.iter().all(|c| c.is_whitespace()) {
            self.say("Selection has no text to repair.", ctx);
            return;
        }
        let Some(lease) = self.ai_claim(self.active, from, to, "repair-text", ctx) else { return };
        // Pass 0, no model: fold the PDF-extraction whitespace artifacts.
        let ws = airepair::exotic_whitespace_fixes(&mini.paras);
        let cleaned: usize = ws.iter().map(|f| if f.to.para == f.from.para { f.to.offset - f.from.offset } else { 1 }).sum();
        airepair::apply_located(&mut mini, &ws);
        let st = RepairState { mini, pass: 1, applied: 0, skipped: 0, cleaned, first_returned: 0 };
        self.repair_request(st, lease, ctx);
    }

    fn repair_request(&mut self, st: RepairState, lease: u64, ctx: &egui::Context) {
        let text: String = airepair::flatten(&st.mini.paras).text.into_iter().collect();
        let req = Request {
            system: Some(airepair::DEFAULT_REPAIR_PROMPT.to_string()),
            messages: vec![Message::user(text)],
            // A long OCR'd card can need dozens of fixes, each carrying context.
            max_tokens: Some(16000),
            ..Default::default()
        };
        self.ai_start(self.active, Work::Repair(Box::new(st)), lease, "Repairing the text", req, Some(0.0), ctx);
    }

    /// `repairFormatting`.
    pub fn ai_repair_formatting(&mut self, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let (from, to) = self.selection_range();
        if from == to {
            self.say("Select the body text whose formatting needs repair.", ctx);
            return;
        }
        let mini = Doc::new(self.tabs[self.active].editor.doc.slice(from, to));
        let blocks = airepair::collect_body_blocks(&mini.paras);
        if blocks.is_empty() {
            self.say("Formatting repair works on body paragraphs \u{2014} not tags, cites, or headings.", ctx);
            return;
        }
        let groups = airepair::group_blocks_by_card(&mini, &blocks);
        let Some(lease) = self.ai_claim(self.active, from, to, "repair-formatting", ctx) else { return };
        let st = FormatState { mini, groups, next: 0, results: Vec::new() };
        self.format_next(st, lease, ctx);
    }

    /// Ask about the next card with something to analyze, or write the lot.
    fn format_next(&mut self, mut st: FormatState, lease: u64, ctx: &egui::Context) {
        while st.next < st.groups.len() {
            let a = airepair::analyze_card(&st.mini, &st.groups[st.next]);
            if a.runs.is_empty() {
                st.next += 1;
                continue;
            }
            let req = Request {
                system: Some(airepair::DEFAULT_FORMAT_REPAIR_PROMPT.to_string()),
                messages: vec![Message::user(airepair::build_card_request(&a))],
                max_tokens: Some(4096),
                ..Default::default()
            };
            st.results.push((a, FormatPlan::default()));
            self.ai_start(self.active, Work::Format(Box::new(st)), lease, "Repairing the formatting", req, Some(0.0), ctx);
            return;
        }
        self.finish_format(st, lease, ctx);
    }

    fn finish_format(&mut self, mut st: FormatState, lease: u64, ctx: &egui::Context) {
        let mut touched = 0;
        for (a, plan) in &st.results {
            touched += airepair::apply_format_plan(&mut st.mini, a, plan).len();
        }
        if touched == 0 {
            self.ai_release(lease);
            self.say("Formatting already matches the scheme \u{2014} nothing to change.", ctx);
            return;
        }
        let blocks: usize = st.results.iter().map(|(a, _)| a.blocks.len()).sum();
        let cards = st.groups.len();
        let msg = format!("Repaired formatting in {blocks} paragraph{}{}.", if blocks == 1 { "" } else { "s" }, if cards > 1 { format!(" across {cards} cards") } else { String::new() });
        if self.ai_write_region(lease, &st.mini.paras, ctx) {
            self.say(msg, ctx);
        }
    }

    // --------------------------------------------------------------- apply

    pub(super) fn ai_release(&mut self, lease: u64) {
        for t in &mut self.tabs {
            t.leases.co.release(lease);
        }
    }

    /// Replace the leased region with `paras`, as one undo step. False (with
    /// a notice) when the region is gone.
    fn ai_write_region(&mut self, lease: u64, paras: &[Para], ctx: &egui::Context) -> bool {
        let found = self.tabs.iter().position(|t| t.leases.co.region(lease).is_some());
        let Some(ti) = found else {
            self.say("The selected text is no longer in the document.", ctx);
            return false;
        };
        let tab = &mut self.tabs[ti];
        let (a, b) = tab.leases.co.region(lease).unwrap();
        tab.leases.co.release(lease);
        tab.editor.ai_write(|d| {
            d.delete(a, b);
            d.insert_slice(a, paras);
        });
        tab.editor.sel = cardmirror_core::Selection::caret(tab.editor.doc.clamp(a));
        true
    }

    /// Drain finished calls and apply them; reconcile leases with edits; draw
    /// the tint and the pill. Runs every frame.
    pub fn ai_frame(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.ai.hub.rx.try_recv() {
            match ev {
                AiEvent::Partial(id, s) => {
                    if self.ask_partial(id, s.clone()) {
                        continue;
                    }
                    if self.panel_partial(id, s.clone()) {
                        continue;
                    }
                    if let Some(t) = self.ai.tasks.iter_mut().find(|t| t.call == id) {
                        t.streamed = s.chars().count();
                    }
                }
                AiEvent::Done(id, res) => {
                    if self.clean_owns(id) {
                        self.clean_done(id, res, ctx);
                        continue;
                    }
                    if self.ask_owns(id) {
                        self.ask_done(id, res, ctx);
                        continue;
                    }
                    if self.translate_owns(id) {
                        self.translate_done(res, ctx);
                        continue;
                    }
                    if self.panel_owns(id) {
                        self.panel_done(id, res, ctx);
                        continue;
                    }
                    let Some(i) = self.ai.tasks.iter().position(|t| t.call == id) else { continue };
                    let task = self.ai.tasks.remove(i);
                    self.ai_done(task, res, ctx);
                }
            }
        }
        self.translate_frame(ctx);
        self.ask_frame(ctx);
        self.clean_frame(ctx);
        self.image_frame(ctx);
        self.clod_dialog(ctx);
        self.ai_reconcile(ctx);
        self.cite_all_ui(ctx);
        let now = ctx.input(|i| i.time);
        for t in &mut self.tabs {
            // Tell partners what our AI calls hold ("AI is editing here"), every couple of seconds.
            if let Some(h) = t.collab.as_mut() {
                let ranges = t.leases.co.ranges();
                let due = h.lease_sent.map_or(true, |at| at.elapsed() >= std::time::Duration::from_secs(2));
                if !ranges.is_empty() && due {
                    let _ = h.tx.send(crate::collab::ToWorker::Lease(ranges));
                    h.lease_sent = Some(std::time::Instant::now());
                } else if ranges.is_empty() && h.lease_sent.is_some() {
                    let _ = h.tx.send(crate::collab::ToWorker::Lease(Vec::new()));
                    h.lease_sent = None;
                }
            }
            t.editor.ai_ranges = t.leases.co.ranges().into_iter().map(|(a, b, _)| (a, b)).collect();
            if t.editor.ai_flash_until > now {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if !self.ai.tasks.is_empty() {
            let label = match &self.ai.pass {
                Some(p) if self.ai.tasks[0].label == "Reformatting cites" => format!("{} \u{b7} Esc to stop", self.in_flight(&format!("Reformatting cite {} of {}", p.n, p.total))),
                _ => self.in_flight(self.ai.tasks[0].label),
            };
            let n = self.ai.tasks.len();
            egui::Area::new(Id::new("ai-pill")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -72.0]).show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if n > 1 { format!("{label}\u{2026} (+{} more)", n - 1) } else { format!("{label}\u{2026}") });
                    });
                });
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Edits outside a lease shift it; an edit inside one is put back and
    /// the region flashed; a collaborator's edit inside releases it.
    fn ai_reconcile(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let mut refused = false;
        for t in &mut self.tabs {
            refused |= reconcile(t, now);
        }
        if refused {
            self.say("An AI edit is working on that text \u{2014} it will be free in a moment.", ctx);
        }
    }

    pub(super) fn ai_fail(&mut self, label: &str, lease: u64, e: LlmError) {
        self.ai_release(lease);
        self.status = Some((format!("{label} failed: {e}"), f64::MAX));
    }

    fn ai_done(&mut self, task: Task, res: Result<Reply, LlmError>, ctx: &egui::Context) {
        let Task { tab, lease, work, .. } = task;
        if !self.tabs.iter().any(|t| t.uid == tab) {
            self.ai.pass = None;
            return;
        }
        match work {
            Work::Alt => self.alt_done(res, lease, ctx),
            Work::Table { repair } => self.table_done(res, repair, lease, ctx),
            Work::Cite { all: true } => self.cite_all_done(res, lease, ctx),
            Work::Cite { all: false } => {
                let reply = match res {
                    Ok(r) => r,
                    Err(e) => return self.ai_fail("Create Cite", lease, e),
                };
                let cite: AiCite = match aicite::parse_cite_response(&reply.text) {
                    Ok(c) => c,
                    Err(e) => {
                        self.ai_release(lease);
                        self.status = Some((format!("Create Cite failed: {e}"), f64::MAX));
                        return;
                    }
                };
                let Some(ti) = self.tabs.iter().position(|t| t.leases.co.region(lease).is_some()) else {
                    self.say("Cite: the selected text is no longer in the document.", ctx);
                    return;
                };
                let (a, b) = self.tabs[ti].leases.co.region(lease).unwrap();
                self.tabs[ti].leases.co.release(lease);
                let ed = &mut self.tabs[ti].editor;
                let applied = ed.ai_write(|d| aicite::apply_cite(d, a, b, &cite));
                ed.sel = cardmirror_core::Selection::caret(applied.caret);
                if let Some(n) = aicite::unstyled_notice(&cite, applied.marked) {
                    self.say(n, ctx);
                }
            }
            Work::Repair(mut st) => {
                let reply = match res {
                    Ok(r) => r,
                    Err(e) => return self.repair_abort(*st, lease, "Repair text", e.to_string(), ctx),
                };
                if reply.stop_reason.as_deref() == Some("max_tokens") {
                    return self.repair_abort(*st, lease, "Repair text", "The fix list was too long for one pass \u{2014} select a smaller region and repair it in parts.".into(), ctx);
                }
                let fixes = match airepair::parse_repair_response(&reply.text) {
                    Ok(f) => f,
                    Err(e) => return self.repair_abort(*st, lease, "Repair text", e, ctx),
                };
                let flat = airepair::flatten(&st.mini.paras);
                let out = airepair::locate_fixes(&flat, &fixes);
                st.skipped += out.skipped;
                st.applied += out.located.len();
                airepair::apply_located(&mut st.mini, &out.located);
                if st.pass == 1 {
                    st.first_returned = fixes.len();
                }
                // A second pass only when the first found errors (a single read can miss one).
                if st.pass == 1 && st.first_returned > 0 {
                    st.pass = 2;
                    return self.repair_request(*st, lease, ctx);
                }
                self.repair_finish(*st, lease, ctx);
            }
            Work::Format(mut st) => {
                let reply = match res {
                    Ok(r) => r,
                    Err(e) => return self.ai_fail("Repair formatting", lease, e),
                };
                if reply.stop_reason.as_deref() == Some("max_tokens") {
                    self.ai_release(lease);
                    self.status = Some(("Repair formatting failed: The formatting plan was cut off \u{2014} try a smaller selection.".into(), f64::MAX));
                    return;
                }
                let known: BTreeSet<String> = st.results.last().map(|(a, _)| a.signatures.keys().cloned().collect()).unwrap_or_default();
                match airepair::parse_format_response(&reply.text, &known) {
                    Ok((plan, dropped, warnings)) => {
                        for m in dropped.iter().chain(warnings.iter()) {
                            eprintln!("[repair-fmt] {m}");
                        }
                        if let Some(last) = st.results.last_mut() {
                            last.1 = plan;
                        }
                    }
                    Err(e) => {
                        self.ai_release(lease);
                        self.status = Some((format!("Repair formatting failed: {e}"), f64::MAX));
                        return;
                    }
                }
                st.next += 1;
                self.format_next(*st, lease, ctx);
            }
        }
    }

    /// A failed pass keeps whatever already landed (one undo step) before saying so.
    fn repair_abort(&mut self, st: RepairState, lease: u64, label: &str, msg: String, ctx: &egui::Context) {
        if st.applied > 0 || st.cleaned > 0 {
            self.ai_write_region(lease, &st.mini.paras, ctx);
        } else {
            self.ai_release(lease);
        }
        self.status = Some((format!("{label} failed: {msg}"), f64::MAX));
    }

    fn repair_finish(&mut self, st: RepairState, lease: u64, ctx: &egui::Context) {
        if st.applied == 0 && st.cleaned == 0 {
            self.ai_release(lease);
            self.say(if st.first_returned == 0 { "No OCR errors found." } else { "Could not place any of the suggested fixes." }, ctx);
            return;
        }
        let mut parts: Vec<String> = Vec::new();
        if st.applied > 0 {
            parts.push(format!("Repaired {} {}", st.applied, if st.applied == 1 { "spot" } else { "spots" }));
        }
        if st.cleaned > 0 {
            parts.push(format!("{} {} stray whitespace {}", if st.applied > 0 { "normalized" } else { "Normalized" }, st.cleaned, if st.cleaned == 1 { "character" } else { "characters" }));
        }
        let msg = parts.join(", ") + &if st.skipped > 0 { format!(" ({} couldn't be placed)", st.skipped) } else { String::new() } + ".";
        if self.ai_write_region(lease, &st.mini.paras, ctx) {
            self.say(msg, ctx);
        }
    }
}

impl App {
    /// `reformatAllCites`: confirm, then one cite at a time.
    pub fn ai_reformat_all(&mut self, ctx: &egui::Context) {
        if self.ai.pass.is_some() || self.ai.confirm_all.is_some() {
            self.say("A cite reformat pass is already running.", ctx);
            return;
        }
        if !self.ai_gate(ctx) {
            return;
        }
        let tab = &self.tabs[self.active];
        let total = tab.editor.doc.paras.iter().filter(|p| is_cite_para(p)).count();
        if total == 0 {
            self.say("No cites in this document.", ctx);
            return;
        }
        self.ai.confirm_all = Some((tab.uid, total));
    }

    fn cite_all_ui(&mut self, ctx: &egui::Context) {
        if let Some((uid, total)) = self.ai.confirm_all {
            let mut choice = None;
            let s = if total == 1 { "" } else { "s" };
            egui::Window::new("Reformat every cite with AI?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(format!("{total} cite{s} in this document will be sent to the AI one at a time and rewritten in place."));
                ui.label(format!("That is {total} model request{s}, so it costs {total} call{s} against your API key and can take a while. Each cite is its own undo step, and Escape stops the pass."));
                ui.horizontal(|ui| {
                    if ui.button(format!("Reformat {total} cite{s}")).clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(false);
                    }
                });
            });
            if let Some(go) = choice {
                self.ai.confirm_all = None;
                if go {
                    self.ai.pass = Some(Pass { tab: uid, cursor: 0, n: 0, total, done: 0, failed: 0, skipped: 0, unstyled: 0, cancelled: false, halted: false, capped: false, streak: 0 });
                    self.cite_all_next(ctx);
                }
            }
        }
        if let Some(p) = self.ai.pass.as_mut() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !p.cancelled {
                p.cancelled = true;
            }
        }
    }

    /// Start the next cite, or end the pass and say how it went.
    fn cite_all_next(&mut self, ctx: &egui::Context) {
        loop {
            let Some(p) = self.ai.pass.as_mut() else { return };
            let ti = self.tabs.iter().position(|t| t.uid == p.tab);
            let target = ti.and_then(|ti| {
                let paras = &self.tabs[ti].editor.doc.paras;
                (p.cursor..paras.len()).find(|&i| is_cite_para(&paras[i])).map(|i| (ti, i))
            });
            let stop = p.cancelled || p.streak >= FAILURE_STREAK_LIMIT || target.is_none();
            if p.streak >= FAILURE_STREAK_LIMIT {
                p.halted = true;
            }
            let Some((ti, i)) = target.filter(|_| !stop) else {
                return self.cite_all_finish(ctx);
            };
            p.cursor = i + 1;
            // The confirm authorized exactly `total` requests; cites pasted in mid-run are left alone.
            if p.n >= p.total {
                p.capped = true;
                return self.cite_all_finish(ctx);
            }
            p.n += 1;
            let doc = &self.tabs[ti].editor.doc;
            let (from, to) = (Pos::new(i, 0), Pos::new(i, doc.paras[i].len()));
            let text = doc.paras[i].text().trim().to_string();
            match self.ai_claim(ti, from, to, "cite", ctx) {
                Some(lease) => {
                    let req = Request { system: Some(self.cite_prompt_in_use()), messages: vec![Message::user(text)], ..Default::default() };
                    self.ai_start(ti, Work::Cite { all: true }, lease, "Reformatting cites", req, None, ctx);
                    return;
                }
                None => {
                    if let Some(p) = self.ai.pass.as_mut() {
                        p.skipped += 1;
                    }
                }
            }
        }
    }

    fn cite_all_done(&mut self, res: Result<Reply, LlmError>, lease: u64, ctx: &egui::Context) {
        let mut fatal = false;
        let outcome = match res {
            Ok(r) => aicite::parse_cite_response(&r.text).map_err(|e| (e, false)),
            Err(e) => {
                fatal = matches!(e.kind, Kind::Auth | Kind::Model);
                if fatal {
                    self.status = Some((format!("Reformat cites failed: {e}"), f64::MAX));
                }
                Err((e.message, fatal))
            }
        };
        let mut unstyled = false;
        let mut end_para = None;
        let ok = match outcome {
            Ok(cite) => match self.tabs.iter().position(|t| t.leases.co.region(lease).is_some()) {
                Some(ti) => {
                    let (a, b) = self.tabs[ti].leases.co.region(lease).unwrap();
                    self.tabs[ti].leases.co.release(lease);
                    let applied = self.tabs[ti].editor.ai_write(|d| aicite::apply_cite(d, a, b, &cite));
                    unstyled = aicite::unstyled_notice(&cite, applied.marked).is_some();
                    end_para = Some(applied.caret.para.max(a.para));
                    true
                }
                None => false,
            },
            Err((e, _)) => {
                eprintln!("[cite-all] cite failed: {e}");
                false
            }
        };
        if !ok {
            // Re-read the cursor from the live lease so a failed cite can't leave it behind.
            if let Some(r) = self.tabs.iter().find_map(|t| t.leases.co.region(lease)) {
                if let Some(p) = self.ai.pass.as_mut() {
                    p.cursor = p.cursor.max(r.1.para + 1);
                }
            }
            self.ai_release(lease);
        }
        if let Some(p) = self.ai.pass.as_mut() {
            if ok {
                p.done += 1;
                p.streak = 0;
                p.unstyled += unstyled as usize;
                if let Some(e) = end_para {
                    p.cursor = p.cursor.max(e + 1);
                }
            } else {
                p.failed += 1;
                p.streak += 1;
                if fatal {
                    p.halted = true;
                    p.cancelled = true;
                }
            }
        }
        self.cite_all_next(ctx);
    }

    fn cite_all_finish(&mut self, ctx: &egui::Context) {
        let Some(p) = self.ai.pass.take() else { return };
        let mut parts = vec![format!("Reformatted {} of {} cite{}", p.done, p.total, if p.total == 1 { "" } else { "s" })];
        if p.failed > 0 {
            parts.push(format!("{} failed", p.failed));
        }
        if p.skipped > 0 {
            parts.push(format!("{} skipped (busy)", p.skipped));
        }
        if p.unstyled > 0 {
            parts.push(format!("{} left unstyled \u{2014} F8 the author/date", p.unstyled));
        }
        if p.halted {
            parts.push("stopped after repeated failures".into());
        }
        if p.capped {
            parts.push("cites added during the run were left alone".into());
        }
        if p.cancelled && !p.halted {
            parts.push("stopped".into());
        }
        let msg = parts.join(" \u{b7} ") + ".";
        self.status = Some((msg, ctx.input(|i| i.time) + 14.0));
    }

    /// Settings → AI.
    pub fn ai_settings_ui(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings.ai;
        ui.checkbox(&mut s.enabled, "Turn on AI features (Format Cite, Repair Text, Repair Formatting, Reformat Every Cite)");
        ui.label("Your text is sent to the provider you pick, with your own key. Nothing is sent until you run an AI command.");
        ui.horizontal(|ui| {
            ui.label("Provider");
            for (k, l) in [("anthropic", "Anthropic"), ("openrouter", "OpenRouter"), ("gemini", "Gemini")] {
                ui.radio_value(&mut s.provider, k.to_string(), l);
            }
        });
        let provider = Provider::parse(&s.provider);
        let (key, model, hint) = match provider {
            Provider::Anthropic => (&mut s.anthropic_key, &mut s.model_override, DEFAULT_MODEL),
            Provider::OpenRouter => (&mut s.openrouter_key, &mut s.openrouter_model, "anthropic/claude-sonnet-4.6"),
            Provider::Gemini => (&mut s.gemini_key, &mut s.gemini_model, DEFAULT_GEMINI_MODEL),
        };
        ui.horizontal(|ui| {
            ui.label(format!("{} API key", provider.name()));
            ui.add(egui::TextEdit::singleline(key).password(true).desired_width(240.0));
        });
        ui.horizontal(|ui| {
            ui.label("Model");
            ui.add(egui::TextEdit::singleline(model).hint_text(hint).desired_width(240.0));
        });
        ui.horizontal(|ui| {
            ui.label("Max reply tokens");
            let mut n = s.max_tokens.max(MIN_MAX_TOKENS);
            if ui.add(egui::DragValue::new(&mut n).range(MIN_MAX_TOKENS..=64000).speed(256.0)).changed() {
                s.max_tokens = n;
            }
        });
        ui.separator();
        ui.label("Cite prompt (empty = the built-in one)");
        ui.add(egui::TextEdit::multiline(&mut s.cite_prompt).desired_rows(3).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            ui.label("Presets");
            if ui.selectable_label(s.cite_active.is_none(), "Built-in / above").clicked() {
                s.cite_active = None;
            }
            for i in 0..s.cite_presets.len() {
                if ui.selectable_label(s.cite_active == Some(i), s.cite_presets[i].0.clone()).clicked() {
                    s.cite_active = Some(i);
                }
            }
        });
        let mut remove = None;
        for (i, (name, text)) in s.cite_presets.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(name).desired_width(120.0).hint_text("name"));
                ui.add(egui::TextEdit::singleline(text).desired_width(280.0).hint_text("prompt"));
                if ui.small_button("\u{2715}").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            s.cite_presets.remove(i);
            s.cite_active = match s.cite_active {
                Some(a) if a == i => None,
                Some(a) if a > i => Some(a - 1),
                o => o,
            };
        }
        if s.cite_presets.len() < aicite::MAX_CITE_PROMPT_PRESETS && ui.button("Add preset").clicked() {
            let n = s.cite_presets.len() + 1;
            s.cite_presets.push((format!("Preset {n}"), s.cite_prompt.clone()));
        }
        ui.separator();
        self.translate_settings_ui(ui);
        self.clod_settings_ui(ui);
    }
}

/// One tab's leases against what happened to its document since the last
/// frame. True when an edit inside a lease was refused.
fn reconcile(t: &mut Tab, now: f64) -> bool {
    if t.leases.co.is_empty() || (t.editor.changes == t.leases.changes && t.editor.remote_gen == t.leases.remote) {
        return false;
    }
    let mut refused = false;
    let before = t.leases.co.leases.clone();
    let rm = t.leases.co.remap(&t.leases.snap, &t.editor.doc.paras);
    if !rm.touched.is_empty() {
        if t.editor.remote_gen != t.leases.remote {
            t.leases.co.release_touched(&rm.touched);
        } else {
            let flash: Vec<(Pos, Pos)> = before.iter().filter(|l| rm.touched.contains(&l.id)).map(|l| (l.from, l.to)).collect();
            t.leases.co.leases = before;
            t.editor.refuse_edit(t.leases.snap.clone());
            t.editor.ai_flash = flash;
            t.editor.ai_flash_until = now + 1.2;
            refused = true;
        }
    }
    t.leases.snap = t.editor.doc.paras.clone();
    t.leases.changes = t.editor.changes;
    t.leases.remote = t.editor.remote_gen;
    refused
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use cardmirror_core::model::Kind;

    fn tab(lines: &[&str]) -> Tab {
        let doc = Doc::new(lines.iter().map(|s| Para::text_para(Kind::Normal, s)).collect());
        Tab::new(Editor::new(doc, Id::new("t")), None, crate::app::Format::Cmir, "t".into(), 1, false)
    }

    fn lease(t: &mut Tab, from: Pos, to: Pos) -> u64 {
        let id = t.leases.co.claim(from, to, "test").unwrap();
        t.leases.snap = t.editor.doc.paras.clone();
        t.leases.changes = t.editor.changes;
        t.leases.remote = t.editor.remote_gen;
        id
    }

    #[test]
    fn an_edit_outside_the_region_shifts_it() {
        let mut t = tab(&["one", "two", "three"]);
        let id = lease(&mut t, Pos::new(1, 0), Pos::new(1, 3));
        t.editor.sel = cardmirror_core::Selection::caret(Pos::new(0, 3));
        t.editor.insert_text("!");
        assert!(!reconcile(&mut t, 0.0));
        assert_eq!(t.leases.co.region(id), Some((Pos::new(1, 0), Pos::new(1, 3))));
        // A paragraph added above moves it down.
        t.editor.sel = cardmirror_core::Selection::caret(Pos::new(0, 0));
        t.editor.insert_text("\n");
        assert!(!reconcile(&mut t, 0.0));
        assert_eq!(t.leases.co.region(id), Some((Pos::new(2, 0), Pos::new(2, 3))));
    }

    #[test]
    fn an_edit_inside_the_region_is_put_back() {
        let mut t = tab(&["one", "two", "three"]);
        let id = lease(&mut t, Pos::new(1, 0), Pos::new(1, 3));
        t.editor.sel = cardmirror_core::Selection::caret(Pos::new(1, 1));
        t.editor.insert_text("X");
        assert_eq!(t.editor.doc.paras[1].text(), "tXwo");
        assert!(reconcile(&mut t, 5.0));
        assert_eq!(t.editor.doc.paras[1].text(), "two");
        assert!(t.leases.co.region(id).is_some());
        assert_eq!(t.editor.ai_flash.len(), 1);
    }

    #[test]
    fn a_collaborators_edit_inside_releases_the_lease() {
        let mut t = tab(&["one", "two"]);
        let id = lease(&mut t, Pos::new(1, 0), Pos::new(1, 3));
        let mut d = t.editor.doc.clone();
        d.paras[1] = Para::text_para(Kind::Normal, "twelve");
        t.editor.apply_remote(d);
        assert!(!reconcile(&mut t, 0.0));
        assert!(t.leases.co.region(id).is_none());
        assert_eq!(t.editor.doc.paras[1].text(), "twelve");
    }

    #[test]
    fn writing_the_region_is_one_undo_step() {
        let mut t = tab(&["keep", "fix me", "keep"]);
        let (a, b) = (Pos::new(1, 0), Pos::new(1, 6));
        let slice = vec![Para::text_para(Kind::Normal, "fixed")];
        t.editor.ai_write(|d| {
            d.delete(a, b);
            d.insert_slice(a, &slice);
        });
        assert_eq!(t.editor.doc.paras.iter().map(|p| p.text()).collect::<Vec<_>>(), ["keep", "fixed", "keep"]);
        t.editor.undo();
        assert_eq!(t.editor.doc.paras[1].text(), "fix me");
    }
}
