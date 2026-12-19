//! Signed-in relay accounts (`pairing-ipc.ts`: the blog-account entitlement).
//! A one-time connect code from the blog links this machine to a membership;
//! the relay mints an entitlement bound to this machine's routing id, which
//! stands in for the shared relay token on the official relay and is renewed
//! quietly inside its last day. What the relay answers means (seat limit,
//! eviction, a lapsed membership) is `core::account`.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use eframe::egui;
use serde_json::{json, Value};

use cardmirror_core::account::*;

use super::App;

/// The official relay (what an empty relay URL means).
pub const OFFICIAL_RELAY: &str = "https://scouting-assistant.up.railway.app/relay";

struct Done {
    /// A code-less renewal (no person asked).
    renewal: bool,
    res: Result<(u16, Value), String>,
}

pub struct Account {
    state: Option<EntitlementState>,
    loaded: bool,
    lapsed: bool,
    /// Earliest time (epoch ms) the automatic renewal may try again.
    not_before: u64,
    busy: bool,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    pub code: String,
    /// What the last attempt said.
    message: String,
    /// A seat-limit answer waiting for the person to pick a seat or confirm.
    confirm: Option<(String, ConnectOutcome)>,
    pub evicted: bool,
}

impl Default for Account {
    fn default() -> Self {
        let (tx, rx) = channel();
        Account { state: None, loaded: false, lapsed: false, not_before: 0, busy: false, tx, rx, code: String::new(), message: String::new(), confirm: None, evicted: false }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// In this app's own folder, not the Electron app's: each app is a seat of
/// its own, with its own keys, and renews its own link.
fn file_path() -> Option<std::path::PathBuf> {
    crate::shared::own_dir().map(|d| d.join("pairing-entitlement.json"))
}

/// Machine name for the relay's seat picker: "host (platform)".
pub(super) fn device_label() -> String {
    let host = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).or_else(|_| std::fs::read_to_string("/etc/hostname")).unwrap_or_default();
    let host = host.trim().trim_end_matches(".local");
    let plat = if cfg!(target_os = "macos") { "macOS" } else if cfg!(windows) { "Windows" } else { "Linux" };
    format!("{}({plat})", if host.is_empty() { String::new() } else { format!("{host} ") }).chars().take(64).collect()
}

impl Account {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.state = file_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| parse_stored(&v));
    }

    fn persist(&self) {
        let Some(p) = file_path() else { return };
        match &self.state {
            Some(s) => {
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Ok(t) = serde_json::to_string(s) {
                    let _ = std::fs::write(p, t);
                }
            }
            None => {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    /// The entitlement usable as a bearer now.
    pub fn valid(&self) -> Option<String> {
        entitlement_if_valid(self.state.as_ref(), now_ms()).map(|s| s.entitlement.clone())
    }
}

impl App {
    pub(super) fn official_relay(&self) -> bool {
        let u = self.settings.relay_url.trim().trim_end_matches('/');
        u.is_empty() || u == OFFICIAL_RELAY
    }

    /// The relay's URL, bearer and (when the bearer is an entitlement) this
    /// machine's routing id: your own token first, else a linked account on
    /// the official relay.
    pub(super) fn relay_creds(&mut self) -> (String, String, Option<String>) {
        self.account.load();
        let url = if self.settings.relay_url.trim().is_empty() { OFFICIAL_RELAY.to_string() } else { self.settings.relay_url.trim().to_string() };
        let own = self.settings.relay_token.trim();
        if !own.is_empty() {
            return (url, own.to_string(), None);
        }
        if self.official_relay() {
            if let Some(e) = self.account.valid() {
                return (url, e, Some(self.sharing.keys.own_routing_id()));
            }
        }
        (url, option_env!("PAIRING_TOKEN").unwrap_or("").to_string(), None)
    }

    fn account_post(&self, path: &'static str, bearer: Option<String>, body: Value, renewal: bool, ctx: &egui::Context) {
        let url = format!("{}{path}", if self.settings.relay_url.trim().is_empty() { OFFICIAL_RELAY.to_string() } else { self.settings.relay_url.trim().trim_end_matches('/').to_string() });
        let (tx, ctx) = (self.account.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout(Duration::from_secs(15)).build();
            let mut r = agent.post(&url).set("Content-Type", "application/json").set("X-CardMirror-Version", crate::collab::PROTOCOL_VERSION);
            if let Some(b) = bearer {
                r = r.set("Authorization", &format!("Bearer {b}"));
            }
            let res = match r.send_json(body) {
                Ok(resp) => Ok((resp.status(), resp.into_json::<Value>().unwrap_or(json!({})))),
                Err(ureq::Error::Status(code, resp)) => Ok((code, resp.into_json::<Value>().unwrap_or(json!({})))),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(Done { renewal, res });
            ctx.request_repaint();
        });
    }

    /// `connectAccount`: a pasted code binds, no code renews (presenting the stored entitlement).
    fn account_connect(&mut self, code: &str, confirm_evict: bool, evict: Option<String>, ctx: &egui::Context) {
        self.account.load();
        self.account.busy = true;
        let renewal = code.trim().is_empty();
        if !renewal {
            self.account.not_before = 0;
        }
        let bearer = if renewal { self.account.state.as_ref().map(|s| s.entitlement.clone()) } else { None };
        let mut body = json!({"connectCode": code.trim(), "routingCode": self.sharing.keys.own_routing_id(), "confirmEvict": confirm_evict, "deviceLabel": device_label()});
        if let Some(e) = evict {
            body["evict"] = json!(e);
        }
        self.account_post("/connect", bearer, body, renewal, ctx);
    }

    fn account_disconnect(&mut self, ctx: &egui::Context) {
        // The mirror goes first, while this machine can still say so.
        self.end_mirror("account");
        self.account.load();
        let ent = self.account.state.take().map(|s| s.entitlement);
        self.account.lapsed = false;
        self.account.not_before = 0;
        self.account.confirm = None;
        self.account.message.clear();
        self.account.persist();
        // The seat is released after the local wipe, best-effort.
        if let Some(e) = ent {
            let body = json!({"routingCode": self.sharing.keys.own_routing_id()});
            let (url, ctx) = (format!("{}/disconnect", if self.settings.relay_url.trim().is_empty() { OFFICIAL_RELAY.to_string() } else { self.settings.relay_url.trim().trim_end_matches('/').to_string() }), ctx.clone());
            std::thread::spawn(move || {
                let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout(Duration::from_secs(5)).build();
                let _ = agent.post(&url).set("Authorization", &format!("Bearer {e}")).set("X-CardMirror-Version", crate::collab::PROTOCOL_VERSION).send_json(body);
                ctx.request_repaint();
            });
        }
    }

    /// Every frame: take in answers, and renew quietly when due.
    pub(super) fn account_frame(&mut self, ctx: &egui::Context) {
        self.account.load();
        while let Ok(d) = self.account.rx.try_recv() {
            self.account.busy = false;
            let (outcome, next, evicted) = match d.res {
                Err(e) => {
                    eprintln!("[account] connect failed: {e}");
                    (ConnectOutcome { error: Some("network".into()), ..Default::default() }, None, false)
                }
                Ok((status, body)) => {
                    let i = interpret_connect(status, &body, self.account.state.as_ref());
                    (i.outcome, i.next, i.evicted)
                }
            };
            self.account.not_before = now_ms() + renewal_retry_delay_ms(&outcome);
            self.account.lapsed = next_lapsed(self.account.lapsed, &outcome, evicted);
            if let Some(n) = next {
                self.account.state = n;
                self.account.persist();
            }
            if evicted {
                self.account.evicted = true;
            }
            if outcome.ok {
                self.account.confirm = None;
                self.account.code.clear();
                self.account.evicted = false;
            }
            if !d.renewal {
                self.account.message = match outcome.error.as_deref() {
                    None => "Linked.".into(),
                    Some("seatLimit") => {
                        self.account.confirm = Some((self.account.code.clone(), outcome.clone()));
                        String::new()
                    }
                    Some("badCode") => "That connect code isn't valid, or it expired. Get a new one from the blog page.".into(),
                    Some("subscription") => "Your membership isn't active.".into(),
                    Some("unsupported") => "This relay doesn't support accounts.".into(),
                    Some("network") => "Couldn't reach the relay.".into(),
                    Some("evicted") => "This machine was unlinked from the account.".into(),
                    Some(e) => format!("The relay answered: {e}."),
                };
            }
        }
        if !self.account.busy && self.official_relay() && self.settings.relay_token.trim().is_empty() {
            if let Some(s) = self.account.state.clone() {
                if renewal_due(&s, now_ms()) && now_ms() >= self.account.not_before {
                    self.account_connect("", false, None, ctx);
                }
            }
        }
        if self.account.busy {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    /// Settings → Collaboration: link this machine to a blog membership.
    pub(super) fn account_settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.account.load();
        match self.account.state.clone() {
            Some(s) => {
                let days = (s.expires_at.saturating_sub(now_ms()) / 86_400_000) as u64;
                ui.label(format!("Linked{}. Renews on its own ({} day{} left on this machine's pass).", if s.email.is_empty() { String::new() } else { format!(" to {}", s.email) }, days, if days == 1 { "" } else { "s" }));
                if self.account.lapsed {
                    ui.colored_label(egui::Color32::from_rgb(0xD9, 0x9A, 0x1E), "Your membership isn't active, so the pass can't renew.");
                }
                if ui.button("Disconnect").on_hover_text("Unlink this machine and free its seat").clicked() {
                    self.account_disconnect(ctx);
                }
            }
            None => {
                if self.account.evicted {
                    ui.colored_label(egui::Color32::from_rgb(0xD9, 0x9A, 0x1E), "This machine was unlinked from the account (its seat was taken). Link it again with a new code.");
                }
                crate::chrome::setting_row(ui, "Connect code", None, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.account.code).hint_text("from the blog page").desired_width(220.0));
                    let go = !self.account.busy && !self.account.code.trim().is_empty();
                    if ui.add_enabled(go, egui::Button::new(if self.account.busy { "Connecting\u{2026}" } else { "Connect" })).clicked() {
                        let code = self.account.code.clone();
                        self.account.message.clear();
                        self.account_connect(&code, false, None, ctx);
                    }
                });
            }
        }
        if !self.account.message.is_empty() {
            ui.label(&self.account.message);
        }
        if let Some((code, o)) = self.account.confirm.clone() {
            ui.group(|ui| {
                ui.label(format!("Your membership allows {} machine{}. Unlink one to link this machine:", o.limit.unwrap_or(0), if o.limit == Some(1) { "" } else { "s" }));
                let mut pick: Option<String> = None;
                if o.candidates.is_empty() {
                    if let Some((rc, bound)) = &o.would_evict {
                        ui.label(format!("The machine linked longest ago ({}) will be unlinked.", if bound.is_empty() { rc.as_str() } else { bound.as_str() }));
                        if ui.button("Unlink it and link this one").clicked() {
                            pick = Some(String::new());
                        }
                    }
                }
                for c in &o.candidates {
                    ui.horizontal(|ui| {
                        ui.label(if c.label.is_empty() { c.routing_code.chars().take(12).collect::<String>() } else { c.label.clone() });
                        if !c.last_seen_at.is_empty() {
                            ui.small(format!("last seen {}", c.last_seen_at));
                        }
                        if ui.button("Unlink this one").clicked() {
                            pick = Some(c.routing_code.clone());
                        }
                    });
                }
                if ui.button("Cancel").clicked() {
                    self.account.confirm = None;
                }
                if let Some(p) = pick {
                    let retry = o.retry_code.clone().unwrap_or(code);
                    self.account.confirm = None;
                    self.account_connect(&retry, true, (!p.is_empty()).then_some(p), ctx);
                }
            });
        }
    }
}
