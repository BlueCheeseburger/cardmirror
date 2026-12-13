//! One timer for several people (`collab/shared-timer.ts`): a small relay
//! room of its own that keeps everyone's clock in step. Each press posts the
//! timer's shared fields; everyone applies every post in the relay's order,
//! so the last press made is the one all end up with. While offline the
//! newest press waits and is sent on reconnecting.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cardmirror_core::timer::Timer;
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collab::{open, seal, stream_thread, Relay, StreamEvent};

pub const INVITE_TYPE: &str = "timer-invite";
/// The first Electron build that understands an invite.
pub const INVITE_MIN_VERSION: &str = "1.18.2-bcb.4";

/// The shared timer this app is in; kept in the settings, so a restart
/// reconnects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// `cmshare1.<room>.<key>`.
    pub code: String,
    pub guest_pass: Option<String>,
    /// Started here (and so can be ended for everyone).
    pub host: bool,
    pub host_name: String,
}

/// An invite found in the inbox (`parseTimerInvite`).
pub struct Invite {
    pub code: String,
    pub guest_pass: Option<String>,
    pub from: String,
}

pub fn parse_invite(item_type: &str, v: &Value) -> Option<Invite> {
    let code = v["code"].as_str().filter(|c| item_type == INVITE_TYPE && c.starts_with("cmshare1."))?;
    Some(Invite { code: code.into(), guest_pass: v["guestPass"].as_str().filter(|p| !p.is_empty()).map(str::to_string), from: v["from"].as_str().unwrap_or("").into() })
}

pub enum Event {
    /// The room exists: this is the link to keep and invite with.
    Hosted(Link),
    Joined,
    /// (why, the room is gone for good)
    Failed(String, bool),
    State(Value, i64),
    Said(String),
    Online(bool),
    Ended,
    Full,
}

enum Msg {
    State(Value),
    Stream(StreamEvent),
    /// Say goodbye (and, with true, end it for everyone).
    Leave(bool),
}

pub struct Session {
    pub online: bool,
    tx: Sender<Msg>,
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    /// The timer as last sent or received.
    last: Timer,
}

