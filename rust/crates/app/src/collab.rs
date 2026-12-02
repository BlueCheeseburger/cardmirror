//! Co-editing sessions, compatible with the desktop app's
//! (`src/editor/collab/*`): end-to-end encrypted Loro updates through the
//! CardMirror relay (`relay/server.py`).
//!
//! - Crypto: AES-256-GCM, blob = 12-byte IV ‖ ciphertext (`collab-crypto.ts`).
//! - Share codes: `cmshare1.<room>.<base64url key>` (+ `cmshare2` / `cmview1`
//!   with a minimum version); join links `https://cardmirror.app/#join=…&pass=…`.
//! - Relay: `POST /rooms`, `POST /rooms/{id}/updates` (octet-stream body =
//!   sealed blob), `GET /rooms/{id}/updates?after=N` (base64 blobs, optional
//!   compaction snapshot). The seed travels as the room's first update.
//! - Document: the loro-prosemirror layout, in `cardmirror_core::collab`.
//!
//! A worker thread owns the Loro document. The UI sends it the editor's
//! document whenever it changes; the worker reconciles that into Loro,
//! sends the new ops, polls for remote ones, and sends back the merged
//! document, tagged with the local change it already includes.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Key, Nonce};
use base64::Engine;
use cardmirror_core::collab::{config_text_style, read_doc, update_doc};
use loro::{ExportMode, LoroDoc, VersionVector};
use serde_json::Value;

/// The desktop release whose collaboration protocol this implements; sent
/// as `X-CardMirror-Version` so version-gated relays treat us like it.
pub const PROTOCOL_VERSION: &str = "1.18.0";

pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let mut out = nonce.to_vec();
    out.extend(cipher.encrypt(&nonce, plain).expect("encrypt"));
    out
}

pub fn open(key: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < 13 {
        return Err("sealed blob too short".into());
    }
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    cipher.decrypt(Nonce::from_slice(&sealed[..12]), &sealed[12..]).map_err(|_| "couldn't decrypt (wrong key?)".to_string())
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn encode_share_code(room: &str, key: &[u8; 32]) -> String {
    format!("cmshare1.{room}.{}", b64url(key))
}

/// A join link the desktop app's "Join" understands.
pub fn join_link(share: &str, guest_pass: Option<&str>) -> String {
    let mut s = format!("https://cardmirror.app/#join={}", urlencode(share));
    if let Some(p) = guest_pass {
        s.push_str(&format!("&pass={}", urlencode(p)));
    }
    s
}

fn urlencode(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.~".contains(c) { c.to_string() } else { format!("%{:02X}", c as u32) })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub room: String,
    pub key: [u8; 32],
    pub view: bool,
    pub guest_pass: Option<String>,
}

/// Accepts a share code, a view code, or a join link (`decodeShareCode` +
/// `parseJoinLinkHash`).
pub fn decode(input: &str) -> Option<Decoded> {
    let input = input.trim();
    let (code, pass) = if let Some(hash) = input.split_once('#').map(|(_, h)| h) {
        let mut code = None;
        let mut pass = None;
        for kv in hash.split('&') {
            let (k, v) = kv.split_once('=')?;
            let v = urldecode(v);
            match k {
                "join" => code = Some(v),
                "pass" if !v.is_empty() => pass = Some(v),
                _ => {}
            }
        }
        (code?, pass)
    } else {
        (input.to_string(), None)
    };
    let parts: Vec<&str> = code.split('.').collect();
    let view = parts.first() == Some(&"cmview1");
    let versioned = parts.len() >= 4 && (parts[0] == "cmshare2" || view);
    let bare = parts.len() == 3 && (parts[0] == "cmshare1" || view);
    if !versioned && !bare {
        return None;
    }
    let room = parts[1];
    if !(16..=64).contains(&room.len()) || !room.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return None;
    }
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[2].trim_end_matches('=')).ok()?;
    let key: [u8; 32] = key.try_into().ok()?;
    Some(Decoded { room: room.to_string(), key, view, guest_pass: pass })
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Relay HTTP client (`room-client.ts`).
#[derive(Clone)]
pub struct Relay {
    pub base: String,
    pub token: String,
    agent: ureq::Agent,
}

