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
//! sends the new ops, takes remote ones from the room stream (with a
//! catch-up fetch on every connect, and polling while the stream is down),
//! and sends back the merged document, tagged with the local change it
//! already includes.
//!
//! Presence (`collab-cursors.ts`): each caret is a loro `EphemeralStore`
//! entry `{anchor, focus, user}` sent as encrypted `0x01` frames through
//! `POST /rooms/{id}/presence` and delivered over the stream.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Key, Nonce};
use base64::Engine;
use cardmirror_core::collab::{config_text_style, doc_from_pm_json, read_doc, update_doc, PmMap};
use cardmirror_core::{Pos, Thread};

use crate::sessions::SessionRecord;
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

/// The view-only twin of a share code (`encodeViewCode`): holders join as
/// spectators.
pub fn encode_view_code(room: &str, key: &[u8; 32]) -> String {
    format!("cmview1.{room}.{}", b64url(key))
}

/// The desktop release that first runs view-only (`SPECTATOR_MIN_VERSION`).
pub const SPECTATOR_MIN_VERSION: &str = "1.16.0";
/// The edit-invite floor for movable-list rooms, which this edition makes
/// (`MOVABLE_ROOMS_MIN_VERSION`).
pub const MOVABLE_ROOMS_MIN_VERSION: &str = "1.0.0";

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
    /// This machine's routing id, named when the bearer is an account entitlement.
    pub routing: Option<String>,
    agent: ureq::Agent,
}

impl Relay {
    pub fn new(base: &str, token: &str) -> Self {
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout(Duration::from_secs(30)).build();
        Relay { base: base.trim_end_matches('/').to_string(), token: token.to_string(), routing: None, agent }
    }

