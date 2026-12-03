//! Ask AI About Selection (`aiAskAboutSelection`, `comments-ui.ts`): a local
//! thread of questions and answers anchored to a selection (never written
//! into the document), `@AI` in a note or a comment thread, and Convert to
//! Flashcard.

use std::collections::HashMap;

use cardmirror_core::aiask::{self, ExplainContext, Turn};
use cardmirror_core::learn::{self, AiThread, LocalComment};
use cardmirror_core::llm::{LlmError, Message, Reply, Request, AI_DISABLED_MESSAGE};
use eframe::egui::{self, Key, RichText};

use super::App;

/// What an in-flight answer goes into.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Thread(String),
    Note(String),
    /// A comment thread in the document: (tab uid, thread id).
    Comment(u64, String),
    /// The flashcard Convert step for an AI thread.
    Flashcard(String),
}

impl Target {
    fn item(&self) -> &str {
        match self {
            Target::Thread(t) | Target::Note(t) | Target::Flashcard(t) | Target::Comment(_, t) => t,
        }
    }
}

#[derive(Default)]
pub struct AskState {
    calls: HashMap<u64, Target>,
    /// What each in-flight answer has said so far, by thread or note id.
    partial: HashMap<String, String>,
    /// The context a question was asked with, kept for follow-ups.
    ctxs: HashMap<String, ExplainContext>,
    drafts: HashMap<String, String>,
    focus: Option<String>,
    /// New messages to check for an AI trigger (`@AI`, or an AI already in the thread).
    pub queue: Vec<Target>,
}

impl AskState {
    fn busy(&self, item: &str) -> bool {
        self.calls.values().any(|t| t.item() == item && !matches!(t, Target::Flashcard(_)))
    }
}

/// `isAiComment`.
pub fn is_ai_comment(c: &cardmirror_core::Comment) -> bool {
    c.initials.trim().eq_ignore_ascii_case("AI") || c.author.trim().ends_with("(AI)") || c.kind == "ai"
}

impl App {
    /// The `aiAskAboutSelection` command.
    pub fn ai_ask_about_selection(&mut self, ctx: &egui::Context) {
        if !self.settings.ai.enabled {
            return self.say(AI_DISABLED_MESSAGE, ctx);
        }
        let e = &self.tabs[self.active].editor;
        if e.sel.is_empty() {
            return self.say("Select text or an image to ask about.", ctx);
        }
        let (from, to) = (e.sel.from(), e.sel.to());
        let imgs = aiask::count_selection_images(&e.doc, from, to);
        let context = aiask::build_context(&e.doc, from, to);
        let flat = learn::flatten(&e.doc);
        let anchor = learn::build_anchor(&flat, from, to);
        let (doc_id, path, name, format) = self.learn_doc();
        let thread = AiThread { thread_id: cardmirror_core::new_heading_id(), doc_id: doc_id.clone(), comments: Vec::new(), anchor: Some(anchor), created_at: crate::learn::now_iso() };
        if let Some(c) = context {
            self.ai.ask.ctxs.insert(thread.thread_id.clone(), c);
        }
        self.ai.ask.focus = Some(thread.thread_id.clone());
        self.learn.mutate(|s| {
            s.add_ai_thread(&thread);
            s.register_doc(&doc_id, path.as_deref(), &name, Some(format));
        });
        if let Some(p) = path {
            self.stamp_doc_id(std::path::Path::new(&p), &doc_id);
        }
        self.settings.hide_comments = false;
        if imgs > aiask::MAX_EXPLAIN_IMAGES {
            self.say(format!("The AI will see the first {} of {imgs} images.", aiask::MAX_EXPLAIN_IMAGES), ctx);
        }
    }

