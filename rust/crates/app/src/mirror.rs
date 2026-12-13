//! One inbox across your two computers (`pairing-mirror.ts`): whatever either
//! machine receives, tags, annotates, archives or deletes ends up the same on
//! the other. The wire format and every rule are the Electron app's, so the
//! two editions mirror with each other.
//!
//! Linking: the code of the other machine is typed on one of them. Each half
//! of the link key is sealed to the machine it is for, so only the two real
//! machines can compute the key, and every later message carries an HMAC
//! under it. The relay vouches that both are on one Debate Decoded account.
//!
//! Who wins: a delete always does; archived wins a tie; notes written apart
//! are both kept; tags changed apart are combined; of two subjects the later.
//! "Apart" is told by a counter per machine, not the clock. Nothing depends
//! on one message arriving: the machines compare summaries when the link
//! comes up, when the connection returns and every half hour.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::Sha256;

use crate::pairing::InboxItem;

/// How many times each machine has changed a field.
pub type Version = BTreeMap<String, u64>;

/// Per-field versions kept on an inbox item once mirroring is in use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemSync {
    pub arc: Version,
    pub note: Version,
    pub tags: Version,
    pub subj: Version,
    #[serde(rename = "subjAt")]
    pub subj_at: f64,
}

pub const NOTE_MAX: usize = 20_000;
const DIVIDER: &str = "\n\n\u{2014}\u{2014}\u{2014}\n\n";
const TOMB_TTL: f64 = 180.0 * 24.0 * 3600.0 * 1000.0;
const PENDING_TTL: f64 = 3.0 * 3600.0 * 1000.0;
const BATCH_BYTES: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    Same,
    Local,
    Remote,
    Apart,
}

fn compare(a: &Version, b: &Version) -> Order {
    let get = |v: &Version, k: &str| v.get(k).copied().unwrap_or(0);
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let ahead = keys.iter().any(|k| get(a, k) > get(b, k));
    let behind = keys.iter().any(|k| get(a, k) < get(b, k));
    match (ahead, behind) {
        (true, true) => Order::Apart,
        (true, false) => Order::Local,
        (false, true) => Order::Remote,
        _ => Order::Same,
    }
}

fn join(a: &Version, b: &Version) -> Version {
    let mut out = a.clone();
    for (k, v) in b {
        let e = out.entry(k.clone()).or_insert(0);
        *e = (*e).max(*v);
    }
    out
}

fn clean_version(v: &Value) -> Version {
    v.as_object().into_iter().flatten().filter_map(|(k, v)| v.as_u64().filter(|n| *n > 0 && k.len() <= 64).map(|n| (k.clone(), n))).collect()
}

fn clean_tags<'a>(raw: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in raw {
        let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
        let t = t.trim().to_string();
        if !t.is_empty() && out.len() < 30 && !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t);
        }
    }
    out
}

/// An item's changeable state (`WireMeta`).
#[derive(Clone, Debug, PartialEq)]
struct Meta {
    id: String,
    read: bool,
    arc: bool,
    note: String,
    tags: Vec<String>,
    subj: String,
    sync: ItemSync,
}

fn meta_of(i: &InboxItem) -> Meta {
    Meta { id: i.id.clone(), read: i.read, arc: i.archived, note: i.note.clone().unwrap_or_default(), tags: i.tags.clone(), subj: i.subject.clone().unwrap_or_default(), sync: i.sync.clone().unwrap_or_default() }
}

impl Meta {
    fn json(&self) -> Value {
        json!({ "id": self.id, "read": self.read, "arc": self.arc, "arcV": self.sync.arc, "note": self.note, "noteV": self.sync.note, "tags": self.tags, "tagsV": self.sync.tags, "subj": self.subj, "subjV": self.sync.subj, "subjAt": self.sync.subj_at })
    }

    fn read_json(v: &Value) -> Option<Meta> {
        let id = v["id"].as_str().filter(|i| !i.is_empty() && i.len() <= 200)?;
        Some(Meta {
            id: id.into(),
            read: v["read"] == true,
            arc: v["arc"] == true,
            note: v["note"].as_str().unwrap_or("").chars().take(NOTE_MAX).collect(),
            tags: clean_tags(v["tags"].as_array().into_iter().flatten().filter_map(Value::as_str)),
            subj: crate::pairing::clean_subject(v["subj"].as_str().unwrap_or("")),
            sync: ItemSync { arc: clean_version(&v["arcV"]), note: clean_version(&v["noteV"]), tags: clean_version(&v["tagsV"]), subj: clean_version(&v["subjV"]), subj_at: v["subjAt"].as_f64().unwrap_or(0.0) },
        })
    }

    fn apply(self, i: &InboxItem) -> InboxItem {
        let some = |s: String| (!s.is_empty()).then_some(s);
        let sync = (self.sync != ItemSync::default()).then_some(self.sync);
        InboxItem { read: self.read, subject: some(self.subj), note: some(self.note), archived: self.arc, tags: self.tags, sync, ..i.clone() }
    }
}

