//! Cross-Ex Practice and Card Credibility (`ai-panel-ui.ts`,
//! `card-deep-dive-ui.ts`): a side panel that writes the questions an
//! opponent would ask, drills trap questions, and scores each card from its
//! tag and cite, with a follow-up conversation about any one score.
//! What goes to the model and how replies are read is `core::aipanel`.

use std::collections::{BTreeSet, HashMap, HashSet};

use eframe::egui::{self, text::LayoutJob, Color32, RichText, TextFormat};

use cardmirror_core::aimd::{self, Block, Span};
use cardmirror_core::aipanel::*;
use cardmirror_core::edit::Pos;
use cardmirror_core::llm::*;

use super::App;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    CrossEx,
    Cred,
}

/// What a call in flight is for.
enum Call {
    Questions { cards: Vec<CardInfo>, key: String },
    More { seed: String, cards: Vec<CardInfo>, key: String, forced: Option<Side> },
    Traps { key: String },
    Grade { trap: usize },
    Score { batch: Vec<CardInfo>, no: usize },
    Deep { key: String, tag: String },
}

struct Pending {
    call: Call,
    req: Request,
    lite: bool,
    attempt: u8,
    /// The text streamed so far.
    partial: String,
}

struct Drill {
    index: usize,
    answer: String,
    grade: Option<(TrapVerdict, String)>,
    revealed: bool,
}

struct ScoreRun {
    key: String,
    fingerprint: String,
    cards: Vec<CardInfo>,
    at: usize,
    scores: Vec<CredScore>,
    batches: Vec<ScoreBatch>,
    failed: usize,
    count: usize,
    first_error: Option<String>,
}

struct Deep {
    key: String,
    score: CredScore,
    exchange: ScoreBatch,
    turns: Vec<ChatTurn>,
    input: String,
    tag_para: Option<usize>,
}

#[derive(Default)]
pub struct Panels {
    mode: Option<Mode>,
    /// Scope: the cards' keys and a label ("" = the whole document).
    scope: Vec<String>,
    scope_label: String,
    store: PanelStore,
    loaded: bool,
    revealed: HashSet<String>,
    expanded: HashSet<String>,
    drill: Option<Drill>,
    calls: HashMap<u64, Pending>,
    busy_note: String,
    run: Option<ScoreRun>,
    deep: Option<Deep>,
    confirm_trim: Option<usize>,
}

fn store_path() -> Option<std::path::PathBuf> {
    crate::quick_cards::library_path().and_then(|p| p.parent().map(|d| d.join("ai-panels.json")))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn today() -> (i32, u32, u32) {
    let days = (now_ms() / 86_400_000) as i64;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m as u32, d as u32)
}

/// A line of spans as one laid-out label.
fn spans(ui: &mut egui::Ui, parts: &[Span], size: f32) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    push_spans(ui, &mut job, parts, size);
    ui.label(job);
}

fn push_spans(ui: &egui::Ui, job: &mut LayoutJob, parts: &[Span], size: f32) {
    let body = ui.visuals().text_color();
    let strong = ui.visuals().strong_text_color();
    for s in parts {
        let fmt = TextFormat {
            font_id: if s.code { egui::FontId::monospace(size) } else { egui::FontId::proportional(size) },
            color: if s.bold { strong } else { body },
            italics: s.italic,
            strikethrough: if s.strike { egui::Stroke::new(1.0, body) } else { egui::Stroke::NONE },
            background: if s.code { ui.visuals().code_bg_color } else { Color32::TRANSPARENT },
            underline: if s.bold { egui::Stroke::new(0.6, strong.gamma_multiply(0.6)) } else { egui::Stroke::NONE },
            ..Default::default()
        };
        job.append(&s.text, 0.0, fmt);
    }
}

fn markdown(ui: &mut egui::Ui, src: &str) {
    for b in aimd::blocks(src) {
        match b {
            Block::Heading(level, h) => {
                let size = 18.0 - (level.min(4) as f32 - 1.0) * 1.5;
                let h: Vec<Span> = h.into_iter().map(|s| Span { bold: true, ..s }).collect();
                ui.add_space(4.0);
                spans(ui, &h, size);
            }
            Block::Para(lines) => {
                let mut job = LayoutJob::default();
                job.wrap.max_width = ui.available_width();
                for (k, l) in lines.iter().enumerate() {
                    if k > 0 {
                        job.append("\n", 0.0, TextFormat::default());
                    }
                    push_spans(ui, &mut job, l, 14.0);
                }
                ui.label(job);
            }
            Block::List { ordered, start, items } => {
                for (k, it) in items.iter().enumerate() {
                    let mark = if ordered { format!("{}.", start + k) } else { "\u{2022}".to_string() };
                    ui.horizontal_top(|ui| {
                        ui.label(mark);
                        ui.vertical(|ui| {
                            spans(ui, &it.text, 14.0);
                            for c in &it.children {
                                ui.horizontal_top(|ui| {
                                    ui.add_space(12.0);
                                    ui.label(if ordered { "\u{2013}" } else { "\u{25E6}" });
                                    spans(ui, c, 14.0);
                                });
                            }
                        });
                    });
                }
            }
            Block::Quote(lines) => {
                ui.horizontal_top(|ui| {
                    ui.colored_label(Color32::GRAY, "\u{2502}");
                    ui.vertical(|ui| {
                        for l in &lines {
                            spans(ui, l, 14.0);
                        }
                    });
                });
            }
            Block::Rule => {
                ui.separator();
            }
            Block::Code(t) => {
                ui.add(egui::Label::new(RichText::new(t).monospace()));
            }
        }
    }
}

