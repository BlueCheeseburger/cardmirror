//! Dictation cleanup (`voice/cleanup.ts`): a literal transcript goes through
//! a small model call on your own key, with the card's context, before it
//! lands. A timeout or any error lands the raw transcript.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cardmirror_core::llm::{LlmError, Message, Reply, Request};
use cardmirror_core::voice as v;
use eframe::egui;

use super::App;

pub struct Pending {
    call: Option<u64>,
    raw: String,
    deadline: Instant,
    /// What lands: the cleaned text, or the raw one once the call failed.
    result: Option<String>,
}

#[derive(Default)]
pub struct CleanState {
    queue: VecDeque<Pending>,
}

impl App {
    /// A dictation heard: land it now, or after the cleanup pass.
    pub fn voice_heard(&mut self, text: &str, ctx: &egui::Context) {
        let raw = text.trim().to_string();
        let on = self.settings.voice.cleanup && self.ai_config().configured();
        if raw.is_empty() || (!on && self.ai.clean.queue.is_empty()) {
            return self.voice_dictation(text);
        }
        // Dictation lands in order, so a later fragment waits behind an earlier one.
        let mut p = Pending { call: None, raw: raw.clone(), deadline: Instant::now() + Duration::from_millis(v::CLEANUP_TIMEOUT_MS), result: None };
        if on {
            let e = &self.tabs[self.active].editor;
            let before = e.text_before_cursor(200);
            let names = v::names_near(&e.doc, e.sel.from().para);
            let req = Request { system: Some(v::CLEANUP_SYSTEM.to_string()), messages: vec![Message::user(v::cleanup_user(&raw, &before, &names))], max_tokens: Some(400), ..Default::default() };
            p.call = Some(self.ai.hub.call(self.ai_config(), req, Some(0.0), false, ctx));
        } else {
            p.result = Some(raw);
        }
        self.ai.clean.queue.push_back(p);
        ctx.request_repaint_after(Duration::from_millis(v::CLEANUP_TIMEOUT_MS + 50));
    }

    pub fn clean_owns(&self, id: u64) -> bool {
        self.ai.clean.queue.iter().any(|p| p.call == Some(id))
    }

    pub fn clean_done(&mut self, id: u64, res: Result<Reply, LlmError>, ctx: &egui::Context) {
        if let Some(p) = self.ai.clean.queue.iter_mut().find(|p| p.call == Some(id)) {
            p.result = Some(match res {
                Ok(r) => v::accept_cleaned(&p.raw, &r.text),
                Err(_) => p.raw.clone(),
            });
        }
        self.clean_frame(ctx);
    }

    /// Land what's ready, in order; a fragment past its deadline lands as heard.
    pub fn clean_frame(&mut self, ctx: &egui::Context) {
        loop {
            let ready = match self.ai.clean.queue.front() {
                Some(p) => p.result.is_some() || Instant::now() >= p.deadline,
                None => false,
            };
            if !ready {
                break;
            }
            let p = self.ai.clean.queue.pop_front().unwrap();
            let text = p.result.unwrap_or(p.raw);
            self.voice_dictation(&text);
        }
        if !self.ai.clean.queue.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}