/// Two notes written apart, both kept; one that holds the other is the answer.
fn join_notes(local: &str, remote: &str, local_first: bool) -> String {
    if remote.is_empty() || local.contains(remote) {
        return local.into();
    }
    if remote.contains(local) {
        return remote.into();
    }
    let (a, b) = if local_first { (local, remote) } else { (remote, local) };
    format!("{a}{DIVIDER}{b}").chars().take(NOTE_MAX).collect()
}

/// The partner's state for an item folded into ours (`mergeMeta`).
fn merge(local: &Meta, remote: &Meta, me: &str, them: &str) -> Meta {
    let first = me < them;
    let mut n = local.clone();
    n.read = local.read || remote.read;
    // None: ours stands. Some(false): theirs. Some(true): changed apart.
    let settle = |a: &Version, b: &Version, equal: bool| match compare(a, b) {
        Order::Local => None,
        Order::Same if equal => None,
        Order::Remote => Some(false),
        _ => Some(true),
    };
    if let Some(apart) = settle(&local.sync.arc, &remote.sync.arc, local.arc == remote.arc) {
        n.arc = if apart { local.arc || remote.arc } else { remote.arc };
        n.sync.arc = join(&local.sync.arc, &remote.sync.arc);
    }
    if let Some(apart) = settle(&local.sync.note, &remote.sync.note, local.note == remote.note) {
        n.note = if apart { join_notes(&local.note, &remote.note, first) } else { remote.note.clone() };
        n.sync.note = join(&local.sync.note, &remote.sync.note);
    }
    if let Some(apart) = settle(&local.sync.tags, &remote.sync.tags, local.tags == remote.tags) {
        let (a, b) = if first { (&local.tags, &remote.tags) } else { (&remote.tags, &local.tags) };
        n.tags = if apart { clean_tags(a.iter().chain(b).map(String::as_str)) } else { remote.tags.clone() };
        n.sync.tags = join(&local.sync.tags, &remote.sync.tags);
    }
    if let Some(apart) = settle(&local.sync.subj, &remote.sync.subj, local.subj == remote.subj) {
        let (l, r) = (local.sync.subj_at, remote.sync.subj_at);
        if !apart || r > l || (r == l && !first) {
            n.subj = remote.subj.clone();
            n.sync.subj_at = r;
        }
        n.sync.subj = join(&local.sync.subj, &remote.sync.subj);
    }
    n
}

fn content_json(i: &InboxItem) -> Value {
    let mut v = json!({ "label": i.label, "type": i.item_type, "sliceJson": i.slice_json, "senderName": i.sender_name, "senderCode": i.sender_code, "receivedAt": i.received_at });
    if let Some(g) = i.via.as_ref().filter(|g| !g.is_empty()) {
        v["via"] = json!(g);
    }
    v
}

fn item_from(m: Meta, c: &Value) -> Option<InboxItem> {
    if !c.is_object() || c.get("sliceJson").is_none() {
        return None;
    }
    let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
    let base = InboxItem {
        id: m.id.clone(),
        label: c["label"].as_str().unwrap_or("Card").into(),
        item_type: s("type"),
        slice_json: c["sliceJson"].clone(),
        sender_name: s("senderName"),
        sender_code: s("senderCode"),
        via: Some(s("via")).filter(|v| !v.is_empty()),
        received_at: c["receivedAt"].as_f64().map_or_else(|| crate::reading::now_ms() as u64, |n| n as u64),
        ..Default::default()
    };
    Some(m.apply(&base))
}

/// The link and what is remembered for it (`pairing-mirror.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub link: Option<Link>,
    /// Deleted ids, with when.
    pub tombs: BTreeMap<String, f64>,
    /// Ids taken off this machine only (a joined invite).
    pub hidden: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Link {
    pub partner_code: String,
    pub partner_label: String,
    pub link_id: String,
    /// This machine typed the code (else it was asked).
    pub out: bool,
    pub active: bool,
    my_half: String,
    key: String,
    since: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Ok,
    /// The relay won't take it from this machine right now.
    Auth,
    NotSameAccount,
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    Same,
    Different,
    Unauthorized,
    Error,
}

/// What the engine asks of the outside.
pub trait Net {
    fn now(&self) -> f64;
    fn send(&self, partner: &str, envelope: Value) -> Sent;
    fn same_account(&self, routing: &str) -> Account;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The link changed (linked, waiting, paused); the settings row redraws.
    Status(Saved, bool),
    Say(String),
    /// Things the partner did: items to take in or update, and ids to drop.
    Inbox { put: Vec<InboxItem>, gone: Vec<String> },
    /// Why a link couldn't be made.
    Refused(&'static str),
}

pub struct Engine<N: Net> {
    net: N,
    my_code: String,
    me: String,
    label: String,
    pub saved: Saved,
    paused: bool,
    /// The inbox as this engine knows it.
    pub inbox: Vec<InboxItem>,
    pub events: Vec<Event>,
}

fn random(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut b);
    B64.encode(b)
}