impl Relay {
    pub fn new(base: &str, token: &str) -> Self {
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout(Duration::from_secs(30)).build();
        Relay { base: base.trim_end_matches('/').to_string(), token: token.to_string(), agent }
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        self.agent
            .request(method, &format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("X-CardMirror-Version", PROTOCOL_VERSION)
    }

    fn err(e: ureq::Error) -> String {
        match e {
            ureq::Error::Status(401 | 403, _) => "the relay refused the token or invite".into(),
            ureq::Error::Status(404 | 410, _) => "that session has ended".into(),
            ureq::Error::Status(426, _) => "the relay requires a newer CardMirror".into(),
            ureq::Error::Status(c, r) => format!("relay error {c}: {}", r.into_string().unwrap_or_default()),
            e => format!("couldn't reach the relay: {e}"),
        }
    }

    // ---- Card-sharing mailbox (`/relay/messages`, `/relay/stream`) ----

    /// POST one sealed message (gzip, like the desktop app). Err carries
    /// whether the relay declined the credentials.
    pub fn post_message(&self, body: &Value) -> Result<(), (String, bool)> {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(body.to_string().as_bytes()).map_err(|e| (e.to_string(), false))?;
        let bytes = gz.finish().map_err(|e| (e.to_string(), false))?;
        match self.req("POST", "/messages").set("Content-Type", "application/json").set("Content-Encoding", "gzip").send_bytes(&bytes) {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(c @ (401 | 403), _)) => Err((format!("relay error {c}"), true)),
            Err(e) => Err((Self::err(e), false)),
        }
    }

    /// The messages waiting for a routing id.
    pub fn get_messages(&self, recipient: &str) -> Result<Vec<Value>, String> {
        let v: Value = self
            .req("GET", &format!("/messages?recipient={}", url_encode(recipient)))
            .call()
            .map_err(Self::err)?
            .into_json()
            .map_err(|e| e.to_string())?;
        Ok(v["messages"].as_array().cloned().unwrap_or_default())
    }

    pub fn delete_message(&self, id: &str) {
        let _ = self.req("DELETE", &format!("/messages/{}", url_encode(id))).call();
    }

    /// The push stream (server-sent events). Reads time out after a minute
    /// without even a heartbeat (the relay sends one every 25 s).
    pub fn open_stream(&self, recipient: &str) -> Result<Box<dyn std::io::Read + Send>, String> {
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(60)).build();
        match agent
            .get(&format!("{}/stream?recipient={}", self.base, url_encode(recipient)))
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("X-CardMirror-Version", PROTOCOL_VERSION)
            .set("Accept", "text/event-stream")
            .call()
        {
            Ok(r) => Ok(Box::new(r.into_reader())),
            Err(ureq::Error::Status(404, _)) => Err("404".into()),
            Err(e) => Err(Self::err(e)),
        }
    }

    /// New room: (roomId, guestPass).
    pub fn create_room(&self) -> Result<(String, Option<String>), String> {
        let v: Value = self.req("POST", "/rooms").call().map_err(Self::err)?.into_json().map_err(|e| e.to_string())?;
        let room = v["roomId"].as_str().ok_or("malformed room response")?.to_string();
        Ok((room, v["guestPass"].as_str().map(str::to_string)))
    }

    pub fn post_update(&self, room: &str, sealed: &[u8]) -> Result<u64, String> {
        let v: Value = self
            .req("POST", &format!("/rooms/{room}/updates"))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(sealed)
            .map_err(Self::err)?
            .into_json()
            .map_err(|e| e.to_string())?;
        v["seq"].as_u64().ok_or_else(|| "malformed update response".into())
    }

    /// Updates after `after`: (snapshot blob if any, [(seq, blob)], more, lastSeq).
    #[allow(clippy::type_complexity)]
    pub fn get_updates(&self, room: &str, after: u64) -> Result<(Option<Vec<u8>>, Vec<(u64, Vec<u8>)>, bool, u64), String> {
        let v: Value = self.req("GET", &format!("/rooms/{room}/updates?after={after}")).call().map_err(Self::err)?.into_json().map_err(|e| e.to_string())?;
        let dec = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string());
        let snap = match v["snapshot"]["blob"].as_str() {
            Some(b) => Some(dec(b)?),
            None => None,
        };
        let mut ups = Vec::new();
        for u in v["updates"].as_array().into_iter().flatten() {
            ups.push((u["seq"].as_u64().unwrap_or(0), dec(u["blob"].as_str().unwrap_or(""))?));
        }
        Ok((snap, ups, v["more"].as_bool().unwrap_or(false), v["lastSeq"].as_u64().unwrap_or(after)))
    }

    pub fn delete_room(&self, room: &str) -> Result<(), String> {
        self.req("DELETE", &format!("/rooms/{room}")).call().map_err(Self::err)?;
        Ok(())
    }
}