    pub fn with_routing(mut self, routing: Option<String>) -> Self {
        self.routing = routing;
        self
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        let r = self.agent.request(method, &format!("{}{}", self.base, path)).set("Authorization", &format!("Bearer {}", self.token)).set("X-CardMirror-Version", PROTOCOL_VERSION);
        match &self.routing {
            Some(rc) => r.set("X-CardMirror-Routing", rc),
            None => r,
        }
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

    /// Post an inbox-mirroring message: the relay takes it only for a machine
    /// on the sender's own account.
    pub fn post_mirror(&self, body: &Value) -> crate::mirror::Sent {
        use crate::mirror::Sent;
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let Some(bytes) = gz.write_all(body.to_string().as_bytes()).ok().and_then(|_| gz.finish().ok()) else { return Sent::Fail };
        match self.req("POST", "/messages").set("Content-Type", "application/json").set("Content-Encoding", "gzip").set("X-CardMirror-Mirror", "1").send_bytes(&bytes) {
            Ok(_) => Sent::Ok,
            Err(ureq::Error::Status(403, r)) => {
                if r.into_string().unwrap_or_default().contains("mirrorNotSameAccount") { Sent::NotSameAccount } else { Sent::Auth }
            }
            Err(ureq::Error::Status(401, _)) => Sent::Auth,
            Err(_) => Sent::Fail,
        }
    }

    /// Whether the machine behind a routing id is on this one's account.
    pub fn mirror_check(&self, routing: &str) -> crate::mirror::Account {
        use crate::mirror::Account;
        match self.req("POST", "/mirror/check").send_json(serde_json::json!({ "routingCode": routing })) {
            Ok(r) => match r.into_json::<Value>().ok().and_then(|v| v["sameAccount"].as_bool()) {
                Some(true) => Account::Same,
                Some(false) => Account::Different,
                None => Account::Error,
            },
            Err(ureq::Error::Status(401 | 403, _)) => Account::Unauthorized,
            Err(_) => Account::Error,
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
        let mut req = agent.get(&format!("{}/stream?recipient={}", self.base, url_encode(recipient))).set("Authorization", &format!("Bearer {}", self.token)).set("X-CardMirror-Version", PROTOCOL_VERSION).set("Accept", "text/event-stream");
        if let Some(rc) = &self.routing {
            req = req.set("X-CardMirror-Routing", rc);
        }
        match req.call()
        {
            Ok(r) => Ok(Box::new(r.into_reader())),
            Err(ureq::Error::Status(404, _)) => Err("404".into()),
            Err(e) => Err(Self::err(e)),
        }
    }

    /// New room: (roomId, guestPass).
    /// New room: (roomId, guestPass, viewPass). The passes come only from
    /// relays that mint them.
    pub fn create_room(&self) -> Result<(String, Option<String>, Option<String>), String> {
        let v: Value = self.req("POST", "/rooms").call().map_err(Self::err)?.into_json().map_err(|e| e.to_string())?;
        let room = v["roomId"].as_str().ok_or("malformed room response")?.to_string();
        Ok((room, v["guestPass"].as_str().map(str::to_string), v["viewPass"].as_str().map(str::to_string)))
    }

    /// A spectator pass for a live room (`fetchViewPass`); None when the
    /// relay has no spectators.
    pub fn fetch_view_pass(&self, room: &str) -> Option<String> {
        let v: Value = self.req("GET", &format!("/rooms/{room}/view-pass")).call().ok()?.into_json().ok()?;
        v["viewPass"].as_str().map(str::to_string)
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

    /// Host compaction (`postSnapshot`): a sealed snapshot of the whole
    /// document that stands in for every update up to `covers`.
    pub fn post_snapshot(&self, room: &str, sealed: &[u8], covers: u64) -> Result<(), String> {
        let blob = base64::engine::general_purpose::STANDARD.encode(sealed);
        self.req("POST", &format!("/rooms/{room}/snapshot"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({ "blob": blob, "coversThroughSeq": covers }).to_string())
            .map_err(Self::err)?;
        Ok(())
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

    /// The room's push stream (`GET /rooms/{id}/stream?sid=`): server-sent
    /// `hello`, then update / presence / end frames, a heartbeat every 25 s.
    /// Reads time out every second so the reader can notice it should
    /// stop (and close the connection, freeing its seat right away); the
    /// caller treats 60 s without data as a dead stream.
    pub fn open_room_stream(&self, room: &str, sid: &str) -> Result<Box<dyn std::io::Read + Send>, String> {
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(20)).timeout_read(STREAM_POLL).build();
        match agent
            .get(&format!("{}/rooms/{room}/stream?sid={}", self.base, url_encode(sid)))
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("X-CardMirror-Version", PROTOCOL_VERSION)
            .set("Accept", "text/event-stream")
            .call()
        {
            Ok(r) => Ok(Box::new(r.into_reader())),
            Err(ureq::Error::Status(410, _)) => Err("ended".into()),
            // Full: the refusal may carry a spectator pass ("watch instead").
            Err(ureq::Error::Status(409, r)) => {
                let pass = r.into_json::<Value>().ok().and_then(|v| v["viewPass"].as_str().map(str::to_string));
                Err(format!("full:{}", pass.unwrap_or_default()))
            }
            Err(ureq::Error::Status(c @ (404 | 405 | 501), _)) => Err(format!("no stream ({c})")),
            Err(e) => Err(Self::err(e)),
        }
    }

    /// Presence fan-out (`POST /rooms/{id}/presence?from=<sid>`): never
    /// stored, not echoed to our own stream.
    pub fn post_presence(&self, room: &str, sid: &str, sealed: &[u8]) -> Result<(), String> {
        self.req("POST", &format!("/rooms/{room}/presence?from={}", url_encode(sid)))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(sealed)
            .map_err(Self::err)?;
        Ok(())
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
    /// Comment threads changed in the editor: what it had before, and now.
    Threads { base: Vec<Thread>, now: Vec<Thread> },
    /// The local selection (anchor, head), for partners' cursor overlay.
    Cursor(Pos, Pos),
    /// Show / broadcast cursors, and the name partners see.
    Presence { show: bool, name: String, hue: Option<u32>, away: bool },
    /// The ranges AI calls hold here (re-sent every couple of seconds; empty clears), for partners' "AI is editing here" tags.
    Lease(Vec<(Pos, Pos, String)>),
    /// Get the room's view pass (for a view link).
    FetchViewPass,
    /// `keep`: stay resumable (the saved record stays); else it's deleted.
    Leave { end_room: bool, keep: bool },
    /// Undo / redo in the room's own history; `n` is the editor's change counter it was asked at.
    Undo { redo: bool, n: u64 },
    /// Say who we are, inside the encrypted session (`declareSelf`).
    Declare(String),
    /// From the stream thread.
    Stream(StreamEvent),
}

/// What the room stream delivers.
pub enum StreamEvent {
    /// Connected; the spectator count if the relay sends one.
    Hello(Option<u32>),
    Watchers(u32),
    /// The room is full on first connect; a view pass if offered.
    Full(Option<String>),
    Update(Vec<u8>),
    Presence(Vec<u8>),
    Down(String),
    /// The relay has no stream: stay on polling.
    Unsupported,
    Ended(String),
}

/// A partner's advertisement of the text their AI is working on (`LeaseAd`).
#[derive(Clone, Debug, PartialEq)]
pub struct LeaseAd {
    pub peer: String,
    pub name: String,
    pub ranges: Vec<(Pos, Pos, String)>,
}

const FRAME_LEASE: u8 = 0x02;

fn pm_map(doc: &LoroDoc) -> PmMap {
    PmMap::build(&read_doc(doc).unwrap_or_default())
}

/// The lease frame (`LeaseAd`): ranges in ProseMirror's positions, as the
/// Electron app sends and reads them.
fn lease_frame(peer: &str, name: &str, ranges: &[(Pos, Pos, String)], map: &PmMap) -> Vec<u8> {
    let range = |(a, b, l): &(Pos, Pos, String)| Some(serde_json::json!({"from": map.to_pm(a.para, a.offset, false)?, "to": map.to_pm(b.para, b.offset, true)?, "label": l}));
    let rs: Vec<Value> = ranges.iter().filter_map(range).collect();
    let mut f = vec![FRAME_LEASE];
    f.extend(serde_json::json!({"peer": peer, "name": name, "ranges": rs}).to_string().into_bytes());
    f
}

fn parse_lease(frame: &[u8], map: impl FnOnce() -> PmMap) -> Option<LeaseAd> {
    if frame.first() != Some(&FRAME_LEASE) {
        return None;
    }
    let v: Value = serde_json::from_slice(&frame[1..]).ok()?;
    let map = map();
    let pos = |v: &Value| map.from_pm(v.as_u64()? as usize).map(|(p, o)| Pos::new(p, o));
    let range = |r: &Value| (r["to"].as_u64() > r["from"].as_u64()).then(|| Some((pos(&r["from"])?, pos(&r["to"])?, r["label"].as_str().unwrap_or("AI").to_string())))?;
    let ranges = v["ranges"].as_array()?.iter().filter_map(range).collect();
    Some(LeaseAd { peer: v["peer"].as_str()?.to_string(), name: v["name"].as_str().unwrap_or("Partner").trim().to_string(), ranges })
}

/// A partner in the room (`presence()` in collab-cursors.ts).
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub peer: String,
    pub name: String,
    /// `peerColor`'s hue (`hsl(hue, 70%, 45%)`).
    pub hue: u32,
    /// Working in another document right now.
    pub away: bool,
    pub anchor: Option<Pos>,
    pub head: Option<Pos>,
}

/// Worker → UI.
pub enum FromWorker {
    /// The merged document, which includes local change `n`, and whose edits came in.
    Remote(u64, Value, Vec<String>),
    /// What each participant says of themselves: (session id, declaration).
    Who(Vec<(String, String)>),
    /// The room's comment threads (after a merge, or a partner's change).
    Threads(Vec<Thread>),
    /// Everyone else in the room, with their cursors where known.
    Peers(Vec<Peer>),
    /// What partners' AI calls hold right now.
    Leases(Vec<LeaseAd>),
    /// How many spectators are watching.
    Watchers(u32),
    /// The room's view pass, or None when the relay has no spectators.
    ViewPass(Option<String>),
    /// The room is full; a view pass to watch instead, if offered.
    Full(Option<String>),
    /// The document after an undo / redo, with what to tell the user (a skipped or refused step).
    Undone { n: u64, pm: Value, notice: Option<String> },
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
    /// Partners (self excluded), refreshed by the worker.
    pub peers: Vec<Peer>,
    /// Our own peer id and hue, for the "who's here" dots.
    pub me: (String, u32),
    /// Last selection sent, so an unchanged caret isn't re-sent.
    pub sent_sel: Option<(Pos, Pos)>,
    /// What the worker was last told about presence.
    pub presence_cfg: Option<(bool, String, Option<u32>, bool)>,
    /// What partners' AI calls are holding.
    pub lease_ads: Vec<LeaseAd>,
    /// When our own leases were last advertised.
    pub lease_sent: Option<Instant>,
    /// Joined with a view code: read-only, no cursors, no edits sent.
    pub spectator: bool,
    /// The room's id and key (for the view code).
    pub room: String,
    pub key: [u8; 32],
    /// Spectator pass: Some(Some) known, Some(None) the relay has none,
    /// None not asked yet.
    pub view_pass: Option<Option<String>>,
    pub view_asked: bool,
    pub watchers: u32,
    /// The comment threads last exchanged with the worker.
    pub threads_base: Vec<Thread>,
    /// The document's id was written beside the saved session (once).
    pub doc_id_noted: bool,
    /// Our declaration went out (once per join).
    pub declared: bool,
    /// Whose edits came in since the document last took them.
    pub edited_by: Vec<String>,
}

impl Handle {
    pub fn view_code(&self) -> String {
        encode_view_code(&self.room, &self.key)
    }

    /// The view link, once the view pass is known.
    pub fn view_link(&self) -> Option<String> {
        self.view_pass.clone().flatten().map(|p| join_link(&self.view_code(), Some(&p)))
    }
}

fn new_doc() -> LoroDoc {
    let d = LoroDoc::new();
    config_text_style(&d);
    d
}

/// Host a new session seeded with `pm` (the current document).
pub fn host(relay: Relay, pm: Value, threads: &[Thread], n: u64, title: &str, ctx: eframe::egui::Context) -> Result<Handle, String> {
    let (room, guest, view) = relay.create_room()?;
    let mut key = [0u8; 32];
    use aes_gcm::aead::rand_core::RngCore;
    OsRng.fill_bytes(&mut key);
    let doc = new_doc();
    update_doc(&doc, &pm);
    // Thread content rides in the room too (`seedFromView`).
    cardmirror_core::collab::write_thread_changes(&doc, &[], threads);
    // The seed is the room's first regular update.
    let snap = doc.export(ExportMode::Snapshot).map_err(|e| e.to_string())?;
    let seq = relay.post_update(&room, &seal(&key, &snap))?;
    let share = encode_share_code(&room, &key);
    let link = join_link(&share, guest.as_deref());
    let rec = SessionRecord { room: room.clone(), key: b64url(&key), share_code: share.clone(), join_link: link.clone(), host: true, view_pass: view.clone(), title: title.to_string(), ..Default::default() };
    let vv = doc.oplog_vv();
    let mut h = spawn(relay, room, key, doc, seq, n, share, link, true, false, rec, vv, ctx);
    if view.is_some() {
        h.view_pass = Some(view);
    }
    Ok(h)
}

/// Join a session; returns the handle and the room's document.
pub fn join(relay: Relay, code: &Decoded, own_token: &str, title: &str, ctx: eframe::egui::Context) -> Result<(Handle, Value, Vec<Thread>), String> {
    let view_token = relay.token.clone();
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
    // Never join what can't be shown: the first edit would empty it for everyone.
    if cardmirror_core::collab::unreadable(&doc, &doc_from_pm_json(&pm)) {
        return Err("This copy of CardMirror could not read the shared document. Nothing in the session was changed. Update CardMirror and try again.".into());
    }
    let threads = cardmirror_core::collab::read_threads(&doc);
    // The saved record's name: the caller's, else the document's first line.
    let title = if title.is_empty() {
        doc_from_pm_json(&pm).paras.iter().map(|p| p.text().trim().to_string()).find(|t| !t.is_empty()).map(|t| t.chars().take(60).collect()).unwrap_or_else(|| "Shared session".to_string())
    } else {
        title.to_string()
    };
    let title = title.as_str();
    // A spectator only ever holds the view code: it can't hand out edits.
    let (share, link) = if code.view {
        let v = encode_view_code(&code.room, &code.key);
        let l = join_link(&v, Some(&relay.token));
        (v, l)
    } else {
        let s = encode_share_code(&code.room, &code.key);
        let l = join_link(&s, code.guest_pass.as_deref());
        (s, l)
    };
    let rec = SessionRecord {
        room: code.room.clone(),
        key: b64url(&code.key),
        share_code: share.clone(),
        join_link: link.clone(),
        spectator: code.view,
        pass: (relay.token != own_token).then(|| relay.token.clone()),
        title: title.to_string(),
        ..Default::default()
    };
    let vv = doc.oplog_vv();
    let mut h = spawn(relay, code.room.clone(), code.key, doc, after, 0, share, link, false, code.view, rec, vv, ctx);
    if code.view {
        // Its credential is the view pass.
        h.view_pass = Some(Some(view_token.clone()));
    }
    Ok((h, pm, threads))
}

/// Rejoin a saved session: its saved document, a catch-up from where it
/// was, and the edits the relay hadn't confirmed sent first.
pub fn resume(relay: Relay, rec: &SessionRecord, ctx: eframe::egui::Context) -> Result<(Handle, Value, Vec<Thread>), String> {
    let key = rec.key_bytes().ok_or("the saved session is damaged")?;
    let doc = new_doc();
    let snap = crate::sessions::snapshot(&rec.room).ok_or("the saved session's document is missing")?;
    doc.import(&snap).map_err(|e| e.to_string())?;
    let mut after = rec.seq;
    loop {
        let (s, ups, more, last) = relay.get_updates(&rec.room, after)?;
        if let Some(s) = s {
            doc.import(&open(&key, &s)?).map_err(|e| e.to_string())?;
        }
        for (_, b) in ups {
            doc.import(&open(&key, &b)?).map_err(|e| e.to_string())?;
        }
        after = last.max(after);
        if !more {
            break;
        }
    }
    let pm = read_doc(&doc).ok_or("the session has no document")?;
    let threads = cardmirror_core::collab::read_threads(&doc);
    let posted = base64::engine::general_purpose::STANDARD.decode(&rec.posted_vv).ok().and_then(|b| VersionVector::decode(&b).ok()).unwrap_or_default();
    let mut h = spawn(relay, rec.room.clone(), key, doc, after, 0, rec.share_code.clone(), rec.join_link.clone(), rec.host, rec.spectator, rec.clone(), posted, ctx);
    if rec.spectator {
        h.view_pass = rec.pass.clone().map(Some);
    } else if rec.view_pass.is_some() {
        h.view_pass = Some(rec.view_pass.clone());
    }
    Ok((h, pm, threads))
}

#[allow(clippy::too_many_arguments)]
fn spawn(relay: Relay, room: String, key: [u8; 32], doc: LoroDoc, seq: u64, n: u64, share: String, link: String, host: bool, spectator: bool, rec: SessionRecord, posted: VersionVector, ctx: eframe::egui::Context) -> Handle {
    let (tx, wrx) = channel::<ToWorker>();
    let (wtx, rx) = channel::<FromWorker>();
    let me = doc.peer_id().to_string();
    let hue = cardmirror_core::usercolor::peer_hue(&me);
    let stream_tx = tx.clone();
    let wroom = room.clone();
    std::thread::spawn(move || worker(relay, wroom, key, doc, seq, n, spectator, host, rec, posted, wrx, stream_tx, wtx, ctx));
    Handle { tx, rx, share_code: share, join_link: link, host, sent: n, status: "connected".into(), peers: Vec::new(), me: (me, hue), sent_sel: None, presence_cfg: None, lease_ads: Vec::new(), lease_sent: None, spectator, room, key, view_pass: None, view_asked: false, watchers: 0, threads_base: Vec::new(), doc_id_noted: false, declared: false, edited_by: Vec::new() }
}

/// A session with nobody behind it, for the test script: what is sent on the
/// returned channel shows as if it came from the room.
pub fn pretend() -> (Handle, Sender<FromWorker>) {
    let (tx, wrx) = channel();
    let (wtx, rx) = channel();
    std::mem::forget(wrx);
    let h = Handle { tx, rx, share_code: String::new(), join_link: String::new(), host: true, sent: 0, status: "connected".into(), peers: Vec::new(), me: ("1".into(), 210), sent_sel: None, presence_cfg: None, lease_ads: Vec::new(), lease_sent: None, spectator: false, room: "test".into(), key: [0; 32], view_pass: None, view_asked: true, watchers: 0, threads_base: Vec::new(), doc_id_noted: true, declared: true, edited_by: Vec::new() };
    (h, wtx)
}

// collab-cursors.ts timings.
const FRAME_CURSOR: u8 = 0x01;
const CURSOR_THROTTLE: Duration = Duration::from_millis(250);
const KEEPALIVE: Duration = Duration::from_secs(15);
const STORE_TIMEOUT_MS: i64 = 45_000;
/// Catch-up poll while the stream is live (it delivers updates itself),
/// and while it's down (the desktop app's fallback cadence).
/// Host compaction cadence: a snapshot every this many posted updates.
const SNAPSHOT_EVERY: u64 = 50;
const POLL_LIVE: Duration = Duration::from_secs(15);
const POLL_DOWN: Duration = Duration::from_millis(900);
/// The room stream's read timeout, and how long silence means it's dead
/// (the relay sends a heartbeat every 25 s).
const STREAM_POLL: Duration = Duration::from_secs(1);
const STREAM_DEAD: Duration = Duration::from_secs(60);

/// Read the room stream, reconnecting with backoff, until `stop`.
///
/// `gate` is held from connecting until `hello`, and the worker holds it
/// for each catch-up fetch, so this client never opens its stream while
/// its own fetch is in flight: the relay's stream handler updates the room
/// row on its event loop, and a fetch holding that row's share lock until
/// its response is written would freeze the relay.
pub(crate) fn stream_thread(relay: Relay, room: String, sid: String, ev: impl Fn(StreamEvent) -> bool, stop: std::sync::Arc<std::sync::atomic::AtomicBool>, gate: std::sync::Arc<std::sync::Mutex<()>>) {
    use std::io::BufRead;
    use std::sync::atomic::Ordering;
    let mut backoff = 1u64;
    let mut ever_helloed = false;
    while !stop.load(Ordering::SeqCst) {
        let mut held = Some(gate.lock().unwrap_or_else(|e| e.into_inner()));
        match relay.open_room_stream(&room, &sid) {
            Ok(r) => {
                let mut event = String::new();
                let mut helloed = false;
                let mut reader = std::io::BufReader::new(r);
                let mut buf = String::new();
                let mut last_data = Instant::now();
                loop {
                    if stop.load(Ordering::SeqCst) {
                        return; // dropping the reader closes the connection
                    }
                    // A timeout keeps what was read so far in `buf`.
                    match reader.read_line(&mut buf) {
                        Ok(0) => break,
                        Ok(_) => last_data = Instant::now(),
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                            if last_data.elapsed() >= STREAM_DEAD {
                                break;
                            }
                            continue;
                        }
                        Err(_) => break,
                    }
                    if !buf.ends_with('\n') {
                        continue;
                    }
                    let line = buf.trim_end_matches(['\n', '\r']).to_string();
                    buf.clear();
                    if let Some(e) = line.strip_prefix("event:") {
                        event = e.trim().to_string();
                    } else if let Some(d) = line.strip_prefix("data:") {
                        let d = d.trim();
                        if event == "hello" {
                            helloed = true;
                            ever_helloed = true;
                            held = None;
                            backoff = 1;
                            let w = serde_json::from_str::<Value>(d).ok().and_then(|v| v["watchers"].as_u64()).map(|n| n as u32);
                            if !ev(StreamEvent::Hello(w)) {
                                return;
                            }
                        } else if let Ok(f) = serde_json::from_str::<Value>(d) {
                            let blob = || f["blob"].as_str().and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok());
                            let ok = match f["t"].as_str() {
                                Some("u") => blob().is_none_or(|b| ev(StreamEvent::Update(b))),
                                Some("p") => blob().is_none_or(|b| ev(StreamEvent::Presence(b))),
                                Some("w") => f["n"].as_u64().is_none_or(|n| ev(StreamEvent::Watchers(n as u32))),
                                Some("end") => {
                                    ev(StreamEvent::Ended("the host ended the session".into()));
                                    return;
                                }
                                _ => true,
                            };
                            if !ok {
                                return;
                            }
                        }
                    } else if line.is_empty() {
                        event.clear();
                    }
                }
                drop(held.take());
                if !ev(StreamEvent::Down(if helloed { "stream closed".into() } else { "stream refused".into() })) {
                    return;
                }
            }
            Err(e) if e == "ended" => {
                ev(StreamEvent::Ended("that session has ended".into()));
                return;
            }
            // Full on a first join is final; on a reconnect our own
            // not-yet-reaped connection may be the one counted: retry.
            Err(e) if e.starts_with("full:") && !ever_helloed => {
                let p = e["full:".len()..].to_string();
                ev(StreamEvent::Full((!p.is_empty()).then_some(p)));
                return;
            }
            Err(e) if e.starts_with("no stream") => {
                ev(StreamEvent::Unsupported);
                return;
            }
            Err(e) => {
                if !ev(StreamEvent::Down(e)) {
                    return;
                }
            }
        }
        drop(held);
        for _ in 0..backoff * 4 {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        backoff = (backoff * 2).min(60);
    }
}

/// The cursor overlay's state inside the worker (`installCursorPresence`).
struct Presence {
    store: loro::awareness::EphemeralStore,
    me: String,
    show: bool,
    /// A spectator: sees cursors, never sends one.
    silent: bool,
    name: String,
    /// The color from this machine's pairing code.
    hue: Option<u32>,
    /// In the session, but working in another document or window.
    away: bool,
    /// Where the caret last was, for coming back.
    at: Option<(Pos, Pos)>,
    /// Bytes of the store's latest local update (what goes on the wire).
    outbox: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    _sub: loro::Subscription,
    send_at: Option<Instant>,
    last_sent: Option<Vec<u8>>,
    last_keepalive: Instant,
    last_value: Option<loro::LoroValue>,
    peers_sent: Vec<Peer>,
    last_expire: Instant,
}

impl Presence {
    fn new(me: String) -> Self {
        let store = loro::awareness::EphemeralStore::new(STORE_TIMEOUT_MS);
        let outbox = std::sync::Arc::new(std::sync::Mutex::new(None));
        let o = outbox.clone();
        let sub = store.subscribe_local_updates(Box::new(move |b: &Vec<u8>| {
            if let Ok(mut g) = o.lock() {
                *g = Some(b.clone());
            }
            true
        }));
        Presence { store, me, show: true, silent: false, name: "Partner".into(), hue: None, away: false, at: None, outbox, _sub: sub, send_at: None, last_sent: None, last_keepalive: Instant::now(), last_value: None, peers_sent: Vec::new(), last_expire: Instant::now() }
    }

    fn color(&self) -> String {
        format!("hsl({}, 70%, 45%)", self.hue.unwrap_or_else(|| cardmirror_core::usercolor::peer_hue(&self.me)))
    }

    /// Our caret moved: set the store entry and schedule a (throttled) send.
    fn set_cursor(&mut self, ix: &cardmirror_core::collab::BlockIndex, anchor: Pos, head: Pos) {
        if !self.show || self.silent {
            return;
        }
        let a = ix.cursor_at(anchor.para, anchor.offset);
        let f = if head == anchor { a.clone() } else { ix.cursor_at(head.para, head.offset) };
        let v = cardmirror_core::collab::presence_value(a.as_ref(), f.as_ref(), &self.name, &self.color(), true);
        self.at = Some((anchor, head));
        let v = if self.away { cardmirror_core::collab::presence_value(None, None, &self.name, &self.color(), false) } else { v };
        if self.last_value.as_ref() == Some(&v) {
            return;
        }
        self.store.set(&self.me, v.clone());
        self.last_value = Some(v);
        self.send_at.get_or_insert(Instant::now() + CURSOR_THROTTLE);
    }

    /// Re-announce (keepalive, stream reconnect): clears the dedupe so the
    /// byte-identical refresh goes out.
    fn rebroadcast(&mut self) {
        if !self.show || self.silent {
            return;
        }
        if let Some(v) = self.last_value.clone() {
            self.last_sent = None;
            self.store.set(&self.me, v);
            self.send_at.get_or_insert(Instant::now() + CURSOR_THROTTLE);
        }
        self.last_keepalive = Instant::now();
    }

    /// The pending frame, if one is due and differs from the last sent.
    fn due_frame(&mut self) -> Option<Vec<u8>> {
        if self.last_keepalive.elapsed() >= KEEPALIVE {
            self.rebroadcast();
        }
        let at = self.send_at?;
        if Instant::now() < at {
            return None;
        }
        self.send_at = None;
        let bytes = self.outbox.lock().ok()?.take()?;
        if !self.show || self.last_sent.as_ref() == Some(&bytes) {
            return None;
        }
        self.last_sent = Some(bytes.clone());
        let mut f = Vec::with_capacity(bytes.len() + 1);
        f.push(FRAME_CURSOR);
        f.extend(bytes);
        Some(f)
    }

    /// Departure: delete our entry; the delete's bytes, if any.
    fn farewell(&mut self) -> Option<Vec<u8>> {
        if !self.show || self.silent || self.last_value.is_none() {
            return None;
        }
        if let Ok(mut g) = self.outbox.lock() {
            *g = None;
        }
        self.store.delete(&self.me);
        self.last_value = None;
        let bytes = self.outbox.lock().ok()?.take()?;
        let mut f = vec![FRAME_CURSOR];
        f.extend(bytes);
        Some(f)
    }

    fn apply_remote(&mut self, frame: &[u8]) -> bool {
        if frame.len() < 2 || frame[0] != FRAME_CURSOR {
            return false;
        }
        self.store.apply(&frame[1..]).is_ok()
    }

    /// Everyone else, with cursors resolved against the current document.
    fn peers(&mut self, doc: &LoroDoc, ix: &cardmirror_core::collab::BlockIndex) -> Vec<Peer> {
        if self.last_expire.elapsed() >= Duration::from_secs(3) {
            self.store.remove_outdated();
            self.last_expire = Instant::now();
        }
        let mut out: Vec<Peer> = self
            .store
            .get_all_states()
            .into_iter()
            .filter(|(k, _)| *k != self.me)
            .map(|(k, v)| {
                let (a, f, name, color) = cardmirror_core::collab::read_presence(&v);
                let loc = |c: Option<loro::cursor::Cursor>| c.and_then(|c| ix.locate(doc, &c)).map(|(p, o)| Pos::new(p, o));
                let anchor = loc(a);
                let head = loc(f).or(anchor);
                Peer {
                    hue: cardmirror_core::usercolor::display_hue(color.as_deref(), &k),
                    away: cardmirror_core::collab::presence_away(&v),
                    name: name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Partner".into()),
                    peer: k,
                    anchor,
                    head,
                }
            })
            .collect();
        out.sort_by(|a, b| a.peer.cmp(&b.peer));
        out
    }
}

/// The participants' declarations in the session's `meta` map.
fn declarations(doc: &LoroDoc) -> Vec<(String, String)> {
    let mut v = Vec::new();
    doc.get_map("meta").for_each(|k, x| {
        if let (Some(peer), Some(s)) = (k.strip_prefix(cardmirror_core::round_mode::WHO_PREFIX), x.into_value().ok().and_then(|x| x.into_string().ok())) {
            v.push((peer.to_string(), s.to_string()));
        }
    });
    v.sort();
    v
}

fn random_sid() -> String {
    use aes_gcm::aead::rand_core::RngCore;
    let mut b = [0u8; 12];
    OsRng.fill_bytes(&mut b);
    b64url(&b)
}

#[allow(clippy::too_many_arguments)]
fn worker(relay: Relay, room: String, key: [u8; 32], doc: LoroDoc, mut seq: u64, mut local_n: u64, spectator: bool, host: bool, mut rec: SessionRecord, mut posted_vv: VersionVector, rx: Receiver<ToWorker>, self_tx: Sender<ToWorker>, tx: Sender<FromWorker>, ctx: eframe::egui::Context) {
    let mut sent_vv: VersionVector = doc.oplog_vv();
    // Sealed updates waiting to post, each with the version it brings the
    // relay to (what `posted_vv` becomes once it's confirmed).
    let mut pending: Vec<(Vec<u8>, VersionVector)> = Vec::new();
    // A resumed session: what the relay never confirmed goes first.
    if !spectator && posted_vv != sent_vv && posted_vv != VersionVector::default() {
        if let Ok(b) = doc.export(ExportMode::updates(&posted_vv)) {
            pending.push((seal(&key, &b), sent_vv.clone()));
        }
    }
    if posted_vv == VersionVector::default() {
        posted_vv = sent_vv.clone();
    }
    // The saved record (`collab-persist.ts`): rewritten when something
    // changed, every 2.5 s (10 s for a big document).
    let mut last_save = Instant::now() - Duration::from_secs(60);
    let mut saved_state: Option<(VersionVector, VersionVector, u64)> = None;
    let mut big = false;
    let persist = |rec: &mut SessionRecord, seq: u64, posted: &VersionVector, big: &mut bool| {
        let Ok(snap) = doc.export(ExportMode::Snapshot) else { return };
        *big = snap.len() > 4 * 1024 * 1024;
        rec.seq = seq;
        rec.posted_vv = base64::engine::general_purpose::STANDARD.encode(posted.encode());
        rec.saved_at = crate::sessions::now_ms();
        let _ = crate::sessions::save(rec, &snap);
    };
    let mut last_poll = Instant::now() - Duration::from_secs(60);
    let mut failures = 0u32;
    let send = |m: FromWorker| {
        let _ = tx.send(m);
        ctx.request_repaint();
    };
    let sid = random_sid();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gate = std::sync::Arc::new(std::sync::Mutex::new(()));
    {
        let (r, room, sid, stop, gate) = (relay.clone(), room.clone(), sid.clone(), stop.clone(), gate.clone());
        std::thread::spawn(move || stream_thread(r, room, sid, move |e| self_tx.send(ToWorker::Stream(e)).is_ok(), stop, gate));
    }
    // The first catch-up waits for the stream's hello (as the desktop
    // app's does), or a few seconds if it doesn't come.
    let started = Instant::now();
    let mut first_hello = false;
    let _stop_guard = StopOnDrop(stop.clone());
    let mut live = false;
    let mut pres = Presence::new(doc.peer_id().to_string());
    pres.silent = spectator;
    let mut ix = cardmirror_core::collab::BlockIndex::build(&doc);
    let mut ix_vv = doc.oplog_vv();
    let mut peers_dirty = false;
    let mut lease_ads: Vec<(LeaseAd, Instant)> = Vec::new();
    let mut threads_sent = cardmirror_core::collab::read_threads(&doc);
    let mut last_peers = Instant::now();
    let mut who_sent = declarations(&doc);
    if !who_sent.is_empty() {
        let _ = tx.send(FromWorker::Who(who_sent.clone()));
    }
    // Imports remote bytes; true when the document changed.
    // Operations an import parked because their causes haven't arrived
    // yet (peer -> the counter it waits for). A snapshot taken while any
    // wait would leave them out, and the relay would drop them from its log.
    let waiting: std::cell::RefCell<std::collections::HashMap<u64, i32>> = Default::default();
    let import = |b: &[u8]| -> Result<bool, String> {
        let p = open(&key, b)?;
        let before = doc.oplog_vv();
        let st = doc.import(&p).map_err(|e| e.to_string())?;
        let mut w = waiting.borrow_mut();
        for (peer, (_, end)) in st.pending.iter().flat_map(|r| r.iter()) {
            let e = w.entry(*peer).or_insert(0);
            *e = (*e).max(*end);
        }
        let vv = doc.oplog_vv();
        w.retain(|peer, end| vv.get(peer).copied().unwrap_or(0) < *end);
        Ok(vv != before)
    };
    // Host compaction: every `SNAPSHOT_EVERY` posted updates, a snapshot
    // goes up that covers the log through what this copy has integrated.
    let mut undo = cardmirror_core::collab_undo::CollabUndo::new(&doc);
    let mut posted_count = 0u64;
    let mut snapshot_due = false;
    let mut snapshot_failures = 0u32;
    loop {
        let mut remote_changed = false;
        match rx.recv_timeout(Duration::from_millis(100)) {
            // A spectator's copy never goes out (the relay refuses its
            // writes too; this is the first lock).
            Ok(ToWorker::Local(..) | ToWorker::Cursor(..) | ToWorker::Threads { .. } | ToWorker::Declare(..)) if spectator => {}
            Ok(ToWorker::Threads { base, now }) => {
                if cardmirror_core::collab::write_thread_changes(&doc, &base, &now) {
                    doc.commit();
                    let vv = doc.oplog_vv();
                    if vv != sent_vv {
                        if let Ok(b) = doc.export(ExportMode::updates(&sent_vv)) {
                            pending.push((seal(&key, &b), vv.clone()));
                        }
                        sent_vv = vv;
                    }
                }
                // Hand back the room's view (it may hold merged replies).
                let room_threads = cardmirror_core::collab::read_threads(&doc);
                threads_sent = room_threads.clone();
                send(FromWorker::Threads(room_threads));
            }
            Ok(ToWorker::Declare(value)) => {
                let k = format!("{}{}", cardmirror_core::round_mode::WHO_PREFIX, doc.peer_id());
                if doc.get_map("meta").insert(&k, value).is_ok() {
                    doc.commit();
                    let vv = doc.oplog_vv();
                    if vv != sent_vv {
                        if let Ok(b) = doc.export(ExportMode::updates(&sent_vv)) {
                            pending.push((seal(&key, &b), vv.clone()));
                        }
                        sent_vv = vv;
                    }
                }
            }
            Ok(ToWorker::FetchViewPass) => {
                let p = relay.fetch_view_pass(&room);
                rec.view_pass = p.clone();
                send(FromWorker::ViewPass(p));
            }
            Ok(ToWorker::Undo { redo, n }) => {
                use cardmirror_core::collab_undo::{skipped_message, Outcome, REDO_BLOCKED, UNDO_BLOCKED};
                let out = if redo { undo.redo(&doc) } else { undo.undo(&doc) };
                let notice = match out {
                    Outcome::Blocked => Some(if redo { REDO_BLOCKED.to_string() } else { UNDO_BLOCKED.to_string() }),
                    Outcome::Done { skipped } if skipped > 0 => Some(skipped_message(skipped)),
                    _ => None,
                };
                let vv = doc.oplog_vv();
                if vv != sent_vv {
                    if let Ok(b) = doc.export(ExportMode::updates(&sent_vv)) {
                        pending.push((seal(&key, &b), vv.clone()));
                    }
                    sent_vv = vv;
                    peers_dirty = true;
                }
                local_n = n;
                if let Some(pm) = read_doc(&doc) {
                    send(FromWorker::Undone { n, pm, notice });
                }
            }
            Ok(ToWorker::Local(n, pm)) => {
                local_n = n;
                if let Some(m) = undo.local_edit(&doc, &pm) {
                    send(FromWorker::Undone { n, pm: pm.clone(), notice: Some(m) });
                }
                let vv = doc.oplog_vv();
                if vv != sent_vv {
                    if let Ok(b) = doc.export(ExportMode::updates(&sent_vv)) {
                        pending.push((seal(&key, &b), vv.clone()));
                    }
                    sent_vv = vv;
                    peers_dirty = true;
                }
            }
            Ok(ToWorker::Cursor(anchor, head)) => {
                if ix_vv != doc.oplog_vv() {
                    ix = cardmirror_core::collab::BlockIndex::build(&doc);
                    ix_vv = doc.oplog_vv();
                }
                pres.set_cursor(&ix, anchor, head);
            }
            Ok(ToWorker::Lease(ranges)) => {
                if !spectator {
                    let _ = relay.post_presence(&room, &sid, &seal(&key, &lease_frame(&pres.me, &pres.name, &ranges, &pm_map(&doc))));
                }
            }
            Ok(ToWorker::Presence { show, name, hue, away }) => {
                (pres.hue, pres.away) = (hue, away);
                if !show && pres.show {
                    if let Some(f) = pres.farewell() {
                        let _ = relay.post_presence(&room, &sid, &seal(&key, &f));
                    }
                }
                pres.show = show;
                let name = name.trim();
                pres.name = if name.is_empty() { "Partner".into() } else { name.to_string() };
                if !show {
                    pres.last_value = None;
                    send(FromWorker::Peers(Vec::new()));
                    pres.peers_sent.clear();
                } else {
                    // Said at once, so partners see you in the room (and
                    // faintly while you work in another document).
                    pres.last_value = None;
                    let (a, h) = pres.at.unwrap_or_default();
                    pres.set_cursor(&ix, a, h);
                    peers_dirty = true;
                }
            }
            Ok(ToWorker::Leave { end_room, keep }) => {
                if let Some(f) = pres.farewell() {
                    let _ = relay.post_presence(&room, &sid, &seal(&key, &f));
                }
                // Flush what's queued, then go.
                for (b, vv) in std::mem::take(&mut pending) {
                    match relay.post_update(&room, &b) {
                        Ok(_) => posted_vv = vv,
                        Err(_) => break,
                    }
                }
                if end_room {
                    let _ = relay.delete_room(&room);
                }
                if keep && !end_room {
                    persist(&mut rec, seq, &posted_vv, &mut big);
                } else {
                    crate::sessions::delete(&room);
                }
                return;
            }
            Ok(ToWorker::Stream(e)) => match e {
                StreamEvent::Hello(w) => {
                    if let Some(n) = w {
                        send(FromWorker::Watchers(n));
                    }
                    live = true;
                    first_hello = true;
                    last_poll = Instant::now() - Duration::from_secs(60); // catch up now
                    pres.rebroadcast();
                }
                StreamEvent::Update(b) => match import(&b) {
                    Ok(c) => remote_changed |= c,
                    Err(e) => send(FromWorker::Error(e)),
                },
                StreamEvent::Presence(b) => {
                    if let Ok(f) = open(&key, &b) {
                        if let Some(ad) = parse_lease(&f, || pm_map(&doc)) {
                            if ad.peer != pres.me {
                                lease_ads.retain(|(a, _)| a.peer != ad.peer);
                                if !ad.ranges.is_empty() {
                                    lease_ads.push((ad, Instant::now()));
                                }
                                send(FromWorker::Leases(lease_ads.iter().map(|(a, _)| a.clone()).collect()));
                            }
                        } else if pres.show && pres.apply_remote(&f) {
                            peers_dirty = true;
                        }
                    }
                }
                StreamEvent::Down(e) => {
                    live = false;
                    first_hello = true;
                    send(FromWorker::Status(format!("reconnecting: {e}")));
                }
                StreamEvent::Watchers(n) => send(FromWorker::Watchers(n)),
                StreamEvent::Full(p) => {
                    crate::sessions::delete(&room);
                    send(FromWorker::Full(p));
                    return;
                }
                StreamEvent::Unsupported => {
                    live = false;
                    first_hello = true;
                }
                StreamEvent::Ended(e) => {
                    crate::sessions::delete(&room);
                    send(FromWorker::Ended(e));
                    return;
                }
            },
            // The app is closing: stay resumable.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                persist(&mut rec, seq, &posted_vv, &mut big);
                return;
            }
            Err(_) => {}
        }
        // Send queued ops (in order; a failure keeps the rest queued).
        while let Some((b, vv)) = pending.first() {
            match relay.post_update(&room, b) {
                Ok(s) => {
                    // Not `seq = s`: what came before it may not be imported yet.
                    let _ = s;
                    posted_vv = vv.clone();
                    pending.remove(0);
                    failures = 0;
                    posted_count += 1;
                    if host && posted_count % SNAPSHOT_EVERY == 0 {
                        snapshot_due = true;
                    }
                }
                Err(e) => {
                    failures += 1;
                    send(FromWorker::Status(format!("offline, {} change(s) waiting: {e}", pending.len())));
                    break;
                }
            }
        }
        // NEVER compact over operations that haven't integrated: the relay
        // truncates its log through `covers`, and a snapshot exported while
        // imports wait does not hold them.
        if snapshot_due && pending.is_empty() && waiting.borrow().is_empty() && seq > 0 {
            doc.commit();
            let covers = seq;
            let sealed = doc.export(ExportMode::Snapshot).map(|s| seal(&key, &s));
            match sealed.map_err(|e| e.to_string()).and_then(|s| relay.post_snapshot(&room, &s, covers)) {
                Ok(()) => {
                    snapshot_due = false;
                    snapshot_failures = 0;
                }
                // Best effort: the log just stays longer. Try again next time round.
                Err(_) => {
                    snapshot_failures += 1;
                    if snapshot_failures >= 5 {
                        snapshot_due = false;
                        snapshot_failures = 0;
                    }
                }
            }
        }
        // Catch-up fetch: on every hello, slowly behind a live stream, and
        // about once a second while the stream is down.
        let every = if live { POLL_LIVE } else { POLL_DOWN };
        let may_poll = first_hello || started.elapsed() >= Duration::from_secs(5);
        if may_poll && last_poll.elapsed() >= every && pending.is_empty() {
            last_poll = Instant::now();
            let fetched = {
                let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
                relay.get_updates(&room, seq)
            };
            match fetched {
                Ok((snap, ups, _, last)) => {
                    if let Some(s) = snap {
                        remote_changed |= import(&s).unwrap_or(false);
                    }
                    for (_, b) in ups {
                        match import(&b) {
                            Ok(c) => remote_changed |= c,
                            Err(e) => send(FromWorker::Error(e)),
                        }
                    }
                    seq = seq.max(last);
                    if failures > 0 {
                        failures = 0;
                    }
                    send(FromWorker::Status("connected".into()));
                }
                Err(e) if e.contains("ended") => {
                    crate::sessions::delete(&room);
                    send(FromWorker::Ended(e));
                    return;
                }
                Err(e) => send(FromWorker::Status(format!("reconnecting: {e}"))),
            }
        }
        if remote_changed {
            undo.remote_applied(&doc);
        }
        if remote_changed && doc.oplog_vv() != sent_vv {
            // Remote ops arrived: hand the merged document back.
            let before = std::mem::replace(&mut sent_vv, doc.oplog_vv());
            let by = sent_vv.iter().filter(|(p, n)| **p != doc.peer_id() && before.get(p).is_none_or(|b| b < n)).map(|(p, _)| p.to_string()).collect();
            let who = declarations(&doc);
            if who != who_sent {
                who_sent = who.clone();
                send(FromWorker::Who(who));
            }
            if let Some(pm) = read_doc(&doc) {
                send(FromWorker::Remote(local_n, pm, by));
            }
            let room_threads = cardmirror_core::collab::read_threads(&doc);
            if room_threads != threads_sent {
                threads_sent = room_threads.clone();
                send(FromWorker::Threads(room_threads));
            }
            peers_dirty = true;
        }
        // Keep the saved record current.
        let every = if big { Duration::from_secs(10) } else { Duration::from_millis(2500) };
        if last_save.elapsed() >= every {
            let state = (doc.oplog_vv(), posted_vv.clone(), seq);
            if saved_state.as_ref() != Some(&state) {
                persist(&mut rec, seq, &posted_vv, &mut big);
                saved_state = Some(state);
            }
            last_save = Instant::now();
        }
        // Presence is delivered over the stream: nobody sees it while ours
        // is down (the next hello re-announces).
        if live {
            if let Some(f) = pres.due_frame() {
                let _ = relay.post_presence(&room, &sid, &seal(&key, &f));
            }
        }
        // A partner whose ads stopped (crashed, left) stops showing.
        let before = lease_ads.len();
        lease_ads.retain(|(_, at)| at.elapsed() < Duration::from_secs(8));
        if lease_ads.len() != before {
            send(FromWorker::Leases(lease_ads.iter().map(|(a, _)| a.clone()).collect()));
        }
        // Partners' cursors: after changes, and every few seconds (expiry).
        if pres.show && (peers_dirty || last_peers.elapsed() >= Duration::from_secs(3)) {
            peers_dirty = false;
            last_peers = Instant::now();
            if ix_vv != doc.oplog_vv() {
                ix = cardmirror_core::collab::BlockIndex::build(&doc);
                ix_vv = doc.oplog_vv();
            }
            let peers = pres.peers(&doc, &ix);
            if peers != pres.peers_sent {
                pres.peers_sent = peers.clone();
                send(FromWorker::Peers(peers));
            }
        }
    }
}

struct StopOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_lease_ad_reads_the_same_in_both_editions() {
        let t = |ty: &str, s: &str| serde_json::json!({"type": ty, "content": [{"type": "text", "text": s}]});
        let pm = serde_json::json!({"type": "doc", "content": [t("pocket", "1AC"), {"type": "card", "content": [t("tag", "warming"), t("card_body", "is real")]}]});
        let map = || PmMap::build(&pm);
        let r = vec![(Pos::new(1, 0), Pos::new(2, 7), "AI".to_string())];
        let f = lease_frame("peer1", "Priya", &r, &map());
        let ad = parse_lease(&f, map).unwrap();
        assert_eq!((ad.peer.as_str(), ad.name.as_str(), ad.ranges), ("peer1", "Priya", r));
        // `<pocket>` 0..5, `<card>` 5, `<tag>` 6, its text 7..14, `<card_body>` 15, its text 16..23.
        let theirs = [vec![FRAME_LEASE], br#"{"peer":"p","name":"N","ranges":[{"from":7,"to":23,"label":"AI"},{"from":9,"to":9,"label":"AI"}]}"#.to_vec()].concat();
        assert_eq!(parse_lease(&theirs, map).unwrap().ranges, [(Pos::new(1, 0), Pos::new(2, 7), "AI".to_string())]);
    }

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
            if let Ok(FromWorker::Remote(_, pm, _)) = h.rx.recv_timeout(Duration::from_millis(200)) {
                return Some(pm);
            }
        }
        None
    }