    /// The context for a thread or note: the one it was asked with, else
    /// rebuilt from where its anchor sits now.
    fn ask_context(&self, t: &Target) -> Option<ExplainContext> {
        if let Some(c) = self.ai.ask.ctxs.get(t.item()) {
            return Some(c.clone());
        }
        let tab = match t {
            Target::Comment(uid, _) => self.tabs.iter().find(|x| x.uid == *uid)?,
            _ => &self.tabs[self.active],
        };
        let doc = &tab.editor.doc;
        let (from, to) = match t {
            Target::Thread(id) | Target::Flashcard(id) => {
                let a = self.learn.store.ai_thread(id)?.anchor?;
                let (f, t, _) = learn::resolve(&learn::flatten(doc), &a)?;
                (f, t)
            }
            Target::Note(id) => {
                let a = self.learn.store.note(id)?.anchor?;
                let (f, t, _) = learn::resolve(&learn::flatten(doc), &a)?;
                (f, t)
            }
            Target::Comment(_, id) => doc.thread_range(id)?,
        };
        aiask::build_context(doc, from, to)
    }

    fn ask_turns(&self, t: &Target) -> Vec<Turn> {
        match t {
            Target::Thread(id) | Target::Flashcard(id) => self.learn.store.ai_thread(id).map(|x| x.comments.into_iter().map(|c| Turn { ai: c.ai == Some(true), text: c.text }).collect()).unwrap_or_default(),
            Target::Note(id) => self.learn.store.note(id).map(|x| x.comments.into_iter().map(|c| Turn { ai: c.ai == Some(true), text: c.text }).collect()).unwrap_or_default(),
            Target::Comment(uid, id) => self
                .tabs
                .iter()
                .find(|x| x.uid == *uid)
                .and_then(|x| x.editor.doc.threads.iter().find(|th| th.id == *id))
                .map(|th| th.comments.iter().map(|c| Turn { ai: is_ai_comment(c), text: c.text.clone() }).collect())
                .unwrap_or_default(),
        }
    }

    /// `invokeAiLocal` / `invokeAi`: answer a thread, note or comment thread from its history.
    fn ask_invoke(&mut self, t: Target, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        if self.ai.ask.busy(t.item()) {
            return;
        }
        let Some(context) = self.ask_context(&t) else {
            return self.say("Could not build context for AI request.", ctx);
        };
        self.ai.ask.ctxs.insert(t.item().to_string(), context.clone());
        let messages = aiask::thread_messages(&self.ask_turns(&t), &context);
        if messages.is_empty() {
            return;
        }
        let req = Request { system: Some(aiask::EXPLAIN_SYSTEM_PROMPT.to_string()), messages, ..Default::default() };
        let id = self.ai.hub.call(self.ai_config(), req, None, true, ctx);
        self.ai.ask.calls.insert(id, t);
    }

    /// Whether a new message should call the model: an `@AI` mention, or an AI already in the thread.
    fn ask_wants_ai(&self, t: &Target) -> bool {
        let turns = self.ask_turns(t);
        turns.iter().any(|x| x.ai) || turns.last().map_or(false, |x| aiask::has_ai_mention(&x.text))
    }

    /// Convert to Flashcard: ask for one card, then open the editor on it.
    fn ask_convert(&mut self, thread: &str, ctx: &egui::Context) {
        if !self.ai_gate(ctx) {
            return;
        }
        let t = Target::Flashcard(thread.to_string());
        let turns: Vec<Turn> = self.ask_turns(&t).into_iter().filter(|x| !x.text.trim().is_empty()).collect();
        if turns.is_empty() {
            return self.say("Ask a question first, then convert.", ctx);
        }
        let Some(context) = self.ask_context(&t) else {
            return self.say("Could not build context for the flashcard.", ctx);
        };
        let req = Request { system: Some(aiask::FLASHCARD_SYSTEM_PROMPT.to_string()), messages: vec![Message::user(aiask::format_flashcard_prompt(&context, &turns))], ..Default::default() };
        let id = self.ai.hub.call(self.ai_config(), req, None, false, ctx);
        self.ai.ask.calls.insert(id, t);
    }