/// UI → worker.
pub enum ToWorker {
    /// The editor's document (full-attribute PM JSON) at change counter `n`.
    Local(u64, Value),
    Leave { end_room: bool },
}

/// Worker → UI.
pub enum FromWorker {
    /// The merged document, which includes local change `n`.
    Remote(u64, Value),
    Status(String),
    Error(String),
    Ended(String),
}

pub struct Handle {
    pub tx: Sender<ToWorker>,
    pub rx: Receiver<FromWorker>,
    pub share_code: String,
    pub join_link: String,
    pub host: bool,
    /// Last local change counter sent to the worker.
    pub sent: u64,
    pub status: String,
}

fn new_doc() -> LoroDoc {
    let d = LoroDoc::new();
    config_text_style(&d);
    d
}

/// Host a new session seeded with `pm` (the current document).
pub fn host(relay: Relay, pm: Value, n: u64, ctx: eframe::egui::Context) -> Result<Handle, String> {
    let (room, guest) = relay.create_room()?;
    let mut key = [0u8; 32];
    use aes_gcm::aead::rand_core::RngCore;
    OsRng.fill_bytes(&mut key);
    let doc = new_doc();
    update_doc(&doc, &pm);
    // The seed is the room's first regular update.
    let snap = doc.export(ExportMode::Snapshot).map_err(|e| e.to_string())?;
    let seq = relay.post_update(&room, &seal(&key, &snap))?;
    let share = encode_share_code(&room, &key);
    let link = join_link(&share, guest.as_deref());
    Ok(spawn(relay, room, key, doc, seq, n, share, link, true, ctx))
}

/// Join a session; returns the handle and the room's document.
pub fn join(relay: Relay, code: &Decoded, ctx: eframe::egui::Context) -> Result<(Handle, Value), String> {
    let doc = new_doc();
    let mut after = 0;
    loop {
        let (snap, ups, more, last) = relay.get_updates(&code.room, after)?;
        if let Some(s) = snap {
            doc.import(&open(&code.key, &s)?).map_err(|e| e.to_string())?;
        }
        for (_, b) in ups {
            doc.import(&open(&code.key, &b)?).map_err(|e| e.to_string())?;
        }
        after = last;
        if !more {
            break;
        }
    }
    let pm = read_doc(&doc).ok_or("the session has no document yet")?;
    let share = encode_share_code(&code.room, &code.key);
    let link = join_link(&share, code.guest_pass.as_deref());
    let h = spawn(relay, code.room.clone(), code.key, doc, after, 0, share, link, false, ctx);
    Ok((h, pm))
}

#[allow(clippy::too_many_arguments)]
fn spawn(relay: Relay, room: String, key: [u8; 32], doc: LoroDoc, seq: u64, n: u64, share: String, link: String, host: bool, ctx: eframe::egui::Context) -> Handle {
    let (tx, wrx) = channel::<ToWorker>();
    let (wtx, rx) = channel::<FromWorker>();
    std::thread::spawn(move || worker(relay, room, key, doc, seq, n, wrx, wtx, ctx));
    Handle { tx, rx, share_code: share, join_link: link, host, sent: n, status: "connected".into() }
}