fn score_color(n: u32) -> Color32 {
    match verdict_for(n) {
        Verdict::Strong => Color32::from_rgb(0x3B, 0x82, 0xF6),
        Verdict::Solid => Color32::from_rgb(0x2E, 0xA0, 0x43),
        Verdict::Shaky => Color32::from_rgb(0xD9, 0x9A, 0x1E),
        Verdict::Weak => Color32::from_rgb(0xD1, 0x3B, 0x3B),
    }
}

impl App {
    fn panel_doc_key(&self) -> String {
        let t = &self.tabs[self.active];
        t.editor.doc.doc_id.clone().or_else(|| t.path.as_ref().map(|p| p.display().to_string())).unwrap_or_else(|| format!("tab{}", t.uid))
    }

    fn panel_load(&mut self) {
        if !self.panels.loaded {
            self.panels.loaded = true;
            if let Some(s) = store_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()) {
                self.panels.store = s;
            }
        }
    }

    fn panel_save(&self) {
        if let Some(p) = store_path() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Ok(t) = serde_json::to_string(&self.panels.store) {
                let _ = std::fs::write(p, t);
            }
        }
    }

    fn scoped_store_key(&self) -> String {
        scoped_key(&self.panel_doc_key(), &self.panels.scope)
    }

    fn scope_set(&self) -> Option<BTreeSet<String>> {
        (!self.panels.scope.is_empty()).then(|| self.panels.scope.iter().cloned().collect())
    }

    /// `openCrossEx` / `openCredibility`: toggles the panel for the whole document.
    pub fn open_ai_panel(&mut self, mode: Mode, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        self.panel_load();
        if self.panels.mode == Some(mode) && self.panels.scope.is_empty() {
            self.panels.mode = None;
            return;
        }
        self.panels.mode = Some(mode);
        self.panels.scope.clear();
        self.panels.scope_label.clear();
        self.panels.drill = None;
    }

    /// The panel for the card the cursor is in (the Card menu's rows).
    pub fn open_ai_panel_for_cursor(&mut self, mode: Mode, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        self.panel_load();
        let tab = &self.tabs[self.active];
        let at = tab.editor.sel.head.para;
        let cards = collect_card_info(&tab.editor.doc);
        let Some(c) = cards.iter().rev().find(|c| c.para <= at && tab.editor.doc.card_range(c.para).contains(&at)) else {
            self.say("No cards here. Put the cursor in a card, or pick a heading that has cards under it.", ctx);
            return;
        };
        let tag: String = c.tag.chars().take(70).collect();
        self.panels.scope = vec![card_scope_key(c)];
        self.panels.scope_label = format!("\u{201C}{tag}\u{201D}");
        self.panels.mode = Some(mode);
        self.panels.drill = None;
    }

    fn panel_request(&self, system: String, messages: Vec<Message>, lite: bool, max_tokens: u32) -> Request {
        Request { model: Some(self.ai_config().model_for_tier(lite)), max_tokens: Some(max_tokens), system: Some(system), messages, temperature: None }
    }

    fn panel_start(&mut self, call: Call, req: Request, lite: bool, ctx: &egui::Context) {
        let id = self.ai.hub_call(self.ai_config(), req.clone(), None, true, ctx);
        self.panels.calls.insert(id, Pending { call, req, lite, attempt: 0, partial: String::new() });
    }

    pub fn panel_partial(&mut self, id: u64, text: String) -> bool {
        match self.panels.calls.get_mut(&id) {
            Some(p) => {
                p.partial = text;
                true
            }
            None => false,
        }
    }

    pub fn panel_owns(&self, id: u64) -> bool {
        self.panels.calls.contains_key(&id)
    }

    fn panel_busy(&self) -> bool {
        !self.panels.calls.is_empty() || self.panels.run.is_some()
    }

    fn fail(&mut self, what: &str, msg: String) {
        self.panels.busy_note.clear();
        self.status = Some((format!("{what} failed: {msg}"), f64::MAX));
    }

    /// A finished call: parse, retry once on a cut-off reply with double the
    /// budget (`callTierParsed`), then apply.
    pub fn panel_done(&mut self, id: u64, res: Result<Reply, LlmError>, ctx: &egui::Context) {
        let Some(mut p) = self.panels.calls.remove(&id) else { return };
        let what = match p.call {
            Call::Questions { .. } => "Cross-Ex questions",
            Call::More { .. } => "More questions",
            Call::Traps { .. } => "Trap drill",
            Call::Grade { .. } => "Trap grading",
            Call::Score { .. } => "Card credibility",
            Call::Deep { .. } => "Deeper analysis",
        };
        let reply = match res {
            Ok(r) => r,
            Err(e) => {
                if let Call::Score { .. } = p.call {
                    return self.score_batch_failed(e.to_string(), ctx);
                }
                return self.fail(what, e.to_string());
            }
        };
        let truncated = reply.stop_reason.as_deref() == Some("max_tokens");
        let text = reply.text.clone();
        // What the reply parses to, or None when it can't be used.
        let usable = match &p.call {
            Call::Questions { cards, .. } => !parse_questions(&text, cards.len(), None).is_empty(),
            Call::More { cards, forced, seed, .. } => parse_questions(&text, cards.len(), Some(*forced)).iter().any(|q| &q.question != seed),
            Call::Traps { .. } => !parse_traps(&text).is_empty(),
            Call::Grade { .. } => parse_grade(&text).is_some(),
            Call::Score { batch, no } => !parse_batch(&text, batch, Some(*no)).is_empty(),
            Call::Deep { .. } => !text.trim().is_empty(),
        };
        if !usable {
            if truncated && p.attempt == 0 {
                p.attempt = 1;
                p.req.max_tokens = Some(p.req.max_tokens.unwrap_or(8192) * 2);
                let nid = self.ai.hub_call(self.ai_config(), p.req.clone(), None, true, ctx);
                p.partial.clear();
                self.panels.calls.insert(nid, p);
                return;
            }
            let msg = if matches!(p.call, Call::Deep { .. }) {
                "The AI returned an empty reply. Try again.".to_string()
            } else if truncated {
                "The AI's reply was cut off before it finished. Try again, or raise Max reply tokens under Settings \u{2192} AI.".to_string()
            } else {
                "Couldn't read the AI's reply. Try again.".to_string()
            };
            if let Call::Score { .. } = p.call {
                return self.score_batch_failed(msg, ctx);
            }
            return self.fail(what, msg);
        }
        self.panels.busy_note.clear();
        match p.call {
            Call::Questions { cards, key } => {
                let qs = attach_cards(parse_questions(&text, cards.len(), None), &cards);
                let qs: Vec<_> = qs.into_iter().take(6).collect();
                self.panels.store.crossex.insert(key, CrossExState { questions: qs, traps: None, at: now_ms() });
                self.panels.revealed.clear();
                self.panels.drill = None;
                self.panel_save();
            }
            Call::More { seed, cards, key, forced } => {
                let qs: Vec<_> = parse_questions(&text, cards.len(), Some(forced)).into_iter().filter(|q| q.question != seed).take(3).collect();
                let qs = attach_cards(qs, &cards);
                if let Some(st) = self.panels.store.crossex.get_mut(&key) {
                    let at = st.questions.iter().position(|q| q.question == seed).map_or(st.questions.len(), |i| i + 1);
                    for (k, q) in qs.into_iter().enumerate() {
                        st.questions.insert(at + k, q);
                    }
                }
                self.panel_save();
            }
            Call::Traps { key } => {
                if let Some(st) = self.panels.store.crossex.get_mut(&key) {
                    st.traps = Some(parse_traps(&text));
                }
                self.panels.drill = Some(Drill { index: 0, answer: String::new(), grade: None, revealed: false });
                self.panel_save();
            }
            Call::Grade { .. } => {
                if let (Some(d), Some(g)) = (self.panels.drill.as_mut(), parse_grade(&text)) {
                    d.grade = Some(g);
                    d.revealed = true;
                }
            }
            Call::Score { batch, no } => {
                let scores = parse_batch(&text, &batch, Some(no));
                if let Some(r) = self.panels.run.as_mut() {
                    r.scores.extend(scores);
                    r.batches.push(ScoreBatch { prompt: build_batch_prompt(&batch), reply: text });
                }
                self.score_next(ctx);
            }
            Call::Deep { key, tag } => {
                if let Some(d) = self.panels.deep.as_mut().filter(|d| d.key == key && d.score.tag == tag) {
                    let mut t = text.trim().to_string();
                    if truncated {
                        t.push_str("\n\n*(The reply hit the output limit and was cut off.)*");
                    }
                    d.turns.push(ChatTurn { assistant: true, content: t, display: None });
                    let k = format!("{key}:{}", tag_key(&tag));
                    self.panels.store.chat.insert(k, d.turns.clone());
                    self.panel_save();
                }
            }
        }
    }

    // ---------------------------------------------------------- cross-ex

    fn crossex_input(&self) -> CrossExInput {
        let only = self.scope_set();
        build_crossex_input(&self.tabs[self.active].editor.doc, true, only.as_ref())
    }

    fn generate_questions(&mut self, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let input = self.crossex_input();
        if input.text.trim().is_empty() {
            self.say("Nothing to ask about yet. Add some headings, analytics or cards.", ctx);
            return;
        }
        self.panels.busy_note = "Writing questions\u{2026}".into();
        let req = self.panel_request(crossex_system_prompt(), vec![Message::user(input.text.clone())], false, 8192);
        let key = self.scoped_store_key();
        self.panel_start(Call::Questions { cards: input.cards, key }, req, false, ctx);
    }

    fn more_like(&mut self, seed: CrossExQuestion, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let input = self.crossex_input();
        self.panels.busy_note = "Writing more\u{2026}".into();
        let req = self.panel_request(more_like_this_system_prompt(), vec![Message::user(more_like_this_message(&input, &seed))], false, 8192);
        let key = self.scoped_store_key();
        self.panel_start(Call::More { seed: seed.question, cards: input.cards, key, forced: seed.side }, req, false, ctx);
    }

    fn start_drill(&mut self, ctx: &egui::Context) {
        let key = self.scoped_store_key();
        let Some(st) = self.panels.store.crossex.get(&key).cloned() else { return };
        if st.traps.is_some() {
            self.panels.drill = Some(Drill { index: 0, answer: String::new(), grade: None, revealed: false });
            return;
        }
        if !self.ai_gate(ctx) {
            return;
        }
        let input = self.crossex_input();
        self.panels.busy_note = "Building the drill\u{2026}".into();
        let req = self.panel_request(trap_system_prompt(), vec![Message::user(traps_message(&input, &st.questions))], false, 8192);
        self.panel_start(Call::Traps { key }, req, false, ctx);
    }

    fn goto_card(&mut self, tag: &str, ctx: &egui::Context) {
        let doc = &self.tabs[self.active].editor.doc;
        match find_card(doc, tag) {
            Some(p) => {
                let e = &mut self.tabs[self.active].editor;
                e.sel = cardmirror_core::Selection::caret(Pos::new(p.para, 0));
                e.scroll_to_cursor = true;
            }
            None => self.say("That card is no longer in the document.", ctx),
        }
    }

    // -------------------------------------------------------- credibility

    fn score_all(&mut self, cards: Vec<CardInfo>, fp: String, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let key = self.scoped_store_key();
        self.panels.run = Some(ScoreRun { key, fingerprint: fp, cards, at: 0, scores: Vec::new(), batches: Vec::new(), failed: 0, count: 0, first_error: None });
        self.score_next(ctx);
    }

    fn score_next(&mut self, ctx: &egui::Context) {
        let Some(r) = self.panels.run.as_mut() else { return };
        if r.at >= r.cards.len() {
            return self.score_finish();
        }
        let batch: Vec<CardInfo> = r.cards[r.at..(r.at + BATCH_SIZE).min(r.cards.len())].to_vec();
        r.at += BATCH_SIZE;
        let no = r.batches.len();
        r.count += 1;
        let req = self.panel_request(credibility_system_prompt(today()), vec![Message::user(build_batch_prompt(&batch))], false, 8192);
        self.panel_start(Call::Score { batch, no }, req, false, ctx);
    }

    fn score_batch_failed(&mut self, msg: String, ctx: &egui::Context) {
        if let Some(r) = self.panels.run.as_mut() {
            r.failed += 1;
            r.first_error.get_or_insert(msg);
        }
        self.score_next(ctx);
    }

    fn score_finish(&mut self) {
        let Some(r) = self.panels.run.take() else { return };
        if r.failed == r.count {
            return self.fail("Card credibility", r.first_error.unwrap_or_else(|| "The AI returned no scores. Try again.".into()));
        }
        if r.scores.is_empty() {
            return self.fail("Card credibility", "The AI returned no scores. Try again.".into());
        }
        self.panels.store.cred.insert(r.key, CredState { fingerprint: r.fingerprint, scores: r.scores, total: r.cards.len(), at: now_ms(), batches: r.batches });
        self.panel_save();
    }

    fn open_deep(&mut self, score: CredScore, batches: Vec<ScoreBatch>, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let key = self.panel_doc_key();
        let doc = &self.tabs[self.active].editor.doc;
        let info = collect_card_info(doc).into_iter().find(|c| c.tag == score.tag);
        let (exchange, index) = scoring_exchange(&score, &batches, info.as_ref().map_or("", |c| c.cite.as_str()));
        let turns = self.panels.store.chat.get(&format!("{key}:{}", tag_key(&score.tag))).cloned().unwrap_or_default();
        self.panels.deep = Some(Deep { key, score: score.clone(), exchange, turns: turns.clone(), input: String::new(), tag_para: info.map(|c| c.para) });
        if turns.is_empty() {
            let text = self.panels.deep.as_ref().and_then(|d| d.tag_para).map(|p| card_text(&self.tabs[self.active].editor.doc, p));
            let q = opening_question(index, &score.tag, text.as_deref());
            let shown = format!("Why did you score card [{index}] (\"{}\") that way? Provide a deeper analysis.", score.tag);
            self.deep_ask(ChatTurn { assistant: false, content: q, display: Some(shown) }, ctx);
        }
    }

    fn deep_ask(&mut self, turn: ChatTurn, ctx: &egui::Context) {
        let Some(d) = self.panels.deep.as_mut() else { return };
        d.turns.push(turn);
        let (key, tag) = (d.key.clone(), d.score.tag.clone());
        let msgs = deep_dive_messages(&d.exchange, &d.turns);
        let req = self.panel_request(deep_dive_system_prompt(today()), msgs, false, 8192);
        self.panel_start(Call::Deep { key, tag }, req, false, ctx);
    }

    // ------------------------------------------------------------- the UI

    pub fn ai_panels_ui(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.panels.mode else { return };
        let mut close = false;
        egui::SidePanel::right("ai-panel").default_width(380.0).min_width(280.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(if mode == Mode::CrossEx { "Cross-Ex Practice" } else { "Card Credibility" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("\u{2715}").on_hover_text("Close").clicked() {
                        close = true;
                    }
                });
            });
            if !self.panels.scope.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Just {}.", self.panels.scope_label));
                    if ui.small_button("Whole document").clicked() {
                        self.panels.scope.clear();
                        self.panels.scope_label.clear();
                        self.panels.drill = None;
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if self.panels.deep.is_some() && mode == Mode::Cred {
                    self.deep_ui(ui, ctx);
                } else if mode == Mode::CrossEx {
                    self.crossex_ui(ui, ctx);
                } else {
                    self.cred_ui(ui, ctx);
                }
            });
        });
        if close {
            self.panels.mode = None;
            self.panels.deep = None;
        }
        if let Some(chars) = self.panels.confirm_trim {
            let mut choice = None;
            egui::Window::new("This document is large").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label(format!("Cross-ex sends the headings, analytics, tags, cites and highlighted text, capped at {HIGHLIGHT_CAP} characters. This document has {chars}. Questions will use the first part only."));
                ui.horizontal(|ui| {
                    if ui.button("Trim and continue").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(false);
                    }
                });
            });
            if let Some(go) = choice {
                self.panels.confirm_trim = None;
                if go {
                    self.generate_questions(ctx);
                }
            }
        }
        if self.panel_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    fn pending_partial(&self) -> Option<&Pending> {
        self.panels.calls.values().next()
    }

    fn crossex_ui(&mut self, ctx_ui: &mut egui::Ui, ctx: &egui::Context) {
        let ui = ctx_ui;
        let key = self.scoped_store_key();
        let input = self.crossex_input();
        let state = self.panels.store.crossex.get(&key).cloned();
        let busy = self.panel_busy();
        if let Some(d) = self.panels.drill.as_ref().filter(|_| state.as_ref().map_or(false, |s| s.traps.is_some())) {
            let _ = d;
            return self.drill_ui(ui, ctx, &key);
        }
        if let Some(n) = short_doc_notice(&input, !self.panels.scope.is_empty()) {
            ui.colored_label(Color32::from_rgb(0xD9, 0x9A, 0x1E), n);
        }
        ui.horizontal(|ui| {
            let label = if busy { self.panels.busy_note.clone() } else if state.as_ref().map_or(false, |s| !s.questions.is_empty()) { "Regenerate".into() } else { "Generate questions".to_string() };
            if ui.add_enabled(!busy, egui::Button::new(if label.is_empty() { "Working\u{2026}".into() } else { label })).clicked() {
                if input.over_cap {
                    self.panels.confirm_trim = Some(input.chars);
                } else {
                    self.generate_questions(ctx);
                }
            }
            if state.as_ref().map_or(false, |s| !s.questions.is_empty()) {
                let l = if state.as_ref().and_then(|s| s.traps.as_ref()).is_some() { "Trap drill" } else { "Build trap drill" };
                if ui.add_enabled(!busy, egui::Button::new(l)).clicked() {
                    self.start_drill(ctx);
                }
            }
        });
        if input.text.trim().is_empty() {
            ui.label(if self.panels.scope.is_empty() { "Nothing to ask about yet. Add some headings, analytics or cards." } else { "Those cards are no longer in the document." });
        }
        // Questions still streaming in.
        if busy {
            if let Some(p) = self.pending_partial().filter(|p| matches!(p.call, Call::Questions { .. } | Call::More { .. })) {
                let cards = match &p.call {
                    Call::Questions { cards, .. } | Call::More { cards, .. } => cards.clone(),
                    _ => Vec::new(),
                };
                let seed_side = if let Call::More { forced, .. } = &p.call { Some(*forced) } else { None };
                for q in attach_cards(parse_questions(&p.partial, cards.len(), seed_side), &cards) {
                    ui.group(|ui| {
                        spans(ui, &aimd::emphasis(&q.question), 14.0);
                        if let Some(l) = &q.card_label {
                            ui.small(l);
                        }
                    });
                }
            }
        }
        let Some(state) = state.filter(|s| !s.questions.is_empty()) else {
            if !busy {
                ui.label(if self.panels.scope.is_empty() {
                    "Generates 3 to 6 questions an opponent would ask about the headings, analytics, tags and highlighted text in this document, with the answer they would likely give and how to press next."
                } else {
                    "Generates 3 to 6 questions an opponent would ask about these cards, using their tags, cites and highlighted text, with the answer they would likely give and how to press next."
                });
            }
            return;
        };
        let split = has_side_split(&state.questions);
        let groups: Vec<(Option<&str>, Vec<&CrossExQuestion>)> = if split {
            vec![(Some("Aff"), state.questions.iter().filter(|q| q.side == Some(Side::Aff)).collect()), (Some("Neg"), state.questions.iter().filter(|q| q.side == Some(Side::Neg)).collect())]
        } else {
            vec![(None, state.questions.iter().collect())]
        };
        let mut jump = None;
        let mut more = None;
        for (head, qs) in groups {
            if qs.is_empty() {
                continue;
            }
            if let Some(h) = head {
                ui.add_space(6.0);
                ui.label(RichText::new(h).strong().color(if h == "Aff" { Color32::from_rgb(0x3B, 0x82, 0xF6) } else { Color32::from_rgb(0xD1, 0x3B, 0x3B) }));
            }
            for q in qs {
                ui.group(|ui| {
                    spans(ui, &aimd::emphasis(&q.question), 14.0);
                    if let Some(tag) = &q.card_tag {
                        if ui.small_button(q.card_label.clone().unwrap_or_else(|| tag.clone())).on_hover_text("Go to this card").clicked() {
                            jump = Some(tag.clone());
                        }
                    }
                    let shown = self.panels.revealed.contains(&q.id);
                    ui.horizontal(|ui| {
                        if ui.small_button(if shown { "Hide answer" } else { "Show answer" }).clicked() {
                            if !self.panels.revealed.remove(&q.id) {
                                self.panels.revealed.insert(q.id.clone());
                            }
                        }
                        if ui.add_enabled(!busy, egui::Button::new("3 more like this").small()).clicked() {
                            more = Some(q.clone());
                        }
                    });
                    if shown {
                        spans(ui, &aimd::emphasis(if q.answer.is_empty() { "No answer was returned." } else { &q.answer }), 14.0);
                        if let Some(p) = &q.press {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Press next").strong());
                                spans(ui, &aimd::emphasis(p), 14.0);
                            });
                        }
                    }
                });
            }
        }
        if let Some(t) = jump {
            self.goto_card(&t, ctx);
        }
        if let Some(q) = more {
            self.more_like(q, ctx);
        }
    }

    fn drill_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, key: &str) {
        let traps = self.panels.store.crossex.get(key).and_then(|s| s.traps.clone()).unwrap_or_default();
        let busy = self.panel_busy();
        if ui.small_button("\u{2190} Back to questions").clicked() {
            self.panels.drill = None;
            return;
        }
        let Some(d) = self.panels.drill.as_mut() else { return };
        if d.index >= traps.len() {
            ui.group(|ui| {
                ui.label(RichText::new("Drill complete").strong());
                ui.label("Press Regenerate on the main panel for a fresh set of traps.");
            });
            return;
        }
        let trap = traps[d.index].clone();
        let total = traps.len();
        let mut grade_it = false;
        let mut next = false;
        ui.group(|ui| {
            ui.small(format!("Trap {} of {total}", d.index + 1));
            spans(ui, &aimd::emphasis(&trap.setup), 14.0);
            if d.grade.is_none() && !d.revealed {
                ui.add_enabled(!busy, egui::TextEdit::multiline(&mut d.answer).desired_rows(4).desired_width(f32::INFINITY).hint_text("How would you answer in cross-ex?"));
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(if busy { "Checking\u{2026}" } else { "Check my answer" })).clicked() {
                        grade_it = true;
                    }
                    if ui.button("Skip this trap").clicked() {
                        d.index += 1;
                        d.answer.clear();
                    }
                });
            } else {
                if let Some((v, fb)) = &d.grade {
                    let (label, c) = match v {
                        TrapVerdict::Avoided => ("Avoided", Color32::from_rgb(0x2E, 0xA0, 0x43)),
                        TrapVerdict::Fell => ("Fell", Color32::from_rgb(0xD1, 0x3B, 0x3B)),
                        TrapVerdict::Partial => ("Partially safe", Color32::from_rgb(0xD9, 0x9A, 0x1E)),
                    };
                    ui.colored_label(c, RichText::new(label).strong());
                    spans(ui, &aimd::emphasis(fb), 14.0);
                }
                ui.label(RichText::new("Ideal answer").strong());
                spans(ui, &aimd::emphasis(&trap.ideal), 14.0);
                if !trap.lesson.is_empty() {
                    spans(ui, &aimd::emphasis(&trap.lesson), 13.0);
                }
                if ui.button(if d.index + 1 >= total { "Finish" } else { "Next trap" }).clicked() {
                    next = true;
                }
            }
        });
        if next {
            if let Some(d) = self.panels.drill.as_mut() {
                d.index += 1;
                d.answer.clear();
                d.grade = None;
                d.revealed = false;
            }
        }
        if grade_it {
            let answer = self.panels.drill.as_ref().map(|d| d.answer.trim().to_string()).unwrap_or_default();
            if answer.is_empty() {
                self.say("Type an answer first.", ctx);
            } else if self.ai_gate(ctx) {
                self.panels.busy_note = "Checking\u{2026}".into();
                let idx = self.panels.drill.as_ref().map_or(0, |d| d.index);
                let req = self.panel_request(grade_system_prompt(), vec![Message::user(grade_message(&trap, &answer))], true, 2048);
                self.panel_start(Call::Grade { trap: idx }, req, true, ctx);
            }
        }
    }

    fn cred_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let only = self.scope_set();
        let cards: Vec<CardInfo> = collect_card_info(&self.tabs[self.active].editor.doc).into_iter().filter(|c| only.as_ref().map_or(true, |s| s.contains(&card_scope_key(c)))).collect();
        let scorable = scorable_cards(&cards);
        if scorable.is_empty() {
            ui.label("No cards found. Credibility scoring reads each card\u{2019}s tag and cite.");
            return;
        }
        let fp = card_fingerprint(&scorable);
        let key = self.scoped_store_key();
        let cached = self.panels.store.cred.get(&key).cloned();
        let fresh = cached.clone().filter(|c| c.fingerprint == fp);
        let busy = self.panel_busy();
        if let Some(r) = self.panels.run.as_ref() {
            ui.add_enabled(false, egui::Button::new(format!("Scoring\u{2026} {} of {}", r.scores.len(), r.cards.len())));
            for s in self.pending_partial().and_then(|p| if let Call::Score { batch, no } = &p.call { Some(parse_batch(&p.partial, batch, Some(*no))) } else { None }).unwrap_or_default().iter().chain(r.scores.iter()) {
                ui.horizontal(|ui| {
                    ui.colored_label(score_color(s.overall), RichText::new(s.overall.to_string()).strong());
                    ui.label(&s.tag);
                });
            }
            return;
        }
        let Some(fresh) = fresh else {
            if ui.add_enabled(!busy, egui::Button::new(format!("Score {} card{}", scorable.len(), if scorable.len() == 1 { "" } else { "s" }))).clicked() {
                self.score_all(scorable, fp, ctx);
            }
            ui.label(format!("Scores each card 0 to 10 from its tag and cite only: author, recency, source and tag fit. The AI never reads the card body.{}", if cached.is_some() { " The tags changed since the last scoring." } else { "" }));
            return;
        };
        ui.horizontal(|ui| {
            let avg = average_score(&fresh.scores);
            ui.label(format!("{} card{}{}", fresh.scores.len(), if fresh.scores.len() == 1 { "" } else { "s" }, avg.map_or(String::new(), |a| format!(" \u{b7} average {a:.1}"))));
            if ui.add_enabled(!busy, egui::Button::new("Re-score").small()).on_hover_text("Re-scoring makes fresh AI calls for every card").clicked() {
                self.score_all(scorable.clone(), fp.clone(), ctx);
            }
        });
        if fresh.scores.len() < fresh.total {
            ui.label(format!("{} of {} cards scored. Re-score to try again.", fresh.scores.len(), fresh.total));
        }
        let mut jump = None;
        let mut deeper = None;
        for s in &fresh.scores {
            let open = self.panels.expanded.contains(&s.tag);
            ui.group(|ui| {
                let r = ui.horizontal(|ui| {
                    ui.colored_label(score_color(s.overall), RichText::new(s.overall.to_string()).strong().size(18.0));
                    ui.vertical(|ui| {
                        ui.small(s.verdict().name());
                        ui.label(&s.tag);
                    });
                });
                if ui.interact(r.response.rect, ui.id().with(&s.tag), egui::Sense::click()).clicked() {
                    if open {
                        self.panels.expanded.remove(&s.tag);
                    } else {
                        self.panels.expanded.insert(s.tag.clone());
                    }
                }
                if open {
                    for (l, v) in [("Author", s.author), ("Recency", s.recency), ("Source", s.source), ("Tag fit", s.tag_fit)] {
                        ui.horizontal(|ui| {
                            ui.label(format!("{l:8}"));
                            ui.add(egui::ProgressBar::new(v as f32 / 10.0).desired_width(160.0).fill(score_color(v)).text(v.to_string()));
                        });
                    }
                    if !s.reason.is_empty() {
                        spans(ui, &aimd::emphasis(&s.reason), 14.0);
                    }
                    if !s.press.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(Color32::from_rgb(0xD1, 0x3B, 0x3B), RichText::new("Press").strong());
                            spans(ui, &aimd::emphasis(&s.press), 14.0);
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Deeper analysis").on_hover_text("Open this card with a fuller AI analysis you can ask follow-up questions about").clicked() {
                            deeper = Some(s.clone());
                        }
                        if ui.small_button("Jump to card").clicked() {
                            jump = Some(s.tag.clone());
                        }
                    });
                }
            });
        }
        if let Some(t) = jump {
            self.goto_card(&t, ctx);
        }
        if let Some(s) = deeper {
            self.open_deep(s, fresh.batches.clone(), ctx);
        }
    }

    fn deep_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.panel_busy();
        let Some(d) = self.panels.deep.as_ref() else { return };
        let (tag, verdict, key) = (d.score.tag.clone(), d.score.verdict().name(), d.key.clone());
        let mut back = false;
        let mut restart = false;
        let mut jump = false;
        ui.horizontal(|ui| {
            if ui.small_button("\u{2190} Back").clicked() {
                back = true;
            }
            if ui.small_button("Jump to card").clicked() {
                jump = true;
            }
            if ui.small_button("Restart").on_hover_text("Clear this conversation and ask again from the start").clicked() {
                restart = true;
            }
        });
        ui.small(format!("Deeper analysis \u{b7} {verdict}"));
        ui.label(RichText::new(&tag).strong());
        ui.separator();
        let streaming = self.pending_partial().filter(|p| matches!(p.call, Call::Deep { .. })).map(|p| p.partial.clone());
        let d = self.panels.deep.as_ref().unwrap();
        for t in &d.turns {
            if t.assistant {
                markdown(ui, &t.content);
            } else {
                ui.group(|ui| {
                    ui.label(RichText::new(t.display.as_deref().unwrap_or(&t.content)).italics());
                });
            }
            ui.add_space(6.0);
        }
        if let Some(p) = streaming {
            markdown(ui, &p);
        }
        if busy {
            ui.spinner();
        }
        let mut send = false;
        let d = self.panels.deep.as_mut().unwrap();
        ui.add_enabled(!busy, egui::TextEdit::multiline(&mut d.input).desired_rows(2).desired_width(f32::INFINITY).hint_text("Ask a follow-up about this card\u{2026}"));
        if ui.add_enabled(!busy && !d.input.trim().is_empty(), egui::Button::new("Ask")).clicked() {
            send = true;
        }
        if back {
            self.panels.deep = None;
        } else if jump {
            self.goto_card(&tag, ctx);
        } else if restart {
            let score = self.panels.deep.as_ref().unwrap().score.clone();
            self.panels.store.chat.remove(&format!("{key}:{}", tag_key(&tag)));
            let batches = self.panels.store.cred.values().find(|c| c.scores.iter().any(|s| s.tag == tag)).map(|c| c.batches.clone()).unwrap_or_default();
            self.panels.calls.clear();
            self.panels.deep = None;
            self.open_deep(score, batches, ctx);
        } else if send {
            let text = std::mem::take(&mut self.panels.deep.as_mut().unwrap().input);
            self.deep_ask(ChatTurn { assistant: false, content: text.trim().to_string(), display: None }, ctx);
        }
    }
}