    /// Needs a relay with spectators (view passes, `w` frames) and an
    /// editor cap of 2 (`MAX_STREAMS_PER_ROOM=2`); skipped otherwise.
    #[test]
    fn spectators_watch_without_editing() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        if std::env::var("CM_RELAY_SPECTATORS").is_err() {
            return;
        }
        let ctx = eframe::egui::Context::default();
        let next = |h: &Handle, want: &dyn Fn(&FromWorker) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if let Ok(m) = h.rx.recv_timeout(Duration::from_millis(200)) {
                    if want(&m) {
                        return Some(m);
                    }
                }
            }
            None
        };
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx.clone()).unwrap();
        let pass = host_h.view_pass.clone().flatten().expect("the relay minted a view pass");
        let link = host_h.view_link().unwrap();
        assert!(link.contains("join=cmview1."), "{link}");
        // A second editor fills the room (cap 2); a third is refused with a pass.
        let code = decode(&host_h.share_code).unwrap();
        let (g2, _, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let (g3, _, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        match next(&g3, &|m| matches!(m, FromWorker::Full(_))) {
            Some(FromWorker::Full(Some(p))) => assert_eq!(p, pass),
            _ => panic!("third editor should be told the room is full, with a view pass"),
        }
        // Watch instead: the view link joins read-only, past the cap.
        let vcode = decode(&link).unwrap();
        assert!(vcode.view);
        let (sp, pm, _) = join(Relay::new(&url, vcode.guest_pass.as_deref().unwrap()), &vcode, &token, "", ctx.clone()).unwrap();
        assert!(sp.spectator && sp.share_code.starts_with("cmview1."), "a spectator holds only the view code");
        assert_eq!(doc_from_pm_json(&pm).plain_text(), "Shared tag\nshared body");
        assert!(matches!(next(&host_h, &|m| matches!(m, FromWorker::Watchers(1))), Some(_)), "host counts one watcher");
        // The spectator sees edits live...
        let mut b = a.clone();
        b.insert_text(Pos::new(1, 0), "host says ", &Marks::default());
        host_h.tx.send(ToWorker::Local(1, pm_doc_json(&b))).unwrap();
        let got = next(&sp, &|m| matches!(m, FromWorker::Remote(..))).expect("spectator got the edit");
        let FromWorker::Remote(_, pm, _) = got else { unreachable!() };
        assert_eq!(doc_from_pm_json(&pm).paras[1].text(), "host says shared body");
        // ...but nothing it does goes out.
        let mut c = doc_from_pm_json(&pm);
        c.insert_text(Pos::new(0, 0), "SPECTATOR ", &Marks::default());
        sp.tx.send(ToWorker::Local(1, pm_doc_json(&c))).unwrap();
        sp.tx.send(ToWorker::Cursor(Pos::new(0, 1), Pos::new(0, 1))).unwrap();
        assert!(next(&host_h, &|m| matches!(m, FromWorker::Remote(..)) || matches!(m, FromWorker::Peers(p) if p.len() > 1)).is_none(), "no edit or cursor from the spectator");
        // Stop watching: the count drops.
        sp.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        assert!(matches!(next(&host_h, &|m| matches!(m, FromWorker::Watchers(0))), Some(_)), "watcher count back to 0");
        g2.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }

    #[test]
    fn comment_threads_sync_between_peers() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let c = |id: &str, parent: Option<&str>, date: &str, text: &str| cardmirror_core::Comment { id: id.into(), author: "A".into(), initials: "A".into(), date: date.into(), text: text.into(), kind: "human".into(), parent_id: parent.map(Into::into), resolved: false };
        let t1 = Thread { id: "0".into(), comments: vec![c("0", None, "2026-12-01T10:00:00Z", "Is this card current?")] };
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), std::slice::from_ref(&t1), 0, "", ctx.clone()).unwrap();
        let code = decode(&host_h.share_code).unwrap();
        let (guest_h, _, threads) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        assert_eq!(threads, vec![t1.clone()], "the joiner gets the thread's content, not just its marks");
        let threads_from = |h: &Handle, want: &dyn Fn(&[Thread]) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if let Ok(FromWorker::Threads(t)) = h.rx.recv_timeout(Duration::from_millis(200)) {
                    if want(&t) {
                        return Some(t);
                    }
                }
            }
            None
        };
        let mut replied = t1.clone();
        replied.comments.push(c("1", Some("0"), "2026-12-01T10:05:00Z", "Yes, 2026."));
        guest_h.tx.send(ToWorker::Threads { base: vec![t1.clone()], now: vec![replied.clone()] }).unwrap();
        let got = threads_from(&host_h, &|t| t.first().is_some_and(|x| x.comments.len() == 2)).expect("host got the reply");
        assert_eq!(got, vec![replied.clone()]);
        host_h.tx.send(ToWorker::Threads { base: got, now: vec![] }).unwrap();
        threads_from(&guest_h, &|t| t.is_empty()).expect("guest saw the thread deleted");
        guest_h.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }

    #[test]
    fn a_guest_says_who_they_are_and_their_edits_carry_it() {
        use cardmirror_core::round_mode::{decode_declaration, describe_change, encode_declaration};
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx.clone()).unwrap();
        let code = decode(&host_h.share_code).unwrap();
        let (guest_h, pm, _) = join(Relay::new(&url, &token), &code, &token, "", ctx).unwrap();
        guest_h.tx.send(ToWorker::Declare(encode_declaration("rid1", "Guest"))).unwrap();
        let mut ed = doc_from_pm_json(&pm);
        ed.insert_text(Pos::new(1, 0), "their ", &Marks::default());
        guest_h.tx.send(ToWorker::Local(1, pm_doc_json(&ed))).unwrap();
        let (mut who, mut by, mut doc) = (Vec::new(), Vec::new(), None);
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end && (who.is_empty() || doc.is_none()) {
            match host_h.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(FromWorker::Who(w)) => who = w,
                Ok(FromWorker::Remote(_, pm, b)) => {
                    by.extend(b);
                    let d = doc_from_pm_json(&pm);
                    if d.paras[1].text().starts_with("their") {
                        doc = Some(d);
                    }
                }
                _ => {}
            }
        }
        assert_eq!((who[0].0.as_str(), decode_declaration(&who[0].1)), (guest_h.me.0.as_str(), ("rid1".to_string(), "Guest".to_string())));
        assert!(!by.is_empty() && by.iter().all(|p| *p == guest_h.me.0), "{by:?}");
        assert_eq!(describe_change(&a, &doc.unwrap()).ins_text.trim(), "their");
        host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }

    #[test]
    fn a_kept_session_resumes_and_sends_offline_edits() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "My file", ctx.clone()).unwrap();
        let room = host_h.room.clone();
        // Keep: the record stays.
        host_h.tx.send(ToWorker::Leave { end_room: false, keep: true }).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        let rec = crate::sessions::list().into_iter().find(|r| r.room == room).expect("a saved record");
        assert!(rec.host && rec.title == "My file");
        // An edit made offline: in the saved copy, never sent.
        let d = LoroDoc::new();
        config_text_style(&d);
        d.import(&crate::sessions::snapshot(&room).unwrap()).unwrap();
        let mut ed = doc_from_pm_json(&read_doc(&d).unwrap());
        ed.insert_text(Pos::new(1, 0), "offline ", &Marks::default());
        update_doc(&d, &pm_doc_json(&ed));
        crate::sessions::save(&rec, &d.export(ExportMode::Snapshot).unwrap()).unwrap();
        // Rejoin: the offline edit goes out, and a guest gets it.
        let (h2, pm, _) = resume(Relay::new(&url, &token), &rec, ctx.clone()).unwrap();
        assert_eq!(doc_from_pm_json(&pm).paras[1].text(), "offline shared body");
        std::thread::sleep(Duration::from_millis(1500));
        let code = decode(&h2.share_code).unwrap();
        let (guest_h, pm, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        assert_eq!(doc_from_pm_json(&pm).paras[1].text(), "offline shared body", "the offline edit reached the relay");
        // Leaving for good deletes the record.
        guest_h.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        h2.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(crate::sessions::list().iter().all(|r| r.room != room), "record gone after End");
    }

    #[test]
    fn cursors_travel_between_peers() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx.clone()).unwrap();
        let code = decode(&host_h.share_code).unwrap();
        let (guest_h, _, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        host_h.tx.send(ToWorker::Presence { show: true, name: "Host".into(), hue: Some(210), away: false }).unwrap();
        guest_h.tx.send(ToWorker::Presence { show: true, name: "Guest".into(), hue: None, away: false }).unwrap();
        std::thread::sleep(Duration::from_millis(1500)); // both streams up
        // The guest selects "body"; the host sees it, named and colored.
        guest_h.tx.send(ToWorker::Cursor(Pos::new(1, 7), Pos::new(1, 11))).unwrap();
        let wait_peers = |h: &Handle, want: &dyn Fn(&[Peer]) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if let Ok(FromWorker::Peers(p)) = h.rx.recv_timeout(Duration::from_millis(200)) {
                    if want(&p) {
                        return Some(p);
                    }
                }
            }
            None
        };
        // It stood at the top when it joined.
        let p = wait_peers(&host_h, &|p| p.iter().any(|q| q.head.is_some_and(|h| h != Pos::new(0, 0)))).expect("host sees the guest's cursor");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Guest");
        assert_eq!((p[0].anchor, p[0].head), (Some(Pos::new(1, 7)), Some(Pos::new(1, 11))));
        assert_eq!(p[0].hue, cardmirror_core::usercolor::peer_hue(&guest_h.me.0));
        // Leaving says goodbye: the host's list empties well before expiry.
        guest_h.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        wait_peers(&host_h, &|p| p.is_empty()).expect("guest's cursor gone after farewell");
        host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }

    /// The host compacts the room's log: after SNAPSHOT_EVERY posted updates and
    /// a catch-up poll, the relay holds a snapshot, and a late joiner still
    /// gets the whole document from it.
    #[test]
    fn the_host_compacts_the_log_and_a_late_joiner_still_gets_everything() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let mut a = Doc::new(vec![Para::text_para(Kind::Tag, "Tag"), Para::text_para(Kind::Normal, "")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx.clone()).unwrap();
        let code = decode(&host_h.share_code).unwrap();
        for i in 1..=(SNAPSHOT_EVERY + 5) {
            a.insert_text(Pos::new(1, 0), "x", &Marks::default());
            host_h.tx.send(ToWorker::Local(i, pm_doc_json(&a))).unwrap();
            std::thread::sleep(Duration::from_millis(60));
        }
        let relay = Relay::new(&url, &token);
        let end = Instant::now() + Duration::from_secs(60);
        let mut compacted = false;
        while Instant::now() < end {
            if let Ok((Some(_), _, _, _)) = relay.get_updates(&code.room, 0) {
                compacted = true;
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        assert!(compacted, "the relay never received a snapshot");
        let (guest_h, pm, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
        let b = doc_from_pm_json(&pm);
        assert_eq!(b.paras[1].text().len() as u64, SNAPSHOT_EVERY + 5);
        host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        guest_h.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
        std::thread::sleep(Duration::from_millis(500));
    }

    #[test]
    fn host_and_guest_exchange_edits() {
        let (Ok(url), Ok(token)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_RELAY_TOKEN")) else { return };
        let ctx = eframe::egui::Context::default();
        let mut a = Doc::new(vec![Para::text_para(Kind::Tag, "Shared tag"), Para::text_para(Kind::Normal, "shared body")]);
        let host_h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx.clone()).unwrap();
        std::fs::write(std::env::var("CM_SHARE_OUT").unwrap_or("/dev/null".into()), &host_h.share_code).ok();
        let code = decode(&host_h.share_code).unwrap();
        let (guest_h, pm, _) = join(Relay::new(&url, &token), &code, &token, "", ctx.clone()).unwrap();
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
            host_h.tx.send(ToWorker::Leave { end_room: true, keep: false }).unwrap();
        }
        guest_h.tx.send(ToWorker::Leave { end_room: false, keep: false }).unwrap();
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
        let h = host(Relay::new(&url, &token), pm_doc_json(&a), &[], 0, "", ctx).unwrap();
        std::fs::write(std::env::var("CM_SHARE_OUT").unwrap(), &h.share_code).unwrap();
        let end = Instant::now() + Duration::from_secs(90);
        while Instant::now() < end {
            if let Ok(FromWorker::Remote(_, pm, _)) = h.rx.recv_timeout(Duration::from_millis(300)) {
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
