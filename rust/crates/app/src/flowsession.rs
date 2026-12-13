//! A flow shared over the relay (`flow-session.ts`). The room stores and
//! forwards encrypted blobs; what goes in them is flow operations
//! (`cardmirror_core::flowdoc::ops`), in the Electron app's own format.
//!
//! [`Session`] lives with the flow and holds what everyone agrees it is; a
//! worker thread does the network: it sends this machine's operations (and
//! keeps them while offline), and delivers everyone else's.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cardmirror_core::flowdoc::ops::{accept_ops, apply_ops, decode_code, diff_docs, encode_code, Clock, Op, Stamps};
use cardmirror_core::flowdoc::FlowDoc;
use eframe::egui;
use serde_json::{json, Value};

use crate::collab::{open, seal, stream_thread, Relay, StreamEvent};

const PRESENCE_GAP: Duration = Duration::from_millis(200);
const PRESENCE_BEAT: Duration = Duration::from_secs(12);
const PRESENCE_TTL: Duration = Duration::from_secs(40);
const RETRY: Duration = Duration::from_secs(2);
const OPS_PER_BLOB: usize = 800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Live,
    Offline,
    Ended,
    Full,
}

/// Someone flowing with you, and the cell they are in.
#[derive(Clone, Debug)]
pub struct FlowPeer {
    pub hue: u32,
    pub sheet: String,
    pub row: usize,
    pub col: usize,
    at: Instant,
}

enum Msg {
    Ops(Vec<Op>),
    Cursor(String, usize, usize),
    Stream(StreamEvent),
    Stop,
    /// Close the room for everyone.
    Close,
}

enum Net {
    /// The room exists (its code), for the person who shared the flow.
    Hosted(String),
    /// Everything done in the room so far, for someone joining it.
    Joined(Vec<Op>),
    Failed(String),
    Ops(Vec<Op>),
    Status(Status),
    Peer(String, Option<(String, usize, usize)>),
    CloseFailed,
}

/// What [`Session::poll`] tells the dock.
pub enum Event {
    Hosted,
    Joined(FlowDoc),
    Failed(String),
    /// Other people changed the flow: apply these to it.
    Remote(Vec<Op>),
    Status(Status),
    CloseFailed,
}

pub struct Session {
    pub code: String,
    pub host: bool,
    pub status: Status,
    peers: std::collections::HashMap<String, FlowPeer>,
    base: FlowDoc,
    stamps: Stamps,
    clock: Clock,
    tx: Sender<Msg>,
    rx: Receiver<Net>,
    stop: Arc<AtomicBool>,
    cursor: Option<(String, usize, usize)>,
}

