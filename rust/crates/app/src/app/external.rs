//! Text sent in by other apps (`external-consent.ts`, `external-insert-host.ts`
//! and its siblings): who may send, the question asked the first time, and
//! putting what arrives into the right document. The server is `bridge.rs`.

use cardmirror_core::external;
use cardmirror_core::plugin_extract::{parse_token, resolve_source, Source};
use cardmirror_core::{Pos, Selection};
use eframe::egui::{self, Key, RichText};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{App, Tab};
use crate::bridge::{fail, Answer, Bridge, Insert, Op};
use crate::chrome;

/// What was answered for one app (`ExternalAppConsent`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Consent {
    pub id: String,
    pub allow: bool,
    pub first_seen: String,
    pub last_seen: String,
}

/// How many requests of one app wait for its question to be answered.
const MAX_WAITING: usize = 10;
/// An unanswered question goes away after this long.
const ASK_SECS: f64 = 180.0;
const UNKNOWN_EVERY_SECS: f64 = 60.0;

struct Question {
    app: String,
    label: String,
    waiting: Vec<Op>,
    until: f64,
}

#[derive(Default)]
pub(super) struct External {
    bridge: Option<Bridge>,
    tried: bool,
    questions: Vec<Question>,
    /// The "it didn't say who it is" dialog is up; it shows once a run.
    unknown_open: bool,
    unknown_shown: bool,
    unknown_at: Option<f64>,
}

#[derive(Debug, PartialEq)]
enum Gate {
    Allow,
    Deny,
    Off,
    Unidentified,
    Ask,
}

/// `ConsentGate.check`.
fn gate(policy: &str, apps: &[Consent], app: Option<&str>) -> Gate {
    match (policy, app) {
        ("off", _) => Gate::Off,
        ("open", _) => Gate::Allow,
        (_, None) => Gate::Unidentified,
        (_, Some(id)) => match apps.iter().find(|c| c.id == id) {
            Some(c) if c.allow => Gate::Allow,
            Some(_) => Gate::Deny,
            None => Gate::Ask,
        },
    }
}

impl External {
    pub(super) fn close(&self) {
        if let Some(b) = &self.bridge {
            b.close();
        }
    }
}

impl App {
    /// Serve what other apps sent since the last frame.
    pub(super) fn external_tick(&mut self, ctx: &egui::Context) {
        if !self.external.tried {
            self.external.tried = true;
            let c = ctx.clone();
            self.external.bridge = Bridge::start(move || c.request_repaint());
        }
        let Some(b) = &self.external.bridge else { return };
        let requests: Vec<_> = b.requests.try_iter().collect();
        for r in requests {
            if r.take() {
                let a = self.external_call(r.op.clone(), r.app.as_deref(), ctx);
                r.answer(a);
            }
        }
    }

    fn external_call(&mut self, op: Op, app: Option<&str>, ctx: &egui::Context) -> Answer {
        let now = ctx.input(|i| i.time);
        match gate(&self.settings.prefs.external_insert, &self.settings.prefs.external_apps, app) {
            Gate::Off => return fail("inserts-disabled"),
            Gate::Deny => return fail("not-allowed"),
            Gate::Unidentified => {
                if self.external.unknown_at.is_none_or(|t| now - t >= UNKNOWN_EVERY_SECS) {
                    self.external.unknown_at = Some(now);
                    if self.external.unknown_shown {
                        self.say("An external app tried to insert content without identifying itself \u{2014} update it to continue.", ctx);
                    } else {
                        self.external.unknown_shown = true;
                        self.external.unknown_open = true;
                    }
                }
                return (200, json!({ "ok": false, "error": "unidentified", "message": "This CardMirror requires apps to identify themselves with an X-App-Id header. Update the sending app." }));
            }
            Gate::Ask => {
                let pending = match &op {
                    Op::Docs => json!({ "ok": true, "docs": null, "pending": "consent" }),
                    Op::Insert(_) => json!({ "ok": true, "inserted": false, "pending": "consent" }),
                    Op::Jump(_) => json!({ "ok": true, "jumped": false, "pending": "consent" }),
                    Op::Replace { .. } | Op::InsertAfter { .. } => json!({ "ok": true, "pending": "consent" }),
                };
                return if self.external_ask(app.unwrap_or_default(), op, now) { (200, pending) } else { fail("not-allowed") };
            }
            Gate::Allow => {}
        }
        let a = self.external_do(op, ctx);
        if a.1["ok"] == true {
            if let Some(c) = app.and_then(|id| self.settings.prefs.external_apps.iter_mut().find(|c| c.id == id)) {
                c.last_seen = crate::editor::iso_now();
            }
        }
        a
    }

