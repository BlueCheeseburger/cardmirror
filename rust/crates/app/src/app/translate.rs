//! Translate (`translate.ts`): select text, translate it, and the result goes
//! on the clipboard. The selection is left alone. Backends: MyMemory (no key),
//! the AI provider, Google Cloud Translation.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use cardmirror_core::llm::{LlmError, Message, Reply, Request};
use cardmirror_core::translate as tr;
use eframe::egui;

use super::App;

/// A translation in flight.
pub struct TrJob {
    /// The AI call, when the AI backend is doing it.
    call: Option<u64>,
    /// The thread doing MyMemory or Google.
    rx: Option<Receiver<Result<String, String>>>,
    target: String,
    provider: &'static str,
    marker: String,
}

#[derive(Default)]
pub struct TrState {
    job: Option<TrJob>,
}

fn http() -> ureq::Agent {
    ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(20)).timeout(Duration::from_secs(60)).build()
}

fn my_memory(text: &str, source: &str, target: &str, email: &str) -> Result<String, String> {
    let mut out = String::new();
    for chunk in tr::chunk_text(text, tr::MYMEMORY_CHUNK) {
        let mut r = http().get("https://api.mymemory.translated.net/get").query("q", &chunk).query("langpair", &format!("{source}|{target}"));
        if !email.is_empty() {
            r = r.query("de", email);
        }
        let body: serde_json::Value = match r.call() {
            Ok(resp) => resp.into_json().map_err(|e| format!("MyMemory request failed: {e}"))?,
            Err(ureq::Error::Status(_, resp)) => resp.into_json().map_err(|e| format!("MyMemory request failed: {e}"))?,
            Err(e) => return Err(format!("MyMemory request failed: {e}")),
        };
        out.push_str(&tr::parse_mymemory(&body)?);
    }
    Ok(out)
}

fn google(text: &str, source: &str, target: &str, key: &str) -> Result<String, String> {
    let mut body = serde_json::json!({"q": text, "target": target, "format": "text"});
    if !source.is_empty() {
        body["source"] = source.into();
    }
    let url = format!("https://translation.googleapis.com/language/translate/v2?key={}", key.replace('%', "%25").replace('&', "%26").replace('#', "%23").replace(' ', "%20"));
    let v: serde_json::Value = match http().post(&url).send_json(body) {
        Ok(resp) => resp.into_json().map_err(|e| format!("Google request failed: {e}"))?,
        Err(ureq::Error::Status(_, resp)) => resp.into_json().map_err(|e| format!("Google request failed: {e}"))?,
        Err(e) => return Err(format!("Google request failed: {e}")),
    };
    tr::parse_google(&v).map_err(|m| if v["error"].is_object() { format!("Google request failed: {m}") } else { m })
}