#[allow(clippy::too_many_arguments)]
fn worker(relay: Relay, room: String, key: [u8; 32], doc: LoroDoc, mut seq: u64, mut local_n: u64, rx: Receiver<ToWorker>, tx: Sender<FromWorker>, ctx: eframe::egui::Context) {
    let mut sent_vv: VersionVector = doc.oplog_vv();
    let mut pending: Vec<Vec<u8>> = Vec::new();
    let mut last_poll = Instant::now() - Duration::from_secs(10);
    let mut failures = 0u32;
    let send = |m: FromWorker| {
        let _ = tx.send(m);
        ctx.request_repaint();
    };
    loop {
        // Local changes: reconcile, queue the new ops.
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(ToWorker::Local(n, pm)) => {
                local_n = n;
                update_doc(&doc, &pm);
                let vv = doc.oplog_vv();
                if vv != sent_vv {
                    if let Ok(b) = doc.export(ExportMode::updates(&sent_vv)) {
                        pending.push(seal(&key, &b));
                    }
                    sent_vv = vv;
                }
            }
            Ok(ToWorker::Leave { end_room }) => {
                // Flush what's queued, then go.
                for b in pending.drain(..) {
                    let _ = relay.post_update(&room, &b);
                }
                if end_room {
                    let _ = relay.delete_room(&room);
                }
                return;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
        }
        // Send queued ops (in order; a failure keeps the rest queued).
        while let Some(b) = pending.first() {
            match relay.post_update(&room, b) {
                Ok(s) => {
                    seq = seq.max(s);
                    pending.remove(0);
                    failures = 0;
                }
                Err(e) => {
                    failures += 1;
                    send(FromWorker::Status(format!("offline, {} change(s) waiting: {e}", pending.len())));
                    break;
                }
            }
        }
        // Poll for remote ops (the desktop app also streams; polling every
        // second is the catch-up path it falls back to).
        if last_poll.elapsed() >= Duration::from_millis(900) && pending.is_empty() {
            last_poll = Instant::now();
            match relay.get_updates(&room, seq) {
                Ok((snap, ups, _, last)) => {
                    let mut changed = false;
                    if let Some(s) = snap {
                        if let Ok(p) = open(&key, &s) {
                            changed |= doc.import(&p).is_ok();
                        }
                    }
                    for (_, b) in ups {
                        match open(&key, &b) {
                            Ok(p) => changed |= doc.import(&p).is_ok(),
                            Err(e) => send(FromWorker::Error(e)),
                        }
                    }
                    seq = seq.max(last);
                    if changed && doc.oplog_vv() != sent_vv {
                        // Remote ops arrived: hand the merged document back.
                        sent_vv = doc.oplog_vv();
                        if let Some(pm) = read_doc(&doc) {
                            send(FromWorker::Remote(local_n, pm));
                        }
                    }
                    if failures > 0 {
                        failures = 0;
                    }
                    send(FromWorker::Status("connected".into()));
                }
                Err(e) if e.contains("ended") => {
                    send(FromWorker::Ended(e));
                    return;
                }
                Err(e) => send(FromWorker::Status(format!("reconnecting: {e}"))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crypto_and_codes() {
        let key = [7u8; 32];
        let sealed = seal(&key, b"hello");
        assert_eq!(open(&key, &sealed).unwrap(), b"hello");
        assert!(open(&[8u8; 32], &sealed).is_err());
        let code = encode_share_code("0123456789abcdef0123456789abcdef", &key);
        let d = decode(&code).unwrap();
        assert_eq!((d.room.as_str(), d.key, d.view), ("0123456789abcdef0123456789abcdef", key, false));
        let link = join_link(&code, Some("pass+1"));
        let d2 = decode(&link).unwrap();
        assert_eq!(d2.guest_pass.as_deref(), Some("pass+1"));
        assert_eq!(d2.key, key);
        assert!(decode("cmshare1.XYZ.abc").is_none());
        assert!(decode(&format!("cmshare2.{}.{}.1.0.0", d.room, b64url(&key))).is_some());
    }
}

/// End-to-end over a real relay (run with CM_RELAY_URL and CM_RELAY_TOKEN).
#[cfg(test)]
mod e2e {
    use super::*;
    use cardmirror_core::collab::{doc_from_pm_json, pm_doc_json};
    use cardmirror_core::{Doc, Kind, Marks, Para, Pos};

    fn wait_remote(h: &Handle, secs: u64) -> Option<Value> {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if let Ok(FromWorker::Remote(_, pm)) = h.rx.recv_timeout(Duration::from_millis(200)) {
                return Some(pm);
            }
        }
        None
    }

    #[test]
    fn host_and_guest_exchange_edits() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let mut a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), 0, ctx.clone()).unwrap();
        std::fs::write(std::env::var("CM_SHARE_OUT").unwrap_or("/dev/null".into()), &host_h.share_code).ok();
        let code = decode(&host_h.share_code).unwrap();
        let (guest_h, pm) = join(Relay::new(&url, &token), &code, ctx.clone()).unwrap();
        let mut b = doc_from_pm_json(&pm);
        assert_eq!(b.plain_text(), "Shared tag\nshared body");
        // Guest edits; host sees it.
        b.insert_text(Pos::new(1, 0), "guest says ", &Marks::default());
        guest_h.tx.send(ToWorker::Local(1, pm_doc_json(&b))).unwrap();
        let got = wait_remote(&host_h, 10).expect("host got guest edit");
        a = doc_from_pm_json(&got);
        assert_eq!(a.paras[1].text(), "guest says shared body");
        // Host edits; guest sees it.
        a.insert_text(Pos::new(0, 0), "Host: ", &Marks::default());
        host_h.tx.send(ToWorker::Local(2, pm_doc_json(&a))).unwrap();
        let got = wait_remote(&guest_h, 10).expect("guest got host edit");
        assert_eq!(doc_from_pm_json(&got).plain_text(), "Host: Shared tag\nguest says shared body");
        if std::env::var("CM_KEEP_ROOM").is_err() {
            host_h.tx.send(ToWorker::Leave { end_room: true }).unwrap();
        }
        guest_h.tx.send(ToWorker::Leave { end_room: false }).unwrap();
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod ts_peer {
    use super::*;
    use cardmirror_core::collab::{doc_from_pm_json, pm_doc_json};
    use cardmirror_core::{Doc, Kind, Para};

    /// Hosts a room, writes its share code to CM_SHARE_OUT, and waits for a
    /// TS peer's edit (run with CM_TS_PEER=1 alongside the TS script).
    #[test]
    fn waits_for_a_typescript_peer() {
        if std::env::var("CM_TS_PEER").is_err() {
            return;
        }
        let (url, token) = (std::env::var("CM_RELAY_URL").unwrap(), std::env::var("CM_RELAY_TOKEN").unwrap());
        let ctx = eframe::egui::Context::default();
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Hosted by Rust"), Para::text_para(Kind::Normal, "body from rust")]);
        let h = host(Relay::new(&url, &token), pm_doc_json(&a), 0, ctx).unwrap();
        std::fs::write(std::env::var("CM_SHARE_OUT").unwrap(), &h.share_code).unwrap();
        let end = Instant::now() + Duration::from_secs(90);
        while Instant::now() < end {
            if let Ok(FromWorker::Remote(_, pm)) = h.rx.recv_timeout(Duration::from_millis(300)) {
                let d = doc_from_pm_json(&pm);
                println!("RUST GOT: {:?}", d.plain_text());
                assert!(d.plain_text().contains("TS PEER"));
                return;
            }
        }
        panic!("no edit from the TS peer");
    }
}

/// Percent-encode a query value (routing ids are base64url, so this is cheap).
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