    /// Hold a request behind its app's question. False = too many wait.
    fn external_ask(&mut self, app: &str, op: Op, now: f64) -> bool {
        // Nothing to do for a list of documents once allowed: the app asks again.
        let op = (op != Op::Docs).then_some(op);
        if let Some(q) = self.external.questions.iter_mut().find(|q| q.app == app) {
            if q.waiting.len() >= MAX_WAITING {
                return false;
            }
            q.waiting.extend(op);
            return true;
        }
        let label = crate::plugins::app_label(app).unwrap_or_else(|| app.to_string());
        self.external.questions.push(Question { app: app.into(), label, waiting: op.into_iter().collect(), until: now + ASK_SECS });
        true
    }

    fn external_do(&mut self, op: Op, ctx: &egui::Context) -> Answer {
        // It may land in a window that isn't being drawn.
        ctx.request_repaint();
        match op {
            Op::Docs => {
                let front = self.external_window();
                let docs: Vec<_> = self
                    .external_windows()
                    .into_iter()
                    .flat_map(|(win, tabs)| tabs.iter().map(move |t| (win, t)))
                    .map(|(win, t)| json!({ "target": t.uid.to_string(), "title": t.path.is_some().then_some(&t.title), "focusedWindow": win == front, "isSpeech": self.speech == Some(t.uid) }))
                    .collect();
                (200, json!({ "ok": true, "docs": docs }))
            }
            Op::Insert(i) => self.external_insert(&i),
            Op::Jump(token) => self.external_jump(&token, ctx),
            Op::Replace { source, text } => self.external_write(&source, |t, i| {
                t.editor.external_replace(i, &text);
                i
            }),
            Op::InsertAfter { source, text } => self.external_write(&source, |t, i| t.editor.external_insert_after(i, &text)),
        }
    }

    /// The window last worked in. Flow apps send without taking CardMirror
    /// to the front, so "focused" alone would find nothing.
    fn external_window(&self) -> u64 {
        if self.others.iter().any(|w| w.id == self.dialog_win) { self.dialog_win } else { self.win_id }
    }

    fn external_windows(&self) -> Vec<(u64, &[Tab])> {
        std::iter::once((self.win_id, &self.tabs[..])).chain(self.others.iter().map(|w| (w.id, &w.tabs[..]))).collect()
    }

    fn external_insert(&mut self, i: &Insert) -> Answer {
        let uid = match &i.target {
            Some(t) => match t.parse().ok().filter(|u| self.all_tabs().any(|t| t.uid == *u)) {
                Some(u) => u,
                None => return fail("target-not-found"),
            },
            None => {
                let front = self.external_window();
                let (home, tab) = match self.others.iter().find(|w| w.id == front) {
                    Some(w) => (w.home_open, w.tabs.get(w.active)),
                    None => (self.home_open, self.tabs.get(self.active)),
                };
                match tab.filter(|_| !home) {
                    Some(t) => t.uid,
                    None => return fail("no-target-doc"),
                }
            }
        };
        let Some(t) = self.tab_by_uid_mut(uid) else { return fail("no-target-doc") };
        if t.editor.locked() {
            return fail("doc-readonly");
        }
        let heads = t.editor.external_insert(i);
        let title = t.title.clone();
        let mut out = json!({ "ok": true, "inserted": true, "docTitle": title });
        if !heads.is_empty() {
            // A document named by the caller keeps the id it has or none: the
            // user isn't looking at it, and an id is written into its file.
            let id = if i.target.is_some() { t.editor.doc.doc_id.clone() } else { Some(self.external_doc_id(uid)) };
            if let (Some(id), Some(t)) = (id, self.tab_by_uid_mut(uid)) {
                let sources: Vec<String> = heads.iter().map(|&h| external::token_for(&t.editor.doc, h, &id, &title, None)).collect();
                out["sources"] = json!(sources);
            }
        }
        (200, out)
    }