    pub fn ask_owns(&self, id: u64) -> bool {
        self.ai.ask.calls.contains_key(&id)
    }

    pub fn ask_partial(&mut self, id: u64, text: String) -> bool {
        let Some(t) = self.ai.ask.calls.get(&id) else { return false };
        let item = t.item().to_string();
        self.ai.ask.partial.insert(item, text);
        true
    }

    pub fn ask_done(&mut self, id: u64, res: Result<Reply, LlmError>, ctx: &egui::Context) {
        let Some(t) = self.ai.ask.calls.remove(&id) else { return };
        self.ai.ask.partial.remove(t.item());
        let reply = match res {
            Ok(r) => r.text.trim().to_string(),
            Err(e) => {
                self.status = Some((format!("AI failed: {e}"), f64::MAX));
                return;
            }
        };
        match t {
            Target::Thread(id) => {
                let c = LocalComment { author: self.ai_author_name(), text: reply, at: crate::learn::now_iso(), ai: Some(true) };
                self.learn.mutate(|s| s.append_ai_comment(&id, &c));
            }
            Target::Note(id) => {
                let c = LocalComment { author: self.ai_author_name(), text: reply, at: crate::learn::now_iso(), ai: Some(true) };
                self.learn.mutate(|s| s.append_note_comment(&id, &c));
            }
            Target::Comment(uid, th) => {
                let author = self.ai_author_name();
                // The thread may be gone by now (here or at a partner): don't reply into nothing.
                if let Some(tab) = self.tabs.iter_mut().find(|x| x.uid == uid) {
                    if tab.editor.doc.threads.iter().any(|x| x.id == th) {
                        tab.editor.reply(&th, &author, "AI", &reply);
                    }
                }
            }
            Target::Flashcard(th) => {
                let Some(card) = aiask::parse_flashcard_reply(&reply) else {
                    self.status = Some(("AI failed: Couldn't read a flashcard from the AI's reply.".into(), f64::MAX));
                    return;
                };
                let Some(thread) = self.learn.store.ai_thread(&th) else { return };
                let Some(anchor) = thread.anchor.clone() else { return };
                let tab = &self.tabs[self.active];
                let format = match tab.format {
                    super::Format::Cmir => "cmir",
                    super::Format::Docx => "docx",
                };
                let path = tab.path.as_ref().map(|p| p.to_string_lossy().into_owned());
                self.learn.open_create_with(anchor, (thread.doc_id, path, tab.title.clone(), Some(format.into())), card.cloze, card.front, card.back);
            }
        }
        ctx.request_repaint();
    }

    /// Per frame: new messages that may summon the model.
    pub fn ask_frame(&mut self, ctx: &egui::Context) {
        for t in std::mem::take(&mut self.ai.ask.queue) {
            if self.settings.ai.enabled && self.ask_wants_ai(&t) {
                self.ask_invoke(t, ctx);
            }
        }
    }

    /// A thread the AI is answering in the document's comments panel.
    pub fn ask_thinking(&self, thread: &str) -> bool {
        self.ai.ask.busy(thread)
    }