impl App {
    /// The `translate` command.
    pub fn run_translate(&mut self, ctx: &egui::Context) {
        if self.ai.tr.job.is_some() {
            return self.say("Already translating.", ctx);
        }
        let (from, to) = {
            let s = &self.tabs[self.active].editor.sel;
            (s.anchor.min(s.head), s.anchor.max(s.head))
        };
        if from == to {
            return self.say("Select some text to translate.", ctx);
        }
        let text = self.tabs[self.active].editor.doc.text_in(from, to).trim().to_string();
        if text.is_empty() {
            return self.say("Selection has no text to translate.", ctx);
        }
        let s = &self.settings.ai;
        let target = if s.tr_target.is_empty() { "en".to_string() } else { s.tr_target.to_lowercase() };
        let source_setting = if s.tr_source.is_empty() { "auto".to_string() } else { s.tr_source.to_lowercase() };
        let cfg = self.ai_config();
        let provider = match s.tr_provider.as_str() {
            "mymemory" => "mymemory",
            "anthropic" => "anthropic",
            "google" => "google",
            _ => if cfg.configured() { "anthropic" } else { "mymemory" },
        };
        let delim = self.settings.warning_delim.clone();
        let (email, gkey) = (s.my_memory_email.trim().to_string(), s.google_key.trim().to_string());
        let target_name = tr::language_name(&target);
        let mut job = TrJob { call: None, rx: None, target: target_name.clone(), provider: "", marker: String::new() };
        match provider {
            "anthropic" => {
                if !self.ai_gate(ctx) {
                    return;
                }
                let (label, marker) = match cfg.provider {
                    cardmirror_core::llm::Provider::OpenRouter => ("OpenRouter", "OPENROUTER".to_string()),
                    cardmirror_core::llm::Provider::Gemini => ("Gemini", "GEMINI".to_string()),
                    cardmirror_core::llm::Provider::Anthropic => ("Anthropic", tr::model_marker_name(&cfg.resolve_model())),
                };
                job.provider = label;
                job.marker = tr::build_marker(&marker, &delim);
                let req = Request { system: Some(tr::ai_system_prompt(&target_name)), messages: vec![Message::user(text)], max_tokens: Some(tr::AI_MAX_TOKENS), ..Default::default() };
                job.call = Some(self.ai.hub.call(cfg, req, None, false, ctx));
            }
            "google" => {
                if gkey.is_empty() {
                    return self.say("Add a Google Cloud Translation API key under Settings \u{2192} AI \u{2192} Translation.", ctx);
                }
                job.provider = "Google";
                job.marker = tr::build_marker("GOOGLE TRANSLATE", &delim);
                let src = if source_setting == "auto" { String::new() } else { source_setting };
                let (tx, rx) = channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(google(&text, &src, &target, &gkey));
                    c.request_repaint();
                });
                job.rx = Some(rx);
            }
            _ => {
                job.provider = "MyMemory";
                job.marker = tr::build_marker("MYMEMORY", &delim);
                let (tx, rx) = channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let r = (|| {
                        let source = if source_setting == "auto" { tr::detect_source(&text) } else { source_setting };
                        if source.is_empty() {
                            return Err("Could not detect the source language. Pick one under Settings \u{2192} AI \u{2192} Translation.".to_string());
                        }
                        if source == target {
                            return Ok(text.clone());
                        }
                        my_memory(&text, &source, &target, &email)
                    })();
                    let _ = tx.send(r);
                    c.request_repaint();
                });
                job.rx = Some(rx);
            }
        }
        self.say(format!("Translating to {target_name}\u{2026}"), ctx);
        self.ai.tr.job = Some(job);
    }

    pub fn translate_owns(&self, id: u64) -> bool {
        self.ai.tr.job.as_ref().map_or(false, |j| j.call == Some(id))
    }

    /// The AI backend answered.
    pub fn translate_done(&mut self, res: Result<Reply, LlmError>, ctx: &egui::Context) {
        match res {
            Ok(r) => {
                let cut = r.stop_reason.as_deref() == Some("max_tokens");
                self.translate_finish(Ok(r.text.trim().to_string()), cut, ctx)
            }
            Err(e) => self.translate_finish(Err(e.to_string()), false, ctx),
        }
    }

    /// Poll the MyMemory / Google thread.
    pub fn translate_frame(&mut self, ctx: &egui::Context) {
        let got = self.ai.tr.job.as_ref().and_then(|j| j.rx.as_ref()).and_then(|rx| rx.try_recv().ok());
        if let Some(r) = got {
            self.translate_finish(r, false, ctx);
        }
    }

    fn translate_finish(&mut self, res: Result<String, String>, truncated: bool, ctx: &egui::Context) {
        let Some(job) = self.ai.tr.job.take() else { return };
        match res {
            Ok(text) => {
                let mut out = if self.settings.ai.tr_no_marker { text } else { format!("{}\n{}", job.marker, text) };
                if truncated {
                    // Rides in the clipboard text so a cut-off translation can't be pasted unnoticed.
                    out.push_str("\n[TRANSLATION INCOMPLETE \u{2014} OUTPUT LENGTH LIMIT REACHED]");
                }
                ctx.copy_text(out);
                let msg = if truncated {
                    "Translation hit the output length limit and was CUT OFF \u{2014} the copied text is incomplete. Translate a smaller selection.".to_string()
                } else {
                    format!("Translated to {} ({}) \u{2014} copied to clipboard.", job.target, job.provider)
                };
                self.say(msg, ctx);
            }
            Err(e) => self.status = Some((format!("Translate failed: {e}"), f64::MAX)),
        }
    }

    pub fn translate_settings_ui(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings.ai;
        ui.label("Translation (the Translate command copies the result; your selection stays)");
        ui.horizontal(|ui| {
            ui.label("Backend");
            for (k, l) in [("auto", "Auto"), ("mymemory", "MyMemory"), ("anthropic", "AI provider"), ("google", "Google")] {
                let on = if s.tr_provider.is_empty() { k == "auto" } else { s.tr_provider == k };
                if ui.radio(on, l).clicked() {
                    s.tr_provider = k.to_string();
                }
            }
        });
        let pick = |ui: &mut egui::Ui, label: &str, cur: &mut String, auto: bool| {
            ui.horizontal(|ui| {
                ui.label(label);
                let shown = if cur.is_empty() || (cur == "auto" && !auto) { if auto { "Auto-detect".to_string() } else { "English".to_string() } } else { tr::language_name(cur) };
                egui::ComboBox::from_id_salt(label).selected_text(shown).show_ui(ui, |ui| {
                    if auto && ui.selectable_label(cur == "auto" || cur.is_empty(), "Auto-detect").clicked() {
                        *cur = "auto".into();
                    }
                    for (c, n) in tr::LANGUAGES {
                        if ui.selectable_label(cur == c, *n).clicked() {
                            *cur = c.to_string();
                        }
                    }
                });
            });
        };
        pick(ui, "Translate from", &mut s.tr_source, true);
        pick(ui, "Translate to", &mut s.tr_target, false);
        ui.horizontal(|ui| {
            ui.label("MyMemory email (raises the daily limit)");
            ui.add(egui::TextEdit::singleline(&mut s.my_memory_email).desired_width(220.0));
        });
        ui.horizontal(|ui| {
            ui.label("Google Cloud Translation key");
            ui.add(egui::TextEdit::singleline(&mut s.google_key).password(true).desired_width(220.0));
        });
        let mut m = !s.tr_no_marker;
        if ui.checkbox(&mut m, "Prepend a \u{201c}translation by\u{201d} marker").changed() {
            s.tr_no_marker = !m;
        }
    }
}