fn random_id() -> String {
    let mut b = [0u8; 8];
    rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// This install's id, so a restart knows its own earlier posts.
pub fn machine_id() -> String {
    format!("m{}", random_id())
}

pub struct Who {
    pub machine: String,
    pub name: String,
}

impl Session {
    /// Share `timer` in a new room.
    pub fn host(relay: Relay, who: Who, timer: &Timer, ctx: &egui::Context) -> Option<Session> {
        Self::start(relay, who, None, false, timer, ctx)
    }

    /// Connect to a room. `hello`: tell the others (joining, not reconnecting).
    pub fn join(relay: Relay, who: Who, link: &Link, hello: bool, timer: &Timer, ctx: &egui::Context) -> Option<Session> {
        let code = crate::collab::decode(&link.code)?;
        Self::start(relay, who, Some((code.room, code.key)), hello, timer, ctx)
    }

    fn start(relay: Relay, who: Who, room: Option<(String, [u8; 32])>, hello: bool, timer: &Timer, ctx: &egui::Context) -> Option<Session> {
        let (tx, net_rx) = channel();
        let (net_tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let w = Worker { relay, who, tx: net_tx, self_tx: tx.clone(), stop: stop.clone(), ctx: ctx.clone(), latest: None };
        let first = timer.shared_json();
        std::thread::Builder::new().name("shared-timer".into()).spawn(move || w.run(room, hello, first, net_rx)).ok()?;
        Some(Session { online: false, tx, rx, stop, last: timer.clone() })
    }

    /// Send a press made here, if one was.
    pub fn local(&mut self, timer: &Timer) {
        if timer.shared_changed(&self.last) {
            let _ = self.tx.send(Msg::State(timer.shared_json()));
        }
        self.last = timer.clone();
    }

    pub fn poll(&mut self, timer: &mut Timer, now: i64) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::State(v, at) => {
                    timer.apply_shared(&v, at, now);
                    self.last = timer.clone();
                }
                Event::Online(on) => self.online = on,
                e => out.push(e),
            }
        }
        out
    }

    pub fn leave(&self, end: bool) {
        let _ = self.tx.send(Msg::Leave(end));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Worker {
    relay: Relay,
    who: Who,
    tx: Sender<Event>,
    self_tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    ctx: egui::Context,
    /// The newest state sent from here.
    latest: Option<String>,
}

impl Worker {
    fn tell(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }

    fn message(&self, kind: &str, state: Option<&Value>) -> (String, Value) {
        let id = random_id();
        let mut m = json!({ "v": 1, "t": kind, "id": id, "from": self.who.machine, "name": self.who.name, "sentAt": crate::reading::now_ms() });
        if let Some(s) = state {
            m["s"] = s.clone();
        }
        (id, m)
    }

    fn post(&self, room: &str, key: &[u8; 32], m: &Value) -> Result<(), String> {
        self.relay.post_update(room, &seal(key, m.to_string().as_bytes())).map(|_| ())
    }

    fn receive(&self, key: &[u8; 32], blob: &[u8], live: bool) {
        let Some(m) = open(key, blob).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|m| m["v"] == 1) else { return };
        let mine = m["from"] == self.who.machine.as_str();
        match m["t"].as_str() {
            Some("state") if m["s"].is_object() => {
                // A live echo of an older press of ours: a newer one is on its way.
                if live && mine && m["id"].as_str() != self.latest.as_deref() {
                    return;
                }
                self.tell(Event::State(m["s"].clone(), m["sentAt"].as_f64().unwrap_or(0.0) as i64));
            }
            Some(t @ ("hello" | "bye")) if live && !mine => {
                let name = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Your partner");
                self.tell(Event::Said(format!("{name} {} the shared timer", if t == "hello" { "joined" } else { "left" })));
            }
            _ => {}
        }
    }

    fn catch_up(&self, room: &str, key: &[u8; 32], seq: &mut u64) -> Result<(), String> {
        loop {
            let (_, updates, more, last) = self.relay.get_updates(room, *seq)?;
            for (n, blob) in updates {
                if n > *seq {
                    self.receive(key, &blob, false);
                    *seq = n;
                }
            }
            *seq = (*seq).max(last);
            if !more {
                return Ok(());
            }
        }
    }

    fn run(mut self, joining: Option<(String, [u8; 32])>, hello: bool, first: Value, rx: Receiver<Msg>) {
        let gone = |m: &str| m.contains("ended") || m.contains("404") || m.contains("410");
        let mut seq = 0;
        let mut waiting: Option<Value> = None;
        let (room, key) = match joining {
            Some((room, key)) => {
                // A reconnect keeps trying; joining says what went wrong.
                loop {
                    match self.catch_up(&room, &key, &mut seq) {
                        Ok(()) => break,
                        Err(m) if hello || gone(&m) => return self.tell(Event::Failed(m.clone(), gone(&m))),
                        Err(_) => {}
                    }
                    let until = Instant::now() + Duration::from_secs(10);
                    while Instant::now() < until {
                        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                            Ok(Msg::State(s)) => waiting = Some(s),
                            Ok(Msg::Leave(_)) | Err(RecvTimeoutError::Disconnected) => return,
                            _ => {}
                        }
                    }
                }
                if hello {
                    let _ = self.post(&room, &key, &self.message("hello", None).1);
                }
                self.tell(Event::Joined);
                (room, key)
            }
            None => {
                let mut key = [0u8; 32];
                rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut key);
                let (id, m) = self.message("state", Some(&first));
                self.latest = Some(id);
                match self.relay.create_room().and_then(|(room, guest, _)| self.post(&room, &key, &m).map(|_| (room, guest))) {
                    Ok((room, guest_pass)) => {
                        self.tell(Event::Hosted(Link { code: crate::collab::encode_share_code(&room, &key), guest_pass, host: true, host_name: self.who.name.clone() }));
                        (room, key)
                    }
                    Err(m) => return self.tell(Event::Failed(m, false)),
                }
            }
        };
        {
            let (relay, room, sid, tx, stop) = (self.relay.clone(), room.clone(), random_id(), self.self_tx.clone(), self.stop.clone());
            let gate = Arc::new(Mutex::new(()));
            let _ = std::thread::Builder::new().name("shared-timer-stream".into()).spawn(move || stream_thread(relay, room, sid, move |e| tx.send(Msg::Stream(e)).is_ok(), stop, gate));
        }
        let mut polling = false;
        loop {
            let wait = if waiting.is_some() || polling { Duration::from_secs(2) } else { Duration::from_secs(3600) };
            match rx.recv_timeout(wait) {
                Ok(Msg::State(s)) => waiting = Some(s),
                Ok(Msg::Leave(end)) => {
                    let _ = self.post(&room, &key, &self.message(if end { "end" } else { "bye" }, None).1);
                    if end {
                        let _ = self.relay.delete_room(&room);
                    }
                    return;
                }
                Ok(Msg::Stream(e)) => match e {
                    StreamEvent::Hello(_) => {
                        self.tell(Event::Online(true));
                        if self.catch_up(&room, &key, &mut seq).is_err_and(|m| gone(&m)) {
                            return self.tell(Event::Ended);
                        }
                    }
                    // `seq` isn't known here; the next catch-up reads it again,
                    // which changes nothing.
                    StreamEvent::Update(b) => self.receive(&key, &b, true),
                    StreamEvent::Down(_) => self.tell(Event::Online(false)),
                    StreamEvent::Unsupported => polling = true,
                    StreamEvent::Ended(_) => return self.tell(Event::Ended),
                    StreamEvent::Full(_) => return self.tell(Event::Full),
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            if polling {
                match self.catch_up(&room, &key, &mut seq) {
                    Ok(()) => self.tell(Event::Online(true)),
                    Err(m) if gone(&m) => return self.tell(Event::Ended),
                    Err(_) => self.tell(Event::Online(false)),
                }
            }
            if let Some(s) = waiting.take() {
                let (id, m) = self.message("state", Some(&s));
                self.latest = Some(id);
                match self.post(&room, &key, &m) {
                    Ok(()) => {}
                    Err(m) if gone(&m) => return self.tell(Event::Ended),
                    Err(_) => {
                        waiting = Some(s);
                        self.tell(Event::Online(false));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invites_are_told_from_other_messages() {
        let v = json!({ "code": "cmshare1.r.k", "guestPass": "p", "from": "Sam" });
        let i = parse_invite(INVITE_TYPE, &v).unwrap();
        assert_eq!((i.from.as_str(), i.guest_pass.as_deref()), ("Sam", Some("p")));
        assert!(parse_invite("room-invite", &v).is_none());
        assert!(parse_invite(INVITE_TYPE, &json!({ "code": "nonsense" })).is_none());
    }

    /// Two people on one clock, over a real relay (`CM_RELAY_URL`,
    /// `CM_RELAY_TOKEN`); skipped without one.
    #[test]
    fn a_press_moves_everyones_clock() {
        let Ok(url) = std::env::var("CM_RELAY_URL") else { return };
        let relay = || Relay::new(&url, &std::env::var("CM_RELAY_TOKEN").unwrap_or_default());
        let ctx = egui::Context::default();
        let who = |n: &str| Who { machine: format!("m-{n}"), name: n.into() };
        let now = crate::reading::now_ms;
        let mut a = Timer::default();
        a.load_preset(6.0, now());
        let mut sa = Session::host(relay(), who("a"), &a, &ctx).unwrap();
        let until = |f: &mut dyn FnMut() -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if f() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            false
        };
        let mut link = None;
        assert!(until(&mut || {
            for e in sa.poll(&mut a, now()) {
                if let Event::Hosted(l) = e {
                    link = Some(l);
                }
            }
            link.is_some()
        }));
        let mut b = Timer::default();
        let mut sb = Session::join(relay(), who("b"), link.as_ref().unwrap(), true, &b, &ctx).unwrap();
        assert!(until(&mut || {
            sb.poll(&mut b, now());
            b.speech_total_ms == 360_000
        }));
        assert!(until(&mut || {
            sa.poll(&mut a, now());
            sb.poll(&mut b, now());
            sa.online && sb.online
        }));
        // Either one's press moves both.
        b.start(now());
        sb.local(&b);
        assert!(until(&mut || {
            sa.poll(&mut a, now());
            a.running
        }));
        assert!((a.visible_ms(now()) - b.visible_ms(now())).abs() < 400);
        a.pause(now());
        sa.local(&a);
        assert!(until(&mut || {
            sb.poll(&mut b, now());
            !b.running
        }));
        // The host ends it for everyone.
        sa.leave(true);
        let mut ended = false;
        assert!(until(&mut || {
            ended |= sb.poll(&mut b, now()).iter().any(|e| matches!(e, Event::Ended));
            ended
        }));
    }
}