fn link_key(a: &str, b: &str, link_id: &str) -> Option<String> {
    let ikm = [B64.decode(a).ok()?, B64.decode(b).ok()?].concat();
    let mut out = [0u8; 32];
    hkdf::Hkdf::<Sha256>::new(Some(link_id.as_bytes()), &ikm).expand(b"cardmirror-inbox-mirror-v1", &mut out).ok()?;
    Some(B64.encode(out))
}

fn mac(key: &str) -> Option<Hmac<Sha256>> {
    <Hmac<Sha256> as Mac>::new_from_slice(&B64.decode(key).ok()?).ok()
}

fn sign(key: &str, text: &str) -> String {
    mac(key).map(|mut m| {
        m.update(text.as_bytes());
        B64.encode(m.finalize().into_bytes())
    })
    .unwrap_or_default()
}

fn verified(key: &str, text: &str, given: &Value) -> bool {
    let (Some(mut m), Some(g)) = (mac(key), given.as_str().and_then(|g| B64.decode(g).ok())) else { return false };
    m.update(text.as_bytes());
    m.verify_slice(&g).is_ok()
}

fn ended_text(reason: &str) -> &'static str {
    match reason {
        "partner" => "Inbox mirroring was turned off from your other machine.",
        "account" => "Inbox mirroring stopped: the two machines are no longer on the same Debate Decoded account.",
        "refusedBusy" => "The other machine already has a mirror. Unlink it there first.",
        "refusedAccount" => "The other machine isn\u{2019}t linked to the same Debate Decoded account.",
        "expired" => "The other machine didn\u{2019}t answer. Make sure it is running an up-to-date CardMirror with card sharing on, then try again.",
        _ => "Inbox mirroring is off.",
    }
}

pub fn error_text(code: &str) -> &'static str {
    match code {
        "badCode" => "That isn\u{2019}t a pairing code. Copy it from the other machine\u{2019}s Settings \u{2192} Collaboration.",
        "self" => "That is this machine\u{2019}s own code. Paste the OTHER machine\u{2019}s.",
        "busy" => "This machine already has a mirror. Unlink it first.",
        "notSameAccount" => "That machine isn\u{2019}t linked to the same Debate Decoded account as this one. Link both to your account, then try again.",
        "account" => "This machine needs a linked Debate Decoded account with an active membership to mirror.",
        "noAccount" => "Link this machine to your Debate Decoded account first.",
        "selfHosted" => "Inbox mirroring needs the official relay; a self-hosted relay has no accounts.",
        "off" => "Turn on card sharing first.",
        _ => "Couldn\u{2019}t reach the relay, or it doesn\u{2019}t support mirroring yet.",
    }
}

/// What the settings row says (`pairingMirrorStatusText`).
pub fn status_text(link: Option<&Link>, paused: bool) -> String {
    let Some(l) = link else { return "Not mirrored".into() };
    let who = if l.partner_label.is_empty() { "your other machine" } else { &l.partner_label };
    match (l.active, paused) {
        (false, _) => "Waiting for the other machine to answer\u{2026}".into(),
        (_, true) => format!("Mirroring with {who} is paused: this machine can\u{2019}t send right now. It catches up when it can."),
        _ => format!("Mirroring with {who}"),
    }
}

impl<N: Net> Engine<N> {
    pub fn new(net: N, my_code: &str, label: &str, saved: Saved, inbox: Vec<InboxItem>) -> Self {
        let me = crate::pairing::routing_id(my_code).unwrap_or_default();
        Engine { net, my_code: my_code.into(), me, label: label.into(), saved, paused: false, inbox, events: Vec::new() }
    }

    fn status(&mut self) {
        self.events.push(Event::Status(self.saved.clone(), self.paused));
    }

    fn active(&self) -> Option<Link> {
        self.saved.link.clone().filter(|l| l.active && !l.key.is_empty())
    }

    fn end(&mut self, reason: &str) {
        self.saved = Saved::default();
        self.paused = false;
        if reason != "user" {
            self.events.push(Event::Say(ended_text(reason).into()));
        }
        self.status();
    }

    fn expire(&mut self) {
        if self.saved.link.as_ref().is_some_and(|l| !l.active && self.net.now() - l.since > PENDING_TTL) {
            self.end("expired");
        }
    }

    /// Ask the machine with this code to mirror.
    pub fn request(&mut self, code: &str) {
        let code = crate::pairing::normalize_code(code).unwrap_or_default();
        let Ok(them) = crate::pairing::routing_id(&code) else { return self.events.push(Event::Refused("badCode")) };
        if code == self.my_code || them == self.me {
            return self.events.push(Event::Refused("self"));
        }
        self.expire();
        if self.saved.link.is_some() {
            return self.events.push(Event::Refused("busy"));
        }
        let no = match self.net.same_account(&them) {
            Account::Same => None,
            Account::Different => Some("notSameAccount"),
            Account::Unauthorized => Some("account"),
            Account::Error => Some("network"),
        };
        if let Some(why) = no {
            return self.events.push(Event::Refused(why));
        }
        let l = Link { partner_code: code.clone(), link_id: random(16), out: true, my_half: random(32), since: self.net.now(), ..Default::default() };
        self.saved.link = Some(l.clone());
        match self.net.send(&code, json!({ "linkId": l.link_id, "hello": { "half": l.my_half, "label": self.label } })) {
            Sent::Ok => self.status(),
            bad => {
                self.saved.link = None;
                self.events.push(Event::Refused(match bad {
                    Sent::Fail => "network",
                    Sent::Auth => "account",
                    _ => "notSameAccount",
                }));
            }
        }
    }

