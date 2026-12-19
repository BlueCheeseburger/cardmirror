//! Card sharing between machines (`apps/desktop/src/pairing-crypto.ts`,
//! `pairing-ipc.ts`, `src/editor/pairing/*`): send a card to a contact
//! through the relay; cards sent to you land in the Receive inbox.
//!
//! A machine's pairing code IS its X25519 public key (`cmk1.<base64url>`).
//! Senders seal each message to it (a sealed box: ephemeral X25519 →
//! HKDF-SHA256 (salt = ephemeral ‖ recipient key, info
//! "cardmirror-pairing-v1") → AES-256-GCM), and address it to a routing id,
//! a 16-byte SHA-256 hash of the key, so the relay sees neither the key nor
//! the card. Delivery: a catch-up `GET /messages` on (re)connect, then the
//! `/stream` server-sent events; each handled message is deleted from the
//! relay. Same wire format as the desktop app, so the two can share cards.

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

pub const CODE_PREFIX: &str = "cmk1.";
const HKDF_INFO: &[u8] = b"cardmirror-pairing-v1";
pub const ROOM_INVITE_ITEM_TYPE: &str = "room-invite";
pub const SUBJECT_MAX: usize = 120;

fn b64d(s: &str) -> Result<Vec<u8>, String> {
    // Tolerate padded or standard base64 too.
    let t = s.trim().trim_end_matches('=');
    B64.decode(t).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(t)).map_err(|e| e.to_string())
}

/// The raw key in a `cmk1.…` code (a bare key is accepted too).
pub fn raw_from_code(code: &str) -> Result<[u8; 32], String> {
    let t = code.trim();
    let b = b64d(t.strip_prefix(CODE_PREFIX).unwrap_or(t))?;
    b.try_into().map_err(|_| "that isn't a pairing code".to_string())
}

/// `normalizePairingCode`-ish: a valid code, written the canonical way.
pub fn normalize_code(code: &str) -> Option<String> {
    raw_from_code(code).ok().map(|raw| format!("{CODE_PREFIX}{}", B64.encode(raw)))
}

/// `routingId`: what the relay delivers by.
pub fn routing_id(code: &str) -> Result<String, String> {
    let raw = raw_from_code(code)?;
    Ok(B64.encode(&Sha256::digest(raw)[..16]))
}

fn derive_key(shared: &[u8], eph: &[u8; 32], recip: &[u8; 32]) -> [u8; 32] {
    let salt = [&eph[..], &recip[..]].concat();
    let hk = hkdf::Hkdf::<Sha256>::new(Some(&salt), shared);
    let mut okm = [0u8; 32];
    hk.expand(HKDF_INFO, &mut okm).expect("32 bytes is a valid HKDF length");
    okm
}

/// `SealedBundle`: all base64url.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sealed {
    pub epk: String,
    pub iv: String,
    pub ct: String,
    pub tag: String,
}

/// Seal a JSON value to a recipient's code.
pub fn seal(v: &Value, recipient_code: &str) -> Result<Sealed, String> {
    let recip = raw_from_code(recipient_code)?;
    let eph = StaticSecret::random_from_rng(rand_core::OsRng);
    let eph_pub = PublicKey::from(&eph);
    let shared = eph.diffie_hellman(&PublicKey::from(recip));
    let key = derive_key(shared.as_bytes(), eph_pub.as_bytes(), &recip);
    let mut iv = [0u8; 12];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut iv);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let pt = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    let mut ct = cipher.encrypt(Nonce::from_slice(&iv), Payload { msg: &pt, aad: &[] }).map_err(|_| "encryption failed".to_string())?;
    let tag = ct.split_off(ct.len() - 16);
    Ok(Sealed { epk: B64.encode(eph_pub.as_bytes()), iv: B64.encode(iv), ct: B64.encode(ct), tag: B64.encode(tag) })
}

/// This machine's key pair, kept in the app's data folder.
pub struct Keystore {
    secret: StaticSecret,
    public: [u8; 32],
    path: Option<PathBuf>,
}