fn new_peer_id() -> String {
    let mut b = [0u8; 8];
    rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut b);
    format!("f{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

impl Session {
    fn start(relay: Relay, host: Option<&FlowDoc>, code: &str, ctx: &egui::Context) -> Option<Session> {
        let room = if host.is_some() { None } else { Some(decode_code(code)?) };
        let id = new_peer_id();
        let mut s = {
            let (tx, net_rx) = channel();
            let (net_tx, rx) = channel();
            let stop = Arc::new(AtomicBool::new(false));
            let worker = Worker { relay, id: id.clone(), tx: net_tx, self_tx: tx.clone(), stop: stop.clone(), ctx: ctx.clone() };
            std::thread::Builder::new().name("flow-session".into()).spawn(move || worker.run(room, net_rx)).ok()?;
            Session { code: code.to_string(), host: host.is_some(), status: Status::Connecting, peers: Default::default(), base: FlowDoc::empty(), stamps: Stamps::new(), clock: Clock { id, c: 0 }, tx, rx, stop, cursor: None }
        };
        if let Some(doc) = host {
            s.local_changed(doc);
        }
        Some(s)
    }

    /// A new room holding `doc`.
    pub fn host(relay: Relay, doc: &FlowDoc, ctx: &egui::Context) -> Option<Session> {
        Self::start(relay, Some(doc), "", ctx)
    }

    /// The flow in someone's room. None when it isn't a flow share code.
    pub fn join(relay: Relay, code: &str, ctx: &egui::Context) -> Option<Session> {
        Self::start(relay, None, code.trim(), ctx)
    }

    /// The flow changed here: send what did.
    pub fn local_changed(&mut self, doc: &FlowDoc) {
        let ops = diff_docs(&self.base, doc, &mut self.clock);
        if ops.is_empty() {
            return;
        }
        let won = accept_ops(&mut self.stamps, &mut self.clock, ops.clone());
        apply_ops(&mut self.base, &won);
        let _ = self.tx.send(Msg::Ops(ops));
    }

    /// Where this person is.
    pub fn set_cursor(&mut self, sheet: &str, row: usize, col: usize) {
        let c = Some((sheet.to_string(), row, col));
        if self.cursor != c {
            self.cursor = c;
            let _ = self.tx.send(Msg::Cursor(sheet.to_string(), row, col));
        }
    }

    pub fn peers(&self) -> impl Iterator<Item = &FlowPeer> {
        self.peers.values()
    }

    /// What happened since the last look. `doc`: the flow as it is here, so
    /// edits made just now are stamped before what arrives (they're later).
    pub fn poll(&mut self, doc: Option<&FlowDoc>) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(n) = self.rx.try_recv() {
            match n {
                Net::Hosted(code) => {
                    self.code = code;
                    out.push(Event::Hosted);
                }
                Net::Joined(ops) => {
                    let won = accept_ops(&mut self.stamps, &mut self.clock, ops);
                    apply_ops(&mut self.base, &won);
                    out.push(if self.base.sheets.is_empty() { Event::Failed("that flow has nothing in it".into()) } else { Event::Joined(self.base.clone()) });
                }
                Net::Failed(m) => out.push(Event::Failed(m)),
                Net::Ops(ops) => {
                    if let Some(d) = doc {
                        self.local_changed(d);
                    }
                    let won = accept_ops(&mut self.stamps, &mut self.clock, ops);
                    if !won.is_empty() {
                        apply_ops(&mut self.base, &won);
                        out.push(Event::Remote(won));
                    }
                }
                Net::Status(s) => {
                    self.status = s;
                    out.push(Event::Status(s));
                }
                Net::Peer(id, at) => match at {
                    Some((sheet, row, col)) => {
                        let hue = cardmirror_core::usercolor::peer_hue(&id);
                        self.peers.insert(id, FlowPeer { hue, sheet, row, col, at: Instant::now() });
                    }
                    None => {
                        self.peers.remove(&id);
                    }
                },
                Net::CloseFailed => out.push(Event::CloseFailed),
            }
        }
        self.peers.retain(|_, p| p.at.elapsed() < PRESENCE_TTL);
        out
    }

    /// The flow as everyone agrees it is.
    pub fn snapshot(&self) -> &FlowDoc {
        &self.base
    }

    /// End the room for everyone; [`Event::CloseFailed`] if it can't.
    pub fn close(&self) {
        let _ = self.tx.send(Msg::Close);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Worker {
    relay: Relay,
    id: String,
    tx: Sender<Net>,
    self_tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Worker {
    fn tell(&self, n: Net) {
        let _ = self.tx.send(n);
        self.ctx.request_repaint();
    }

    fn post(&self, room: &str, key: &[u8; 32], ops: &[Op]) -> Result<(), String> {
        let body = json!({ "v": 1, "from": self.id, "ops": ops }).to_string();
        self.relay.post_update(room, &seal(key, body.as_bytes())).map(|_| ())
    }

    /// The operations in a blob someone else sent.
    fn read(&self, key: &[u8; 32], blob: &[u8]) -> Vec<Op> {
        let Some(v) = open(key, blob).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
        if v["from"] == self.id.as_str() {
            return Vec::new();
        }
        v["ops"].as_array().into_iter().flatten().filter_map(Op::from_json).collect()
    }

    fn fetch(&self, room: &str, key: &[u8; 32], seq: &mut u64) -> Result<Vec<Op>, String> {
        let mut out = Vec::new();
        loop {
            let (_, updates, more, last) = self.relay.get_updates(room, *seq)?;
            for (n, blob) in updates {
                out.extend(self.read(key, &blob));
                *seq = (*seq).max(n);
            }
            *seq = (*seq).max(last);
            if !more {
                return Ok(out);
            }
        }
    }

    fn run(self, joining: Option<(String, [u8; 32])>, rx: Receiver<Msg>) {
        let mut outbox: VecDeque<Op> = VecDeque::new();
        let mut seq = 0;
        let (room, key) = match joining {
            Some((room, key)) => match self.fetch(&room, &key, &mut seq) {
                Ok(ops) => {
                    self.tell(Net::Joined(ops));
                    (room, key)
                }
                Err(m) => return self.tell(Net::Failed(m)),
            },
            None => {
                let mut key = [0u8; 32];
                rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut key);
                // The flow as it was when it was shared is already queued.
                let Ok(Msg::Ops(ops)) = rx.recv() else { return };
                let made = self.relay.create_room().and_then(|(room, _, _)| {
                    ops.chunks(OPS_PER_BLOB).try_for_each(|c| self.post(&room, &key, c))?;
                    Ok(room)
                });
                match made {
                    Ok(room) => {
                        self.tell(Net::Hosted(encode_code(&room, &key)));
                        (room, key)
                    }
                    Err(m) => return self.tell(Net::Failed(m)),
                }
            }
        };
        {
            let (relay, room, sid, tx, stop) = (self.relay.clone(), room.clone(), self.id.clone(), self.self_tx.clone(), self.stop.clone());
            let gate = Arc::new(Mutex::new(()));
            let _ = std::thread::Builder::new().name("flow-stream".into()).spawn(move || stream_thread(relay, room, sid, move |e| tx.send(Msg::Stream(e)).is_ok(), stop, gate));
        }
        let mut cursor: Option<(String, usize, usize)> = None;
        // When to send where we are, and when to try a failed send again.
        let (mut presence_at, mut send_at) = (None::<Instant>, None::<Instant>);
        let mut last_presence = Instant::now() - PRESENCE_BEAT;
        let mut connected = false;
        let mut polling = false;
        let ended = |m: &str| m.contains("ended");
        loop {
            let now = Instant::now();
            let wake = [presence_at, send_at, (connected || polling).then_some(last_presence + if polling { Duration::from_secs(3) } else { PRESENCE_BEAT })].into_iter().flatten().min();
            let msg = match rx.recv_timeout(wake.map_or(Duration::from_secs(3600), |w| w.saturating_duration_since(now))) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match msg {
                Some(Msg::Stop) => return,
                Some(Msg::Close) => {
                    if let Err(m) = self.relay.delete_room(&room) {
                        if !ended(&m) {
                            self.tell(Net::CloseFailed);
                        }
                    }
                    return;
                }
                Some(Msg::Ops(ops)) => {
                    outbox.extend(ops);
                    send_at.get_or_insert(Instant::now());
                }
                Some(Msg::Cursor(s, r, c)) => {
                    cursor = Some((s, r, c));
                    presence_at.get_or_insert(now.max(last_presence + PRESENCE_GAP));
                }
                Some(Msg::Stream(e)) => match e {
                    StreamEvent::Hello(_) => {
                        connected = true;
                        self.tell(Net::Status(Status::Live));
                        match self.fetch(&room, &key, &mut seq) {
                            Ok(ops) if !ops.is_empty() => self.tell(Net::Ops(ops)),
                            Ok(_) => {}
                            Err(m) if ended(&m) => return self.tell(Net::Status(Status::Ended)),
                            Err(_) => self.tell(Net::Status(Status::Offline)),
                        }
                        send_at = (!outbox.is_empty()).then(Instant::now);
                        presence_at = Some(Instant::now());
                    }
                    // The sequence isn't moved on here: the next connect asks
                    // for these again, and they change nothing.
                    StreamEvent::Update(b) => {
                        let ops = self.read(&key, &b);
                        if !ops.is_empty() {
                            self.tell(Net::Ops(ops));
                        }
                    }
                    StreamEvent::Presence(b) => {
                        let Some(v) = open(&key, &b).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
                        let (Some(from), Some(sheet)) = (v["from"].as_str(), v["sheetId"].as_str()) else { continue };
                        if from != self.id {
                            let n = |k: &str| v[k].as_u64().unwrap_or(0) as usize;
                            self.tell(Net::Peer(from.to_string(), Some((sheet.to_string(), n("row"), n("col")))));
                        }
                    }
                    StreamEvent::Down(_) => {
                        connected = false;
                        self.tell(Net::Status(Status::Offline));
                    }
                    StreamEvent::Unsupported => {
                        polling = true;
                        last_presence = Instant::now();
                        self.tell(Net::Status(Status::Live));
                    }
                    StreamEvent::Ended(_) => return self.tell(Net::Status(Status::Ended)),
                    StreamEvent::Full(_) => return self.tell(Net::Status(Status::Full)),
                    StreamEvent::Watchers(_) => {}
                },
                None => {}
            }
            let now = Instant::now();
            if polling && now >= last_presence + Duration::from_secs(3) {
                last_presence = now;
                match self.fetch(&room, &key, &mut seq) {
                    Ok(ops) if !ops.is_empty() => self.tell(Net::Ops(ops)),
                    Err(m) if ended(&m) => return self.tell(Net::Status(Status::Ended)),
                    _ => {}
                }
            }
            if send_at.is_some_and(|t| now >= t) {
                send_at = None;
                // Take in whatever else was typed meanwhile, to send together.
                while !outbox.is_empty() {
                    let n = outbox.len().min(OPS_PER_BLOB);
                    let batch: Vec<Op> = outbox.iter().take(n).cloned().collect();
                    match self.post(&room, &key, &batch) {
                        Ok(()) => drop(outbox.drain(..n)),
                        Err(m) if ended(&m) => return self.tell(Net::Status(Status::Ended)),
                        Err(_) => {
                            self.tell(Net::Status(Status::Offline));
                            send_at = Some(Instant::now() + RETRY);
                            break;
                        }
                    }
                }
                if outbox.is_empty() && (connected || polling) {
                    self.tell(Net::Status(Status::Live));
                }
            }
            let beat = connected && now >= last_presence + PRESENCE_BEAT;
            if beat || presence_at.is_some_and(|t| now >= t) {
                presence_at = None;
                if !polling {
                    last_presence = now;
                }
                if let (Some((s, r, c)), true) = (&cursor, connected) {
                    let body = json!({ "from": self.id, "sheetId": s, "row": r, "col": c }).to_string();
                    let _ = self.relay.post_presence(&room, &self.id, &seal(&key, body.as_bytes()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flow shared with the Electron app's own code. Skipped unless
    /// `CM_FLOW_PEER` names a script that plays the other side (it gets the
    /// relay's URL and the share code): see DETAILED_CHANGELOG.md.
    #[test]
    fn shares_a_flow_with_the_electron_app() {
        let (Ok(relay), Ok(peer)) = (std::env::var("CM_RELAY_URL"), std::env::var("CM_FLOW_PEER")) else { return };
        let ctx = egui::Context::default();
        let mut doc = FlowDoc::new(false);
        doc.sheets[0].set_text(0, 0, "from rust");
        let mut s = Session::host(Relay::new(&relay, "testtoken"), &doc, &ctx).unwrap();
        let mut child = None;
        let start = Instant::now();
        let mut joined = None;
        while start.elapsed() < Duration::from_secs(25) {
            for e in s.poll(Some(&doc)) {
                match e {
                    Event::Hosted => {
                        let mut words = peer.split_whitespace();
                        child = Some(std::process::Command::new(words.next().unwrap()).args(words).args([&relay, &s.code]).spawn().unwrap());
                        joined = Session::join(Relay::new(&relay, "testtoken"), &s.code, &ctx);
                    }
                    Event::Remote(won) => apply_ops(&mut doc, &won),
                    Event::Failed(m) => panic!("{m}"),
                    _ => {}
                }
            }
            // The script writes a cell; answer it once.
            if doc.sheets[0].cell(1, 0).is_some() && doc.sheets[0].cell(2, 0).is_none() {
                assert_eq!(doc.sheets[0].cell(1, 0).unwrap().text, "from electron");
                doc.sheets[0].set_text(2, 0, "rust answers");
                s.local_changed(&doc);
                s.set_cursor(&doc.sheets[0].id, 2, 0);
            }
            // It says it saw the answer, and where it is.
            if doc.sheets[0].cell(3, 0).is_some_and(|c| c.text == "seen rust answers") && s.peers().any(|p| p.row == 3) {
                let mut j = joined.take().unwrap();
                std::thread::sleep(Duration::from_millis(300));
                let mut third = None;
                for e in j.poll(None) {
                    match e {
                        Event::Joined(d) => third = Some(d),
                        Event::Remote(won) => apply_ops(third.as_mut().unwrap(), &won),
                        _ => {}
                    }
                }
                assert_eq!(third.unwrap().sheets, doc.sheets, "a second Rust app has the same flow");
                s.close();
                assert!(child.unwrap().wait().unwrap().success());
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("no answer: {:?}", doc.sheets[0].cells);
    }
}
