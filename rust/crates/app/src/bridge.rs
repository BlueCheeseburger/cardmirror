//! The local bridge other apps send to (`fast-paste-bridge.ts`,
//! `bridge-handshake.ts`): a small HTTP server on this computer only, found
//! through files that hold its port and a token made fresh each run.
//!
//! The server thread checks the token and the shape of a request. What needs
//! a document or the user's permission goes to the app as a [`Request`], and
//! is dropped if the app doesn't take it before the caller gives up.
//!
//! The Electron app uses the same files. Whichever copy of CardMirror wrote
//! them last answers, and this one steps in once that copy has closed.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use cardmirror_core::plugin_extract::SOURCE_TOKEN_PREFIX;

const PREFERRED_PORT: u16 = 17699;
const SCHEMA: u32 = 2;
/// Under the 1.5 s the callers wait themselves.
const ANSWER_MS: u64 = 1200;
const BODY_MAX: usize = 4 * 1024 * 1024;
const LINE_BODY_MAX: usize = 64 * 1024;
const LINE_MAX: usize = 8 * 1024;
/// How often to look whether the files are free to take.
const CHECK_SECS: u64 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Insert {
    pub text: String,
    pub role: String,
    pub new_paragraph: bool,
    pub cite_tokens: Vec<String>,
    pub html: Option<String>,
    /// A document named by `/docs`. None = the one last worked in.
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Docs,
    Insert(Insert),
    Jump(String),
    Replace { source: String, text: String },
    InsertAfter { source: String, text: String },
}

pub type Answer = (u16, Value);

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const EXPIRED: u8 = 2;

pub struct Request {
    pub op: Op,
    /// Who the caller says it is (`X-App-Id`).
    pub app: Option<String>,
    state: Arc<AtomicU8>,
    reply: Sender<Answer>,
}

impl Request {
    /// Take the request on. False = the caller was already told it failed,
    /// so doing it now would surprise them.
    pub fn take(&self) -> bool {
        self.state.compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    pub fn answer(&self, a: Answer) {
        let _ = self.reply.send(a);
    }
}

pub fn fail(error: &str) -> Answer {
    (200, json!({ "ok": false, "error": error }))
}

fn bad() -> Answer {
    (400, json!({ "ok": false, "error": "bad-request" }))
}

pub struct Bridge {
    pub requests: Receiver<Request>,
    files: Files,
}

/// The files other apps find this one through.
#[derive(Clone)]
struct Files {
    port: u16,
    token: String,
    /// `cardmirror-bridge`: one file saying the app is installed, which
    /// stays, and one saying it is running.
    shared: Option<PathBuf>,
    /// The older single file, in the Electron app's data folder.
    legacy: Option<PathBuf>,
}

impl Bridge {
    /// Listen, and call `wake` for each request. None when no port is free.
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Option<Bridge> {
        Self::start_in(crate::plugins::bridge_dir(), crate::shared::electron_dir(), PREFERRED_PORT, wake)
    }

    fn start_in(shared: Option<PathBuf>, legacy: Option<PathBuf>, port: u16, wake: impl Fn() + Send + Sync + 'static) -> Option<Bridge> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0))).ok()?;
        let files = Files { port: l.local_addr().ok()?.port(), token: token(), shared, legacy };
        let (tx, requests) = std::sync::mpsc::channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let secret = files.token.clone();
        std::thread::Builder::new()
            .name("bridge".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    let (tx, wake, secret) = (tx.clone(), wake.clone(), secret.clone());
                    let _ = std::thread::Builder::new().name("bridge-call".into()).spawn(move || serve(s, &secret, &tx, &*wake));
                }
            })
            .ok()?;
        let keep = files.clone();
        std::thread::Builder::new()
            .name("bridge-files".into())
            .spawn(move || loop {
                keep.claim();
                std::thread::sleep(Duration::from_secs(CHECK_SECS));
            })
            .ok()?;
        Some(Bridge { requests, files })
    }

    /// Quitting: other apps should see CardMirror as closed.
    pub fn close(&self) {
        self.files.release();
    }
}

fn token() -> String {
    use rand_core::RngCore;
    let mut b = [0u8; 24];
    rand_core::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// (port, token, pid) recorded in a session or discovery file.
fn read_session(p: &Path) -> Option<(u16, i64)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    Some((v.get("port")?.as_u64()?.try_into().ok()?, v.get("pid")?.as_i64()?))
}

impl Files {
    fn session(&self) -> Option<PathBuf> {
        self.shared.as_ref().map(|d| d.join("cardmirror.session.json"))
    }