impl Keystore {
    fn from_secret(secret: StaticSecret, path: Option<PathBuf>) -> Self {
        let public = PublicKey::from(&secret).to_bytes();
        Keystore { secret, public, path }
    }

    /// Load the keys (`{v:1, d, x}`, base64url), or make and save new ones.
    pub fn load_or_create(path: Option<PathBuf>) -> Self {
        if let Some(p) = &path {
            if let Ok(text) = std::fs::read_to_string(p) {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    if let Some(d) = v["d"].as_str().and_then(|d| b64d(d).ok()).and_then(|d| <[u8; 32]>::try_from(d).ok()) {
                        return Self::from_secret(StaticSecret::from(d), path);
                    }
                }
            }
        }
        let mut k = Self::from_secret(StaticSecret::random_from_rng(rand_core::OsRng), path);
        k.persist();
        k
    }

    fn persist(&mut self) {
        let Some(p) = &self.path else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let v = json!({ "v": 1, "d": B64.encode(self.secret.to_bytes()), "x": B64.encode(self.public) });
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, p);
        }
    }

    pub fn own_code(&self) -> String {
        format!("{CODE_PREFIX}{}", B64.encode(self.public))
    }

    pub fn own_routing_id(&self) -> String {
        routing_id(&self.own_code()).unwrap_or_default()
    }

    /// New keys: old codes stop working.
    pub fn regenerate(&mut self) {
        *self = Self::from_secret(StaticSecret::random_from_rng(rand_core::OsRng), self.path.take());
        self.persist();
    }

    /// Open a bundle sealed to us.
    pub fn open(&self, b: &Sealed) -> Result<Value, String> {
        let eph: [u8; 32] = b64d(&b.epk)?.try_into().map_err(|_| "bad key")?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(eph));
        let key = derive_key(shared.as_bytes(), &eph, &self.public);
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
        let iv = b64d(&b.iv)?;
        if iv.len() != 12 {
            return Err("bad nonce".into());
        }
        let mut ct = b64d(&b.ct)?;
        ct.extend(b64d(&b.tag)?);
        let pt = cipher.decrypt(Nonce::from_slice(&iv), Payload { msg: &ct, aad: &[] }).map_err(|_| "can't open: not for this machine, or tampered".to_string())?;
        serde_json::from_slice(&pt).map_err(|e| e.to_string())
    }
}

impl Clone for Keystore {
    fn clone(&self) -> Self {
        Keystore { secret: StaticSecret::from(self.secret.to_bytes()), public: self.public, path: self.path.clone() }
    }
}

/// A recipient (`PairingPartner`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Contact {
    pub name: String,
    pub code: String,
    /// Send to Starred goes here.
    pub starred: bool,
    /// Left out of the Send list (still a contact).
    pub hidden: bool,
}

/// One received message (`InboxItem`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct InboxItem {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub item_type: String,
    #[serde(rename = "sliceJson")]
    pub slice_json: Value,
    #[serde(rename = "senderName")]
    pub sender_name: String,
    #[serde(rename = "senderCode")]
    pub sender_code: String,
    pub via: Option<String>,
    pub subject: Option<String>,
    pub note: Option<String>,
    pub archived: bool,
    pub tags: Vec<String>,
    #[serde(rename = "receivedAt")]
    pub received_at: u64,
    pub read: bool,
    /// Per-field versions, once the inbox is mirrored (`crate::mirror`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync: Option<crate::mirror::ItemSync>,
}

impl InboxItem {
    /// A session invite's share code (`parseRoomInvite`).
    pub fn invite_code(&self) -> Option<String> {
        if self.item_type != ROOM_INVITE_ITEM_TYPE {
            return None;
        }
        let c = self.slice_json["shareCode"].as_str()?;
        (c.starts_with("cmshare1.") || c.starts_with("cmshare2.") || c.starts_with("cmview1.")).then(|| c.to_string())
    }

    pub fn paras(&self) -> Vec<cardmirror_core::Para> {
        cardmirror_core::native::paras_from_slice_json(&self.slice_json)
    }
}

/// `cleanSubject`: one line, trimmed, at most 120 characters.
pub fn clean_subject(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SUBJECT_MAX).collect()
}