    /// The document's id, made and written into its file if it has none.
    fn external_doc_id(&mut self, uid: u64) -> String {
        let Some(t) = self.tab_by_uid_mut(uid) else { return String::new() };
        if let Some(id) = &t.editor.doc.doc_id {
            return id.clone();
        }
        let id = cardmirror_core::new_heading_id();
        t.editor.doc.doc_id = Some(id.clone());
        if let Some(p) = t.path.clone() {
            self.stamp_doc_id(&p, &id);
        }
        id
    }

    /// The first open document a token belongs to.
    fn external_holder(&self, s: &Source) -> Option<(u64, u64)> {
        self.external_windows().into_iter().find_map(|(w, tabs)| tabs.iter().find(|t| t.editor.doc.doc_id.as_deref() == Some(s.doc_id.as_str())).map(|t| (w, t.uid)))
    }

    /// Change the line a token names, quietly: no window comes forward and
    /// nothing scrolls. `edit` returns the line its new token is for.
    fn external_write(&mut self, token: &str, edit: impl FnOnce(&mut Tab, usize) -> usize) -> Answer {
        let Some(s) = parse_token(token) else { return (400, fail("bad-request").1) };
        let titled = |e: &str| (200, json!({ "ok": false, "error": e, "docTitle": s.doc_title }));
        let Some(t) = self.external_holder(&s).and_then(|(_, uid)| self.tab_by_uid_mut(uid)) else { return titled("doc-not-open") };
        if t.editor.closed_to_apps() {
            return fail("doc-readonly");
        }
        let i = match external::target(&t.editor.doc, &s) {
            Ok(i) => i,
            Err(e) => return titled(e),
        };
        let n = edit(t, i);
        let scope = s.scope_id.clone().or(s.heading_id.clone());
        (200, json!({ "ok": true, "source": external::token_for(&t.editor.doc, n, &s.doc_id, &s.doc_title, scope) }))
    }

    /// Show the line a token names, bringing its window to the front.
    fn external_jump(&mut self, token: &str, ctx: &egui::Context) -> Answer {
        let Some(s) = parse_token(token) else { return (400, fail("bad-request").1) };
        let missing = |e: &str| (200, json!({ "ok": false, "error": e, "docTitle": s.doc_title }));
        let Some((win, uid)) = self.external_holder(&s) else { return missing("doc-not-open") };
        let Some(t) = self.tab_by_uid_mut(uid) else { return missing("doc-not-open") };
        let Some(i) = resolve_source(&t.editor.doc, &s) else { return missing("not-found") };
        t.editor.sel = Selection::caret(Pos::new(i, 0));
        t.editor.scroll_to_cursor = true;
        if let Some(w) = self.others.iter_mut().find(|w| w.id == win) {
            w.home_open = false;
            w.show_uid(uid);
        } else if let Some(i) = self.tabs.iter().position(|t| t.uid == uid) {
            self.home_open = false;
            self.active = i;
            let slot = self.slot_of.get(&uid).copied().unwrap_or(self.focused_slot);
            self.focused_slot = slot;
            self.slot_active[slot] = Some(uid);
            self.refocus_editor = true;
        }
        self.focus_window(win, ctx);
        (200, json!({ "ok": true }))
    }