    /// The AI questions of this document, in the comments panel.
    pub fn ask_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(doc_id) = self.tabs[self.active].editor.doc.doc_id.clone() else { return };
        let threads = self.learn.store.ai_threads_for_doc(&doc_id);
        if threads.is_empty() {
            return;
        }
        enum A {
            Go(String),
            Delete(String),
            Send(String),
            Convert(String),
        }
        let mut acts: Vec<A> = Vec::new();
        let purple = egui::Color32::from_rgb(0x8B, 0x5C, 0xF6);
        let focus = self.ai.ask.focus.take();
        let thinking = self.thinking_line(ui.input(|i| i.time));
        let converting = self.ai.ask.calls.values().any(|t| matches!(t, Target::Flashcard(_)));
        egui::CollapsingHeader::new(RichText::new(format!("AI questions ({})", threads.len())).strong()).default_open(true).show(ui, |ui| {
            ui.label(RichText::new("Only on this computer: they are never saved into the document.").small().weak());
            egui::ScrollArea::vertical().id_salt("ai-threads").max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                for th in &threads {
                    egui::Frame::group(ui.style()).fill(purple.gamma_multiply(0.10)).stroke(egui::Stroke::new(1.0, purple.gamma_multiply(0.6))).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("AI").strong().color(purple));
                            ui.label(RichText::new(th.created_at.get(..10).unwrap_or(&th.created_at)).small().weak());
                            if th.anchor.is_some() && ui.small_button("Go to").clicked() {
                                acts.push(A::Go(th.thread_id.clone()));
                            }
                            if ui.small_button("Delete").clicked() {
                                acts.push(A::Delete(th.thread_id.clone()));
                            }
                        });
                        for c in &th.comments {
                            let ai = c.ai == Some(true);
                            ui.label(RichText::new(if ai { c.author.as_str() } else { c.author.as_str() }).strong().small().color(if ai { purple } else { ui.visuals().text_color() }));
                            ui.label(c.text.as_str());
                            ui.add_space(2.0);
                        }
                        if self.ai.ask.busy(&th.thread_id) {
                            match self.ai.ask.partial.get(&th.thread_id) {
                                Some(p) if !p.is_empty() => ui.label(RichText::new(p.as_str()).color(purple)),
                                _ => {
                                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(1000));
                                    ui.label(RichText::new(thinking.as_str()).italics().weak())
                                }
                            };
                        }
                        let hint = if th.comments.is_empty() { "Ask a question" } else { "Reply\u{2026}" };
                        let draft = self.ai.ask.drafts.entry(th.thread_id.clone()).or_default();
                        let r = ui.add(egui::TextEdit::singleline(draft).hint_text(hint).desired_width(f32::INFINITY));
                        if focus.as_deref() == Some(th.thread_id.as_str()) {
                            r.request_focus();
                            r.scroll_to_me(None);
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !draft.trim().is_empty() {
                            acts.push(A::Send(th.thread_id.clone()));
                        }
                        if !th.comments.is_empty() && ui.add_enabled(!converting, egui::Button::new(if converting { "Generating\u{2026}" } else { "Convert to Flashcard" }).fill(egui::Color32::from_rgb(0x2B, 0x6C, 0xD9))).clicked() {
                            acts.push(A::Convert(th.thread_id.clone()));
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        });
        let (name, _) = self.author();
        for a in acts {
            match a {
                A::Go(id) => {
                    let e = &mut self.tabs[self.active].editor;
                    if let Some(an) = threads.iter().find(|n| n.thread_id == id).and_then(|n| n.anchor.clone()) {
                        if let Some((from, to, _)) = learn::resolve(&learn::flatten(&e.doc), &an) {
                            e.sel = cardmirror_core::Selection { anchor: from, head: to };
                            e.scroll_to_cursor = true;
                        }
                    }
                }
                A::Delete(id) => {
                    self.ai.ask.ctxs.remove(&id);
                    self.learn.mutate(|s| s.remove_ai_thread(&id));
                }
                A::Send(id) => {
                    let text = self.ai.ask.drafts.remove(&id).unwrap_or_default();
                    let c = LocalComment { author: name.clone(), text: text.trim().to_string(), at: crate::learn::now_iso(), ai: Some(false) };
                    self.learn.mutate(|s| s.append_ai_comment(&id, &c));
                    self.ai.ask.focus = Some(id.clone());
                    // Every message in an AI thread is a question for the model.
                    self.ask_invoke(Target::Thread(id), ctx);
                }
                A::Convert(id) => self.ask_convert(&id, ctx),
            }
        }
    }
}