pub fn inbox_path() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("pairing-inbox.json"))
}

pub fn keys_path() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("pairing-keys.json"))
}

pub fn load_inbox() -> Vec<InboxItem> {
    inbox_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_inbox(items: &[InboxItem]) {
    let Some(p) = inbox_path() else { return };
    if let Ok(b) = serde_json::to_vec(items) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, p);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// What one send did, per recipient (`SendResult`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SendResult {
    pub ok: usize,
    pub fail: usize,
    pub auth_fail: usize,
}

/// `sendOutcomeToast`.
pub fn outcome_text(label: &str, r: SendResult) -> String {
    if r.fail == 0 {
        return format!("Sent to {label} ✔");
    }
    if r.auth_fail > 0 {
        return "The relay declined your credentials. Check the relay token in Settings → Collaboration.".into();
    }
    if r.ok == 0 {
        return format!("Couldn't reach {label}");
    }
    format!("Sent to {label} ({} failed)", r.fail)
}

/// The plaintext of one message (`InnerPayload`).
pub fn inner_payload(keys: &Keystore, sender_name: &str, label: &str, item_type: &str, slice: Value, subject: &str, min_receiver: Option<&str>) -> Value {
    let mut v = json!({
        "schemaVersion": crate::app::APP_VERSION,
        "senderCode": keys.own_code(),
        "senderName": sender_name,
        "item": { "label": label, "type": item_type, "sliceJson": slice },
    });
    let s = clean_subject(subject);
    if !s.is_empty() {
        v["subject"] = json!(s);
    }
    if let Some(m) = min_receiver.filter(|m| !m.is_empty()) {
        v["minReceiverVersion"] = json!(m);
    }
    v
}

/// Send one item to each recipient code (`host:pairing-send`).
pub fn send(relay: &crate::collab::Relay, recipients: &[String], inner: &Value) -> SendResult {
    let mut r = SendResult::default();
    let mut seen = std::collections::HashSet::new();
    for code in recipients.iter().filter(|c| seen.insert(c.to_string())) {
        let res = (|| -> Result<(), (String, bool)> {
            let b = seal(inner, code).map_err(|e| (e, false))?;
            let body = json!({ "v": 1, "recipientCode": routing_id(code).map_err(|e| (e, false))?, "sentAt": now_ms(), "epk": b.epk, "iv": b.iv, "ct": b.ct, "tag": b.tag });
            relay.post_message(&body)
        })();
        match res {
            Ok(()) => r.ok += 1,
            Err((_, auth)) => {
                r.fail += 1;
                if auth {
                    r.auth_fail += 1;
                }
            }
        }
    }
    r
}

/// Turn relay messages into inbox items: open, check, delete from the relay.
fn process(relay: &crate::collab::Relay, keys: &Keystore, msgs: &[Value], seen: &mut std::collections::HashSet<String>, tx: &Sender<Event>) {
    for m in msgs {
        let Some(id) = m["msgId"].as_str() else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let sealed: Option<Sealed> = serde_json::from_value(m.clone()).ok();
        let inner = sealed.as_ref().and_then(|b| keys.open(b).ok());
        if let Some(inner) = inner {
            // A card may name the oldest receiver that can read it; this
            // edition reads the current card format, so only a newer floor
            // than the desktop version it follows is refused.
            let item = &inner["item"];
            if inner["mirror"].is_object() {
                let _ = tx.send(Event::Mirror(inner["senderCode"].as_str().unwrap_or("").to_string(), inner["mirror"].clone()));
            } else if item.is_object() {
                let subject = clean_subject(inner["subject"].as_str().unwrap_or(""));
                let _ = tx.send(Event::Item(InboxItem {
                    id: format!("rx-{id}"),
                    label: item["label"].as_str().unwrap_or("Card").to_string(),
                    item_type: item["type"].as_str().unwrap_or("").to_string(),
                    slice_json: item["sliceJson"].clone(),
                    sender_name: inner["senderName"].as_str().unwrap_or("").to_string(),
                    sender_code: inner["senderCode"].as_str().unwrap_or("").to_string(),
                    via: inner["via"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                    subject: (!subject.is_empty()).then_some(subject),
                    received_at: now_ms(),
                    ..Default::default()
                }));
            }
        }
        // Handled (or not for us): off the relay either way.
        relay.delete_message(id);
    }
}

/// Mailbox status for the UI.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Link {
    #[default]
    Off,
    Connecting,
    Live,
    Polling,
    Error(String),
}