    pub fn unlink(&mut self, reason: &str) {
        let active = self.active();
        if self.saved.link.is_some() {
            self.end(reason);
        }
        if let Some(l) = active {
            let text = json!({ "kind": "unlink" }).to_string();
            self.net.send(&l.partner_code, json!({ "linkId": l.link_id, "body": text, "mac": sign(&l.key, &text) }));
        }
    }

    fn activate(&mut self, l: Link, key: String, label: String) {
        self.events.push(Event::Say(format!("Mirroring your inbox with {}.", if label.is_empty() { "your other machine" } else { &label })));
        self.saved.link = Some(Link { active: true, key, partner_label: label, since: self.net.now(), ..l });
        self.paused = false;
        self.status();
    }

    /// A mirror message arrived. `from` is only a claim: it picks which key to
    /// check and where to answer.
    pub fn receive(&mut self, from: &str, env: &Value) {
        let Some(id) = env["linkId"].as_str().filter(|i| !i.is_empty() && !from.is_empty()) else { return };
        self.expire();
        if env["hello"].is_object() {
            return self.on_hello(from, id, &env["hello"]);
        }
        let mine = self.saved.link.clone().filter(|l| l.link_id == id && l.partner_code == from);
        if env["refuse"].is_object() {
            if mine.is_some_and(|l| !l.active && l.out) {
                self.end(if env["refuse"]["reason"] == "notSameAccount" { "refusedAccount" } else { "refusedBusy" });
            }
            return;
        }
        let (Some(l), Some(text)) = (mine, env["body"].as_str()) else { return };
        let Ok(body) = serde_json::from_str::<Value>(text) else { return };
        match body["kind"].as_str() {
            Some("accept") if !l.active && l.out => {
                let Some(key) = body["half"].as_str().and_then(|h| link_key(&l.my_half, h, &l.link_id)) else { return };
                if !verified(&key, &format!("accept:{id}"), &body["proof"]) {
                    return;
                }
                let label = body["label"].as_str().unwrap_or("").chars().take(64).collect();
                let ack = json!({ "kind": "ack", "proof": sign(&key, &format!("ack:{id}")) }).to_string();
                self.activate(l, key, label);
                self.net.send(from, json!({ "linkId": id, "body": ack }));
                self.catch_up();
            }
            Some("ack") if !l.active && !l.out && !l.key.is_empty() => {
                if verified(&l.key, &format!("ack:{id}"), &body["proof"]) {
                    let (key, label) = (l.key.clone(), l.partner_label.clone());
                    self.activate(l, key, label);
                    self.catch_up();
                }
            }
            Some(kind) if l.active && verified(&l.key, text, &env["mac"]) => match kind {
                "unlink" => self.end("partner"),
                "summary" => self.on_summary(&l, &body),
                "need" => {
                    let want: HashSet<&str> = body["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    let items: Vec<InboxItem> = self.inbox.iter().filter(|i| want.contains(i.id.as_str())).cloned().collect();
                    self.send_items(&l, &items, &[]);
                }
                "state" => self.on_state(&l, &body),
                _ => {}
            },
            _ => {}
        }
    }

    fn on_hello(&mut self, from: &str, id: &str, hello: &Value) {
        let (Some(half), Ok(them)) = (hello["half"].as_str().filter(|h| !h.is_empty()), crate::pairing::routing_id(from)) else { return };
        if them == self.me {
            return;
        }
        let refuse = |net: &N, reason: &str| {
            net.send(from, json!({ "linkId": id, "refuse": { "reason": reason } }));
        };
        match &self.saved.link {
            Some(l) if l.active => return refuse(&self.net, "busy"),
            Some(l) if l.out && l.partner_code != from => return refuse(&self.net, "busy"),
            // Both typed each other's code: the lower id's request stands.
            Some(l) if l.out && self.me < them => return,
            _ => {}
        }
        match self.net.same_account(&them) {
            Account::Same => {}
            Account::Different => return refuse(&self.net, "notSameAccount"),
            _ => return,
        }
        let mine = random(32);
        let Some(key) = link_key(half, &mine, id) else { return };
        let body = json!({ "kind": "accept", "half": mine, "proof": sign(&key, &format!("accept:{id}")), "label": self.label }).to_string();
        self.saved.link = Some(Link { partner_code: from.into(), partner_label: hello["label"].as_str().unwrap_or("").chars().take(64).collect(), link_id: id.into(), out: false, active: false, my_half: mine, key, since: self.net.now() });
        self.status();
        self.net.send(from, json!({ "linkId": id, "body": body }));
    }

    fn send_body(&mut self, l: &Link, body: Value) {
        let text = body.to_string();
        let r = self.net.send(&l.partner_code, json!({ "linkId": l.link_id, "body": text, "mac": sign(&l.key, &text) }));
        if self.saved.link.as_ref().is_none_or(|x| x.link_id != l.link_id) {
            return;
        }
        match r {
            Sent::NotSameAccount => self.end("account"),
            Sent::Auth | Sent::Ok if self.paused != (r == Sent::Auth) => {
                self.paused = r == Sent::Auth;
                self.status();
            }
            _ => {}
        }
    }

    fn summary(&mut self, reply: bool) -> Value {
        let cut = self.net.now() - TOMB_TTL;
        self.saved.tombs.retain(|_, at| *at >= cut);
        self.saved.hidden.retain(|_, at| *at >= cut);
        let tombs: Vec<Value> = self.saved.tombs.iter().map(|(i, at)| json!([i, at])).collect();
        json!({ "kind": "summary", "reply": reply, "metas": self.inbox.iter().map(|i| meta_of(i).json()).collect::<Vec<_>>(), "tombs": tombs, "hidden": self.saved.hidden.keys().collect::<Vec<_>>() })
    }

    /// Bring the two inboxes level (`catchUp`).
    pub fn catch_up(&mut self) {
        self.expire();
        let Some(l) = self.active() else { return };
        let Ok(them) = crate::pairing::routing_id(&l.partner_code) else { return };
        match self.net.same_account(&them) {
            Account::Different => return self.end("account"),
            Account::Unauthorized => {
                if !self.paused {
                    self.paused = true;
                    self.status();
                }
                return;
            }
            _ => {}
        }
        let s = self.summary(false);
        self.send_body(&l, s);
    }

    fn send_items(&mut self, l: &Link, items: &[InboxItem], tombs: &[Value]) {
        let mut first = true;
        let mut batch: Vec<Value> = Vec::new();
        let mut size = 0;
        let mut flush = |s: &mut Self, batch: &mut Vec<Value>| {
            if !batch.is_empty() || (first && !tombs.is_empty()) {
                let t = if first { tombs.to_vec() } else { Vec::new() };
                s.send_body(l, json!({ "kind": "state", "items": std::mem::take(batch), "tombs": t }));
                first = false;
            }
        };
        for i in items {
            let c = content_json(i);
            let n = c.to_string().len();
            if !batch.is_empty() && size + n > BATCH_BYTES {
                flush(self, &mut batch);
                size = 0;
            }
            batch.push(json!({ "meta": meta_of(i).json(), "content": c }));
            size += n;
        }
        flush(self, &mut batch);
    }

    fn send_metas(&mut self, l: &Link, ids: &[String]) {
        let items: Vec<Value> = self.inbox.iter().filter(|i| ids.contains(&i.id)).map(|i| json!({ "meta": meta_of(i).json() })).collect();
        if !items.is_empty() {
            self.send_body(l, json!({ "kind": "state", "items": items, "tombs": [] }));
        }
    }

    /// What this machine's user (or its mailbox) did since the last call: new
    /// items, changed ones (already versioned), deleted ids, and ids taken off
    /// this machine only.
    pub fn local(&mut self, put: Vec<InboxItem>, gone: Vec<String>, hidden: Vec<String>) {
        let (mut fresh, mut changed) = (Vec::new(), Vec::new());
        for i in put {
            match self.inbox.iter_mut().find(|x| x.id == i.id) {
                Some(x) => {
                    changed.push(i.id.clone());
                    *x = i;
                }
                None => {
                    fresh.push(i.clone());
                    self.inbox.push(i);
                }
            }
        }
        self.inbox.retain(|i| !gone.contains(&i.id) && !hidden.contains(&i.id));
        if self.saved.link.is_none() {
            return;
        }
        let now = self.net.now();
        for id in &gone {
            self.saved.tombs.insert(id.clone(), now);
            self.saved.hidden.remove(id);
        }
        for id in hidden {
            self.saved.hidden.insert(id, now);
        }
        self.status();
        let Some(l) = self.active() else { return };
        if !fresh.is_empty() {
            self.send_items(&l, &fresh, &[]);
        }
        self.send_metas(&l, &changed);
        if !gone.is_empty() {
            let t: Vec<Value> = gone.iter().map(|i| json!([i, now])).collect();
            self.send_body(&l, json!({ "kind": "state", "items": [], "tombs": t }));
        }
    }

    fn apply_tombs(&mut self, v: &Value) -> HashSet<String> {
        let mut gone = HashSet::new();
        for t in v.as_array().into_iter().flatten() {
            let (Some(id), Some(at)) = (t[0].as_str().filter(|i| !i.is_empty()), t[1].as_f64()) else { continue };
            self.saved.tombs.entry(id.into()).or_insert(at);
            self.saved.hidden.remove(id);
            gone.insert(id.to_string());
        }
        let here: Vec<String> = self.inbox.iter().filter(|i| gone.contains(&i.id)).map(|i| i.id.clone()).collect();
        if !here.is_empty() {
            self.inbox.retain(|i| !gone.contains(&i.id));
            self.events.push(Event::Inbox { put: Vec::new(), gone: here });
        }
        if !gone.is_empty() {
            self.status();
        }
        gone
    }

    /// Merge the partner's states into held items: (ids we lack, ids whose
    /// merged state the partner hasn't seen).
    fn apply_metas(&mut self, l: &Link, metas: &[Meta]) -> (Vec<String>, Vec<String>) {
        let them = crate::pairing::routing_id(&l.partner_code).unwrap_or_default();
        let (mut need, mut differ, mut put) = (Vec::new(), Vec::new(), Vec::new());
        for m in metas {
            let Some(i) = self.inbox.iter_mut().find(|i| i.id == m.id) else {
                if !self.saved.tombs.contains_key(&m.id) && !self.saved.hidden.contains_key(&m.id) {
                    need.push(m.id.clone());
                }
                continue;
            };
            let now = meta_of(i);
            let merged = merge(&now, m, &self.me, &them);
            if merged != *m {
                differ.push(m.id.clone());
            }
            if merged != now {
                *i = merged.apply(i);
                put.push(i.clone());
            }
        }
        if !put.is_empty() {
            self.events.push(Event::Inbox { put, gone: Vec::new() });
        }
        (need, differ)
    }

    fn on_summary(&mut self, l: &Link, body: &Value) {
        let metas: Vec<Meta> = body["metas"].as_array().into_iter().flatten().filter_map(Meta::read_json).collect();
        let tombs = self.apply_tombs(&body["tombs"]);
        let (need, differ) = self.apply_metas(l, &metas);
        // Our own summary first: it carries our deletes, so the partner drops
        // those before anything is sent.
        if body["reply"] != true {
            let s = self.summary(true);
            self.send_body(l, s);
        } else {
            self.send_metas(l, &differ);
        }
        if !need.is_empty() {
            self.send_body(l, json!({ "kind": "need", "ids": need }));
        }
        let hidden: HashSet<&str> = body["hidden"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let give: Vec<InboxItem> = self.inbox.iter().filter(|i| !metas.iter().any(|m| m.id == i.id) && !tombs.contains(&i.id) && !hidden.contains(i.id.as_str())).cloned().collect();
        if !give.is_empty() {
            self.send_items(l, &give, &[]);
        }
    }

    fn on_state(&mut self, l: &Link, body: &Value) {
        self.apply_tombs(&body["tombs"]);
        let (mut metas, mut fresh) = (Vec::new(), Vec::new());
        for r in body["items"].as_array().into_iter().flatten() {
            let Some(m) = Meta::read_json(&r["meta"]) else { continue };
            if self.inbox.iter().any(|i| i.id == m.id) {
                metas.push(m);
            } else if !self.saved.tombs.contains_key(&m.id) && !self.saved.hidden.contains_key(&m.id) {
                // State for an item we lack: the next summary asks for it.
                fresh.extend(item_from(m, &r["content"]));
            }
        }
        let (_, differ) = self.apply_metas(l, &metas);
        if !fresh.is_empty() {
            self.inbox.extend(fresh.iter().cloned());
            self.events.push(Event::Inbox { put: fresh, gone: Vec::new() });
        }
        self.send_metas(l, &differ);
    }
}

/// What differs between the inbox the engine knows and the one on screen:
/// changed items are versioned here (`bumpVersion`). `me` is this machine.
pub fn local_changes(base: &[InboxItem], now: &mut [InboxItem], me: &str, at: f64) -> (Vec<InboxItem>, Vec<String>) {
    let mut put = Vec::new();
    for i in now.iter_mut() {
        let Some(b) = base.iter().find(|b| b.id == i.id) else {
            put.push(i.clone());
            continue;
        };
        let (a, z) = (meta_of(b), meta_of(i));
        if (a.read, a.arc, &a.note, &a.tags, &a.subj) == (z.read, z.arc, &z.note, &z.tags, &z.subj) {
            continue;
        }
        let mut s = z.sync.clone();
        let bump = |v: &mut Version| *v.entry(me.into()).or_insert(0) += 1;
        if a.arc != z.arc {
            bump(&mut s.arc);
        }
        if a.note != z.note {
            bump(&mut s.note);
        }
        if a.tags != z.tags {
            bump(&mut s.tags);
        }
        if a.subj != z.subj {
            bump(&mut s.subj);
            s.subj_at = at;
        }
        i.sync = (s != ItemSync::default()).then_some(s);
        put.push(i.clone());
    }
    let gone = base.iter().filter(|b| !now.iter().any(|i| i.id == b.id)).map(|b| b.id.clone()).collect();
    (put, gone)
}

// ---------- the worker ----------

pub enum Ask {
    Link(String),
    Unlink(&'static str),
    Receive(String, Value),
    Local { put: Vec<InboxItem>, gone: Vec<String>, hidden: Vec<String> },
    CatchUp,
}

struct RelayNet {
    relay: crate::collab::Relay,
    my_code: String,
}

impl Net for RelayNet {
    fn now(&self) -> f64 {
        crate::reading::now_ms() as f64
    }

    fn send(&self, partner: &str, envelope: Value) -> Sent {
        let mut inner = Map::new();
        inner.insert("schemaVersion".into(), json!(crate::app::APP_VERSION));
        inner.insert("senderCode".into(), json!(self.my_code));
        inner.insert("mirror".into(), envelope);
        let Ok(b) = crate::pairing::seal(&Value::Object(inner), partner) else { return Sent::Fail };
        let Ok(to) = crate::pairing::routing_id(partner) else { return Sent::Fail };
        self.relay.post_mirror(&json!({ "v": 1, "recipientCode": to, "sentAt": crate::reading::now_ms(), "epk": b.epk, "iv": b.iv, "ct": b.ct, "tag": b.tag }))
    }

    fn same_account(&self, routing: &str) -> Account {
        self.relay.mirror_check(routing)
    }
}

/// The engine on its own thread, for one relay sign-in.
pub struct Mirror {
    pub tx: std::sync::mpsc::Sender<Ask>,
    pub rx: std::sync::mpsc::Receiver<Event>,
}

impl Mirror {
    pub fn start(relay: crate::collab::Relay, my_code: &str, label: &str, saved: Saved, inbox: Vec<InboxItem>, ctx: eframe::egui::Context) -> Mirror {
        let (tx, asks) = std::sync::mpsc::channel();
        let (out, rx) = std::sync::mpsc::channel();
        let mut e = Engine::new(RelayNet { relay, my_code: my_code.into() }, my_code, label, saved, inbox);
        std::thread::spawn(move || {
            e.catch_up();
            loop {
                for ev in e.events.drain(..) {
                    if out.send(ev).is_err() {
                        return;
                    }
                }
                ctx.request_repaint();
                match asks.recv_timeout(std::time::Duration::from_secs(30 * 60)) {
                    Ok(Ask::Link(c)) => e.request(&c),
                    Ok(Ask::Unlink(why)) => e.unlink(why),
                    Ok(Ask::Receive(from, v)) => e.receive(&from, &v),
                    Ok(Ask::Local { put, gone, hidden }) => e.local(put, gone, hidden),
                    Ok(Ask::CatchUp) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => e.catch_up(),
                    Err(_) => return,
                }
            }
        });
        Mirror { tx, rx }
    }
}

pub fn saved_path() -> Option<std::path::PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("pairing-mirror.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Default)]
    struct World {
        post: RefCell<VecDeque<(String, String, Value)>>,
        lost: Cell<bool>,
        other_account: Cell<bool>,
        time: Cell<f64>,
    }
    struct Pipe(Rc<World>, String);
    impl Net for Pipe {
        fn now(&self) -> f64 {
            self.0.time.set(self.0.time.get() + 1.0);
            self.0.time.get()
        }
        fn send(&self, to: &str, env: Value) -> Sent {
            if !self.0.lost.get() {
                self.0.post.borrow_mut().push_back((self.1.clone(), to.into(), env));
            }
            Sent::Ok
        }
        fn same_account(&self, _: &str) -> Account {
            if self.0.other_account.get() { Account::Different } else { Account::Same }
        }
    }

    struct Pair {
        w: Rc<World>,
        codes: [String; 2],
        e: [Engine<Pipe>; 2],
        /// Each machine's inbox on screen.
        shown: [Vec<InboxItem>; 2],
    }

    fn item(id: &str) -> InboxItem {
        InboxItem { id: id.into(), label: format!("Card {id}"), item_type: "card".into(), slice_json: json!({ "content": [] }), sender_name: "Sam".into(), received_at: 5, ..Default::default() }
    }

    impl Pair {
        fn new() -> Pair {
            let w = Rc::new(World::default());
            let codes = [0, 1].map(|_| crate::pairing::Keystore::load_or_create(None).own_code());
            let e = [0, 1].map(|k| Engine::new(Pipe(w.clone(), codes[k].clone()), &codes[k], ["Laptop", "Desktop"][k], Saved::default(), Vec::new()));
            Pair { w, codes, e, shown: Default::default() }
        }
        /// Deliver the post until it stops, updating both screens.
        fn run(&mut self) {
            loop {
                for k in 0..2 {
                    for ev in std::mem::take(&mut self.e[k].events) {
                        if let Event::Inbox { put, gone } = ev {
                            self.shown[k].retain(|i| !gone.contains(&i.id));
                            for p in put {
                                match self.shown[k].iter_mut().find(|i| i.id == p.id) {
                                    Some(i) => *i = p,
                                    None => self.shown[k].push(p),
                                }
                            }
                        }
                    }
                }
                let Some((from, to, env)) = self.w.post.borrow_mut().pop_front() else { return };
                let k = self.codes.iter().position(|c| *c == to).unwrap();
                self.e[k].receive(&from, &env);
            }
        }
        /// The user changes one machine's inbox.
        fn edit(&mut self, k: usize, f: impl FnOnce(&mut Vec<InboxItem>)) {
            f(&mut self.shown[k]);
            let me = crate::pairing::routing_id(&self.codes[k]).unwrap();
            let (put, gone) = local_changes(&self.e[k].inbox.clone(), &mut self.shown[k], &me, self.w.time.get());
            self.e[k].local(put, gone, Vec::new());
        }
        fn link(&mut self) {
            let code = self.codes[1].clone();
            self.e[0].request(&code);
            self.run();
            assert!(self.e.iter().all(|e| e.saved.link.as_ref().is_some_and(|l| l.active)));
            assert_eq!(self.e[0].saved.link.as_ref().unwrap().partner_label, "Desktop");
        }
        fn level(&mut self) {
            self.e[0].catch_up();
            self.run();
            let mut v = self.shown.clone().map(|s| s.iter().map(|i| meta_of(i)).collect::<Vec<_>>());
            v.iter_mut().for_each(|m| m.sort_by(|a, b| a.id.cmp(&b.id)));
            assert_eq!(v[0], v[1]);
        }
    }

    #[test]
    fn the_key_is_the_electron_apps() {
        // From deriveLinkKey in pairing-mirror.ts.
        let (a, b) = (B64.encode([1u8; 32]), B64.encode([2u8; 32]));
        let k = link_key(&a, &b, "link-1").unwrap();
        assert_eq!(k, "BN-w2jrmXNZP_TmG25TjmEHXatK8BVbHVNuFHLHUKMg");
        assert_eq!(sign(&k, "accept:link-1"), "oz4go4msYaR_4ucrM7PAcNnF4UlFTQMvATDpZ0JnA6w");
    }

    #[test]
    fn two_machines_keep_one_inbox() {
        let mut p = Pair::new();
        p.edit(0, |i| i.push(item("a")));
        p.edit(1, |i| i.push(item("b")));
        p.link();
        p.level();
        assert_eq!(p.shown[0].len(), 2);
        // Received here, tagged there, then archived.
        p.edit(0, |i| i.push(item("c")));
        p.run();
        p.edit(1, |i| i.iter_mut().find(|i| i.id == "c").unwrap().tags = vec!["neg".into()]);
        p.run();
        p.edit(0, |i| i.iter_mut().find(|i| i.id == "c").unwrap().archived = true);
        p.run();
        let c = p.shown[0].iter().find(|i| i.id == "c").unwrap().clone();
        assert!(c.archived && c.tags == ["neg"] && c.sender_name == "Sam");
        p.level();
        // A delete wins and stays deleted.
        p.edit(1, |i| i.retain(|i| i.id != "a"));
        p.run();
        p.level();
        assert!(p.shown.iter().all(|s| !s.iter().any(|i| i.id == "a")));
    }

    #[test]
    fn edits_made_apart_are_settled_the_same_on_both() {
        let mut p = Pair::new();
        p.edit(0, |i| i.push(item("a")));
        p.link();
        p.w.lost.set(true);
        p.edit(0, |i| {
            i[0].note = Some("from the laptop".into());
            i[0].tags = vec!["x".into()];
            i[0].subject = Some("old".into());
        });
        p.edit(1, |i| {
            i[0].note = Some("from the desktop".into());
            i[0].tags = vec!["y".into()];
            i[0].subject = Some("new".into());
            i[0].archived = true;
        });
        p.run();
        p.w.lost.set(false);
        p.level();
        p.level();
        let a = &p.shown[0][0];
        let note = a.note.clone().unwrap();
        assert!(note.contains("from the laptop") && note.contains("from the desktop"), "{note}");
        assert_eq!(a.tags.len(), 2);
        assert_eq!(a.subject.as_deref(), Some("new"));
        assert!(a.archived);
    }

    #[test]
    fn a_stranger_cannot_delete_and_another_account_is_refused() {
        let mut p = Pair::new();
        p.edit(0, |i| i.push(item("a")));
        p.link();
        let l = p.e[0].saved.link.clone().unwrap();
        let body = json!({ "kind": "state", "items": [], "tombs": [["a", 1]] }).to_string();
        let from = p.codes[0].clone();
        p.e[1].receive(&from, &json!({ "linkId": l.link_id, "body": body, "mac": "AAAA" }));
        p.run();
        assert_eq!(p.shown[1].len(), 1);
        // Moving to another account ends it on the next check.
        p.w.other_account.set(true);
        p.e[0].catch_up();
        assert!(p.e[0].saved.link.is_none());
        let mut q = Pair::new();
        q.w.other_account.set(true);
        let code = q.codes[1].clone();
        q.e[0].request(&code);
        assert!(matches!(q.e[0].events.last(), Some(Event::Refused("notSameAccount"))));
    }
}