    /// The first-time question for an app, and the notice about one that
    /// didn't say who it is.
    pub(super) fn external_dialogs(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.external.questions.retain(|q| q.until > now);
        if self.external.unknown_open {
            let shown = chrome::route_dialog(ctx, "external-unknown", 460.0, |ui| {
                chrome::route_header(ui, "External app blocked");
                ui.add(egui::Label::new(RichText::new("An external app tried to insert content into your documents, but it did not identify itself, so CardMirror turned it away. This usually means the app predates CardMirror\u{2019}s app permissions \u{2014} update the app you were sending from, then try again.").size(14.4)).wrap());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| chrome::primary_button(ui, "OK", true).clicked()).inner || ui.input(|i| i.key_pressed(Key::Enter))
            });
            self.external.unknown_open = shown == Some(false);
            return;
        }
        let Some(q) = self.external.questions.first() else { return };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((q.until - now).clamp(0.1, ASK_SECS)));
        let label = q.label.clone();
        const CHOICES: [(&str, &str); 3] = [
            ("Always Allow", "Let it insert content, update or add to lines it took, and jump to sources from now on."),
            ("Allow Once", "Just this time \u{2014} ask again on its next send."),
            ("Deny", "Block it. Change later in Settings \u{2192} Plugins \u{2192} External apps."),
        ];
        let mut pick = [Key::Num1, Key::Num2, Key::Num3].iter().position(|k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, *k)));
        // The digit also arrives as typed text, which the document must not get.
        if pick.is_some() {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if matches!(t.as_str(), "1" | "2" | "3"))));
        }
        let open = chrome::route_dialog(ctx, "external-consent", 640.0, |ui| {
            let w = ui.available_width();
            chrome::route_header(ui, &format!("{label} wants to insert content into your documents and update lines it has taken from them."));
            for (i, (t, s)) in CHOICES.into_iter().enumerate() {
                if chrome::route_card(ui, egui::vec2(w, 54.9), t, s, Some(&(i + 1).to_string()), false, false, true).clicked() {
                    pick = Some(i);
                }
            }
        })
        .is_some();
        if pick.is_none() && open {
            return;
        }
        // Closed without an answer: nothing is recorded, and it asks again.
        let q = self.external.questions.remove(0);
        if let Some(allow @ (0 | 2)) = pick {
            let now = crate::editor::iso_now();
            self.settings.prefs.external_apps.push(Consent { id: q.app, allow: allow == 0, first_seen: now.clone(), last_seen: now });
        }
        if matches!(pick, Some(0 | 1)) {
            for op in q.waiting {
                self.external_do(op, ctx);
            }
        }
    }

    /// Settings → Plugins → External apps: every app that has been answered.
    pub(super) fn external_apps_editor(&mut self, ui: &mut egui::Ui) {
        // The answers count only while each app is asked about.
        let on = self.settings.prefs.external_insert == "ask";
        ui.add_enabled_ui(on, |ui| {
            if self.settings.prefs.external_apps.is_empty() {
                ui.label(RichText::new("No external apps have asked to insert yet.").weak());
                return;
            }
            let mut forget = None;
            for (i, c) in self.settings.prefs.external_apps.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(&c.id).on_hover_text(format!("Last used {}", c.last_seen.get(..10).unwrap_or(&c.last_seen)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Forget").on_hover_text("Forget this app (it will ask again next time)").clicked() {
                            forget = Some(i);
                        }
                        egui::ComboBox::from_id_salt(("external-app", i)).width(110.0).selected_text(if c.allow { "Allowed" } else { "Denied" }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut c.allow, true, "Allowed");
                            ui.selectable_value(&mut c.allow, false, "Denied");
                        });
                    });
                });
            }
            if let Some(i) = forget {
                self.settings.prefs.external_apps.remove(i);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_send() {
        let apps = [Consent { id: "ebb".into(), allow: true, ..Default::default() }, Consent { id: "bad".into(), ..Default::default() }];
        let g = |policy, app| gate(policy, &apps, app);
        assert_eq!([g("ask", Some("ebb")), g("ask", Some("bad")), g("ask", Some("new")), g("ask", None)], [Gate::Allow, Gate::Deny, Gate::Ask, Gate::Unidentified]);
        // "Allow all" lets in the older apps that don't say who they are.
        assert_eq!([g("open", None), g("open", Some("bad")), g("off", Some("ebb"))], [Gate::Allow, Gate::Allow, Gate::Off]);
    }
}