pub enum Event {
    /// From this person's other machine: who it says it is from, and the message.
    Mirror(String, Value),
    Item(InboxItem),
    Link(Link),
}

/// The receiving side: a worker that keeps the mailbox connected.
#[derive(Default)]
pub struct Mailbox {
    generation: Arc<AtomicU64>,
    pub rx: Option<Receiver<Event>>,
    running: Option<(String, String, bool)>,
}

impl Mailbox {
    /// Start, restart (settings changed) or stop the worker.
    pub fn ensure(&mut self, enabled: bool, relay_url: &str, token: &str, name_machine: bool, keys: &Keystore, ctx: &eframe::egui::Context) {
        let want = enabled.then(|| (relay_url.to_string(), token.to_string(), name_machine));
        if want == self.running {
            return;
        }
        let mine = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.running = want.clone();
        let Some((url, token, name_machine)) = want else {
            self.rx = None;
            return;
        };
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (gen, keys, ctx) = (self.generation.clone(), keys.clone(), ctx.clone());
        std::thread::spawn(move || worker(url, token, name_machine, keys, gen, mine, tx, ctx));
    }
}

/// `pairingPollSeconds` (5–3600): the poll against relays without push, and
/// (at most every 5 minutes) the catch-up behind a live stream.
pub static POLL_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(30);

fn poll_secs() -> u64 {
    POLL_SECS.load(std::sync::atomic::Ordering::Relaxed).clamp(5, 3600)
}

fn worker(url: String, token: String, name_machine: bool, keys: Keystore, gen: Arc<AtomicU64>, mine: u64, tx: Sender<Event>, ctx: eframe::egui::Context) {
    let current = || gen.load(Ordering::SeqCst) == mine;
    let me = keys.own_routing_id();
    let relay = crate::collab::Relay::new(&url, &token).with_routing(name_machine.then(|| me.clone()));
    let mut seen = std::collections::HashSet::new();
    let mut backoff = 2u64;
    let send = |e: Event| {
        let _ = tx.send(e);
        ctx.request_repaint();
    };
    let catch_up = |seen: &mut std::collections::HashSet<String>| -> Result<(), String> {
        let msgs = relay.get_messages(&me)?;
        process(&relay, &keys, &msgs, seen, &tx);
        if !msgs.is_empty() {
            ctx.request_repaint();
        }
        Ok(())
    };
    while current() {
        send(Event::Link(Link::Connecting));
        if let Err(e) = catch_up(&mut seen) {
            send(Event::Link(Link::Error(e)));
            sleep_while(current, backoff);
            backoff = (backoff * 2).min(60);
            continue;
        }
        match relay.open_stream(&me) {
            Ok(reader) => {
                send(Event::Link(Link::Live));
                backoff = 2;
                let mut last_catch_up = Instant::now();
                for line in std::io::BufReader::new(reader).lines() {
                    if !current() {
                        return;
                    }
                    let Ok(line) = line else { break };
                    if let Some(data) = line.strip_prefix("data:") {
                        if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                            if v.get("msgId").is_some() {
                                process(&relay, &keys, &[v], &mut seen, &tx);
                                ctx.request_repaint();
                            }
                        }
                    }
                    // A slow catch-up behind the stream, in case a push was missed.
                    if last_catch_up.elapsed() > Duration::from_secs(poll_secs().min(300)) {
                        let _ = catch_up(&mut seen);
                        last_catch_up = Instant::now();
                    }
                }
                // Stream ended: reconnect (with a catch-up).
            }
            Err(e) if e.contains("404") => {
                // An older relay without /stream: poll.
                send(Event::Link(Link::Polling));
                while current() {
                    sleep_while(current, poll_secs());
                    if catch_up(&mut seen).is_err() {
                        break;
                    }
                }
            }
            Err(e) => {
                send(Event::Link(Link::Error(e)));
                sleep_while(current, backoff);
                backoff = (backoff * 2).min(60);
            }
        }
    }
}