    fn discovery(&self) -> Option<PathBuf> {
        self.legacy.as_ref().map(|d| d.join("fast-paste-bridge.json"))
    }

    fn ours(&self, p: &Path) -> bool {
        read_session(p) == Some((self.port, std::process::id() as i64))
    }

    /// Another copy of CardMirror wrote this file and still answers.
    fn held(&self, p: &Path) -> bool {
        read_session(p).is_some_and(|(port, pid)| pid != std::process::id() as i64 && crate::shared::pid_alive(pid) && TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(400)).is_ok())
    }

    fn claim(&self) {
        let pid = std::process::id();
        let version = crate::app::APP_VERSION;
        if let (Some(dir), Some(p)) = (&self.shared, self.session()) {
            if !self.ours(&p) && !self.held(&p) {
                let _ = std::fs::create_dir_all(dir);
                #[cfg(unix)]
                {
                    // It holds session tokens: this user only.
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                }
                write_private(&dir.join("cardmirror.json"), &json!({ "schema": 1, "app": "cardmirror", "appVersion": version, "kind": "editor" }));
                write_private(&p, &json!({ "port": self.port, "token": self.token, "pid": pid }));
            }
        }
        if let (Some(dir), Some(p)) = (&self.legacy, self.discovery()) {
            if !self.ours(&p) && !self.held(&p) {
                let _ = std::fs::create_dir_all(dir);
                write_private(&p, &json!({ "schema": SCHEMA, "port": self.port, "token": self.token, "pid": pid, "app": "cardmirror", "appVersion": version }));
            }
        }
    }

    fn release(&self) {
        for p in [self.session(), self.discovery()].into_iter().flatten() {
            if self.ours(&p) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// Whole or not at all, and readable by this user only.
fn write_private(p: &Path, v: &Value) {
    let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let ok = o.open(&tmp).and_then(|mut f| f.write_all(serde_json::to_string_pretty(v).unwrap_or_default().as_bytes())).is_ok();
    if !ok || std::fs::rename(&tmp, p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

// ---------- HTTP ----------

struct Http {
    method: String,
    path: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
}

impl Http {
    fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str())
    }
}

fn read_head(s: &mut TcpStream, buf: &mut Vec<u8>) -> Option<Http> {
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 16 * 1024 || !more(s, buf) {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    buf.drain(..end + 4);
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    Some(Http { method, path, headers })
}

fn more(s: &mut TcpStream, buf: &mut Vec<u8>) -> bool {
    let mut b = [0u8; 16 * 1024];
    match s.read(&mut b) {
        Ok(n) if n > 0 => {
            buf.extend_from_slice(&b[..n]);
            true
        }
        _ => false,
    }
}

/// The request's body, up to `max` bytes. `buf` holds what came with the head.
fn read_body(s: &mut TcpStream, h: &Http, mut buf: Vec<u8>, max: usize) -> Option<Vec<u8>> {
    if h.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
        s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?;
    }
    if h.header("transfer-encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked")) {
        let mut out = Vec::new();
        loop {
            let i = loop {
                match buf.windows(2).position(|w| w == b"\r\n") {
                    Some(i) => break i,
                    None if buf.len() > 1024 || !more(s, &mut buf) => return None,
                    None => {}
                }
            };
            let line = String::from_utf8_lossy(&buf[..i]).into_owned();
            let n = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
            buf.drain(..i + 2);
            if n == 0 {
                return Some(out);
            }
            if n > max || out.len() + n > max {
                return None;
            }
            while buf.len() < n + 2 {
                if !more(s, &mut buf) {
                    return None;
                }
            }
            out.extend_from_slice(&buf[..n]);
            buf.drain(..n + 2);
        }
    }
    let n: usize = h.header("content-length").map_or(Some(0), |v| v.parse().ok())?;
    if n > max {
        return None;
    }
    while buf.len() < n {
        if !more(s, &mut buf) {
            return None;
        }
    }
    buf.truncate(n);
    Some(buf)
}

/// Compare in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn serve(mut s: TcpStream, secret: &str, tx: &Sender<Request>, wake: &dyn Fn()) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let Some(h) = read_head(&mut s, &mut buf) else { return };
    let (status, body) = route(&mut s, &h, buf, secret, tx, wake);
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let body = body.to_string();
    let _ = s.write_all(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    let _ = s.flush();
    // Read what is left of a refused body, or closing now could reset the
    // connection before the caller has read the answer.
    let _ = s.shutdown(std::net::Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let mut sink = [0u8; 16 * 1024];
    for _ in 0..512 {
        if !matches!(s.read(&mut sink), Ok(n) if n > 0) {
            break;
        }
    }
}

fn route(s: &mut TcpStream, h: &Http, buf: Vec<u8>, secret: &str, tx: &Sender<Request>, wake: &dyn Fn()) -> Answer {
    // A web page has no business here, and only a browser sends these.
    let page = h.header("origin").or(h.header("referer")).is_some_and(|v| !v.is_empty());
    let known = h.header("x-bridge-token").or(h.header("x-fdp-token")).is_some_and(|t| same(t, secret));
    if page || !known {
        return (403, json!({ "ok": false, "error": "unauthorized" }));
    }
    let op = match (h.method.as_str(), h.path.as_str()) {
        ("GET", "/ping") => return (200, json!({ "ok": true, "app": "cardmirror", "appVersion": crate::app::APP_VERSION, "schema": SCHEMA, "hasActiveDoc": true })),
        ("GET", "/docs") => Some(Op::Docs),
        ("POST", p @ ("/insert" | "/jump" | "/replace" | "/insert-after")) => {
            let max = if matches!(p, "/replace" | "/insert-after") { LINE_BODY_MAX } else { BODY_MAX };
            read_body(s, h, buf, max).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| parse_op(p, &v))
        }
        _ => return (404, bad().1),
    };
    let Some(op) = op else { return bad() };
    let state = Arc::new(AtomicU8::new(WAITING));
    let (reply, answer) = std::sync::mpsc::channel();
    if tx.send(Request { op, app: h.header("x-app-id").filter(|a| crate::plugins::id_ok(a)).map(str::to_string), state: state.clone(), reply }).is_err() {
        return (500, json!({ "ok": false, "error": "internal" }));
    }
    wake();
    if let Ok(a) = answer.recv_timeout(Duration::from_millis(ANSWER_MS)) {
        return a;
    }
    if state.compare_exchange(WAITING, EXPIRED, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // It was taken up at the last moment: what it did is the answer.
        if let Ok(a) = answer.recv_timeout(Duration::from_millis(250)) {
            return a;
        }
    }
    (500, json!({ "ok": false, "error": "internal" }))
}

/// A request's body, checked. None = `bad-request`.
fn parse_op(path: &str, v: &Value) -> Option<Op> {
    let str_of = |k: &str| v.get(k).and_then(Value::as_str);
    if path == "/jump" {
        return Some(Op::Jump(str_of("source").filter(|s| !s.is_empty())?.into()));
    }
    let text = str_of("text")?.to_string();
    if path == "/insert" {
        // Anything else is treated as card text.
        let role = str_of("role").filter(|r| ["pocket", "hat", "block", "tag", "analytic", "body", "card", "cite", "inline"].contains(r)).unwrap_or("card");
        let units = |s: &str| s.encode_utf16().count();
        return Some(Op::Insert(Insert {
            text,
            role: role.into(),
            new_paragraph: v.get("newParagraph").and_then(Value::as_bool).unwrap_or(true),
            cite_tokens: v.get("citeTokens").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|t| !t.is_empty() && units(t) <= 200).take(8).map(str::to_string).collect(),
            html: str_of("html").filter(|h| !h.is_empty() && h.len() <= cardmirror_core::external::HTML_MAX_BYTES).map(str::to_string),
            target: str_of("target").filter(|t| !t.is_empty() && t.len() <= 128).map(str::to_string),
        }));
    }
    let source = str_of("source")?.to_string();
    let ours = source.strip_prefix(SOURCE_TOKEN_PREFIX).is_some_and(|r| r.starts_with('.'));
    if !ours || text.trim().is_empty() || text.encode_utf16().count() > LINE_MAX || text.contains(['\r', '\n']) {
        return None;
    }
    Some(if path == "/replace" { Op::Replace { source, text } } else { Op::InsertAfter { source, text } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(name: &str) -> (Bridge, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cm-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let b = Bridge::start_in(Some(dir.join("bridge")), Some(dir.join("data")), 0, || {}).unwrap();
        // The files are written by their own thread.
        for _ in 0..200 {
            if dir.join("data/fast-paste-bridge.json").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (b, dir)
    }

    fn call(b: &Bridge, raw: String) -> std::thread::JoinHandle<(u16, Value)> {
        let port = b.files.port;
        std::thread::spawn(move || {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            let status = out.split(' ').nth(1).unwrap().parse().unwrap();
            (status, serde_json::from_str(out.rsplit("\r\n\r\n").next().unwrap()).unwrap())
        })
    }

    fn post(b: &Bridge, path: &str, extra: &str, body: &str) -> std::thread::JoinHandle<(u16, Value)> {
        call(b, format!("POST {path} HTTP/1.1\r\nHost: x\r\nX-FDP-Token: {}\r\n{extra}Content-Length: {}\r\n\r\n{body}", b.files.token, body.len()))
    }

    #[test]
    fn only_a_caller_with_the_token_gets_in() {
        let (b, dir) = start("auth");
        let t = &b.files.token;
        assert_eq!(call(&b, "GET /ping HTTP/1.1\r\n\r\n".into()).join().unwrap().0, 403);
        assert_eq!(call(&b, format!("GET /ping HTTP/1.1\r\nX-Bridge-Token: {t}x\r\n\r\n")).join().unwrap().0, 403);
        assert_eq!(call(&b, format!("GET /ping HTTP/1.1\r\nX-Bridge-Token: {t}\r\nOrigin: http://a.b\r\n\r\n")).join().unwrap().0, 403);
        let (s, v) = call(&b, format!("GET /ping HTTP/1.1\r\nx-bridge-token: {t}\r\n\r\n")).join().unwrap();
        assert_eq!((s, &v["ok"], &v["app"], &v["schema"]), (200, &json!(true), &json!("cardmirror"), &json!(2)));
        assert_eq!(post(&b, "/nope", "", "{}").join().unwrap().0, 404);
        assert!(b.requests.try_recv().is_err(), "none of that reached the app");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn requests_reach_the_app_checked() {
        let (b, dir) = start("ops");
        let h = post(&b, "/insert", "X-App-Id: ebb\r\n", r#"{"text":"Hi","role":"nonsense","citeTokens":["a",3,""]}"#);
        let r = b.requests.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!((r.app.as_deref(), &r.op), (Some("ebb"), &Op::Insert(Insert { text: "Hi".into(), role: "card".into(), new_paragraph: true, cite_tokens: vec!["a".into()], html: None, target: None })));
        assert!(r.take());
        r.answer((200, json!({ "ok": true })));
        assert_eq!(h.join().unwrap(), (200, json!({ "ok": true })));
        // Chunked, as Node sends a body of unknown length.
        let h = call(&b, format!("POST /jump HTTP/1.1\r\nX-FDP-Token: {}\r\nX-App-Id: Bad Id\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{{\"sou\r\nd\r\nrce\":\"cms.x\"}}\r\n0\r\n\r\n", b.files.token));
        let r = b.requests.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!((r.app.as_deref(), &r.op), (None, &Op::Jump("cms.x".into())));
        r.answer(fail("x"));
        h.join().unwrap();
        for (path, body) in [("/insert", "{"), ("/insert", r#"{"text":1}"#), ("/jump", "null"), ("/replace", r#"{"source":"other.x","text":"a"}"#), ("/replace", r#"{"source":"cmsrc1.x","text":"a\nb"}"#), ("/insert-after", r#"{"source":"cmsrc1.x","text":"  "}"#)] {
            assert_eq!(post(&b, path, "", body).join().unwrap().0, 400, "{path} {body}");
        }
        assert_eq!(post(&b, "/replace", "", &format!(r#"{{"source":"cmsrc1.x","text":"{}"}}"#, "a".repeat(LINE_BODY_MAX))).join().unwrap().0, 400);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_request_nobody_took_in_time_is_never_done() {
        let (b, dir) = start("late");
        let h = post(&b, "/insert", "", r#"{"text":"Hi"}"#);
        let r = b.requests.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(h.join().unwrap().0, 500);
        assert!(!r.take());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_files_go_to_whoever_is_running() {
        let (b, dir) = start("files");
        let (session, legacy) = (b.files.session().unwrap(), b.files.discovery().unwrap());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&session).unwrap()).unwrap();
        assert_eq!((v["port"].as_u64(), v["token"].as_str()), (Some(b.files.port as u64), Some(b.files.token.as_str())));
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join("bridge/cardmirror.json")).unwrap()).unwrap()["kind"], "editor");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&session).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Another copy is running and has them: leave them alone, here and on
        // the way out. (The process that started this test stands in for it.)
        #[cfg(unix)]
        {
            let other = json!({ "port": b.files.port, "token": "t", "pid": std::os::unix::process::parent_id() }).to_string();
            std::fs::write(&session, &other).unwrap();
            b.files.claim();
            b.close();
            assert_eq!(std::fs::read_to_string(&session).unwrap(), other);
            assert!(!legacy.exists(), "ours goes");
        }
        // It closed without tidying up: they are ours again.
        std::fs::write(&session, json!({ "port": 1, "token": "t", "pid": 2147483000i64 }).to_string()).unwrap();
        b.files.claim();
        assert!(b.files.ours(&session) && b.files.ours(&legacy));
        let _ = std::fs::remove_dir_all(dir);
    }
}