fn sleep_while(current: impl Fn() -> bool, secs: u64) {
    for _ in 0..secs * 4 {
        if !current() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip_and_wrong_key() {
        let a = Keystore::from_secret(StaticSecret::random_from_rng(rand_core::OsRng), None);
        let b = Keystore::from_secret(StaticSecret::random_from_rng(rand_core::OsRng), None);
        let v = json!({ "item": { "label": "Card", "sliceJson": { "content": [] } }, "senderName": "Sam" });
        let s = seal(&v, &a.own_code()).unwrap();
        assert_eq!(a.open(&s).unwrap(), v);
        assert!(b.open(&s).is_err());
        let mut t = s.clone();
        t.ct = B64.encode(b"tampered!");
        assert!(a.open(&t).is_err());
    }

    #[test]
    fn codes_and_routing_ids() {
        let a = Keystore::from_secret(StaticSecret::from([7u8; 32]), None);
        let code = a.own_code();
        assert!(code.starts_with("cmk1."));
        assert_eq!(normalize_code(&format!("  {code} ")), Some(code.clone()));
        assert_eq!(normalize_code(code.trim_start_matches("cmk1.")), Some(code.clone()));
        assert_eq!(normalize_code("cmk1.short"), None);
        assert_eq!(routing_id(&code).unwrap().len(), 22);
    }

    #[test]
    fn subjects_and_invites() {
        assert_eq!(clean_subject("  a \n  b  "), "a b");
        assert_eq!(clean_subject(&"x".repeat(200)).len(), 120);
        let it = InboxItem { item_type: ROOM_INVITE_ITEM_TYPE.into(), slice_json: json!({"shareCode": "cmshare1.room.key", "title": "1AC"}), ..Default::default() };
        assert_eq!(it.invite_code().as_deref(), Some("cmshare1.room.key"));
        let bad = InboxItem { item_type: ROOM_INVITE_ITEM_TYPE.into(), slice_json: json!({"shareCode": "nope"}), ..Default::default() };
        assert_eq!(bad.invite_code(), None);
    }
}

/// Interop with the desktop app's `pairing-crypto.ts`, driven by a script
/// (`CM_INTEROP=<dir> CM_INTEROP_STAGE=1|2 cargo test interop -- --ignored`).
#[cfg(test)]
mod interop {
    use super::*;

    #[test]
    #[ignore]
    fn interop() {
        let Ok(dir) = std::env::var("CM_INTEROP") else { return };
        let d = PathBuf::from(dir);
        let stage = std::env::var("CM_INTEROP_STAGE").unwrap_or_default();
        let rust = Keystore::load_or_create(Some(d.join("rust-keys.json")));
        if stage == "1" {
            let ts_code = std::fs::read_to_string(d.join("ts-code.txt")).unwrap();
            // The desktop app's key file reads as the same key.
            let ts_keys = Keystore::load_or_create(Some(d.join("ts-keys.json")));
            assert_eq!(ts_keys.own_code(), ts_code.trim());
            assert_eq!(ts_keys.own_routing_id(), std::fs::read_to_string(d.join("ts-routing.txt")).unwrap().trim());
            std::fs::write(d.join("rust-code.txt"), rust.own_code()).unwrap();
            let s = seal(&json!({"hello": "from rust", "n": 1}), ts_code.trim()).unwrap();
            std::fs::write(d.join("rust-sealed.json"), serde_json::to_string(&s).unwrap()).unwrap();
        } else {
            let s: Sealed = serde_json::from_str(&std::fs::read_to_string(d.join("ts-sealed.json")).unwrap()).unwrap();
            assert_eq!(rust.open(&s).unwrap(), json!({"hello": "from ts", "n": 2}));
            std::fs::write(d.join("rust-opened.ok"), "ok").unwrap();
        }
    }
}
