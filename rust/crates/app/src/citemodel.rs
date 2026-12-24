//! The local cite model (`apps/desktop/src/cite-model`): a one-time download
//! of a base model, the cite fine-tune and llama.cpp's server, and the server
//! itself, started when a cite tool needs it and stopped after ten idle
//! minutes. Every file is pinned by SHA-256 and kept where the Electron app
//! keeps it, so one download serves both. A build may pin a newer adapter than
//! the one on disk: that one keeps answering, under the rules it was trained
//! for, until the update is downloaded.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cardmirror_core::llm::{Kind, LlmError, Reply};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Pin {
    file: String,
    url: String,
    sha256: &'static str,
    bytes: u64,
}

const MODEL_RELEASE: &str = "https://github.com/ant981228/cardmirror-models/releases/download/text-models-1";
const ADAPTER_VERSION: &str = "3";
const ENGINE_BUILD: &str = "b12977";
const IDLE: Duration = Duration::from_secs(10 * 60);

fn base_model() -> Pin {
    let file = "qwen35-2b-q8_0.gguf".to_string();
    Pin { url: format!("{MODEL_RELEASE}/{file}"), file, sha256: "829e2feabd9976c6da2b098dbe59ff84da29bbe927f44350098fc542ec96abf3", bytes: 2_076_673_088 }
}

fn adapter() -> Pin {
    let file = "adapter-3.lora.gguf".to_string();
    Pin { url: format!("{MODEL_RELEASE}/{file}"), file, sha256: "b05d05a0ae56b0553e42cb5e7f1a7fe373f088931f53167b16b9adc8d0441219", bytes: 38_396_512 }
}

/// The engine archive for this computer; None where there is none.
fn engine() -> Option<Pin> {
    let (name, sha256, bytes) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("bin-macos-arm64.tar.gz", "3eca6041c3a4e1a42c56136c34b88c55f5dc52028b8947f3e688548de1d7b1c9", 17_066_377),
        ("macos", "x86_64") => ("bin-macos-x64.tar.gz", "3c8fd1a9910907f13bb47481499222bad2ad47d23772347cb1c16663ace83a0f", 12_780_508),
        ("linux", "x86_64") => ("bin-ubuntu-vulkan-x64.tar.gz", "0c594d3959fc30b3bec61f7a6a488552bc78d97f3793ebd9e96400a4c168381a", 36_505_403),
        ("linux", "aarch64") => ("bin-ubuntu-vulkan-arm64.tar.gz", "de471cf4f19b56cf41e08ea224ab821977a5d04073e493719e1b37fea0148611", 29_302_450),
        ("windows", "x86_64") => ("bin-win-vulkan-x64.zip", "7eb25d19b6279242eadcd6bca45a1ffb2660b7de7fe074014ae6e2dc739c511f", 38_599_391),
        ("windows", "aarch64") => ("bin-win-cpu-arm64.zip", "623c2062368a14660c16d837c6b9c71e36981f21ed0bb80e226ac631552f0782", 13_533_655),
        _ => return None,
    };
    let file = format!("llama-{ENGINE_BUILD}-{name}");
    Some(Pin { url: format!("https://github.com/ggml-org/llama.cpp/releases/download/{ENGINE_BUILD}/{file}"), file, sha256, bytes })
}

struct Dirs {
    models: PathBuf,
    adapter: PathBuf,
    engine: PathBuf,
}

fn dirs() -> Option<Dirs> {
    let data = crate::shared::electron_dir()?;
    let root = std::env::var_os("CARDMIRROR_CITE_DIR").map(PathBuf::from).unwrap_or_else(|| data.clone());
    let models = std::env::var_os("CARDMIRROR_TEXT_MODELS_DIR").map(PathBuf::from).unwrap_or_else(|| data.join("text-models"));
    Some(Dirs { models, adapter: root.join("cite-adapter"), engine: root.join("cite-engine") })
}

/// The server a few folders down in an unpacked engine.
fn server_in(dir: &Path, depth: u8) -> Option<PathBuf> {
    let want = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    if let Some(f) = entries.iter().find(|e| e.file_name() == want && e.path().is_file()) {
        return Some(f.path());
    }
    if depth == 0 {
        return None;
    }
    entries.iter().filter(|e| e.path().is_dir()).find_map(|e| server_in(&e.path(), depth - 1))
}

/// The finished file at its pinned size (its checksum was checked when it
/// was put there).
fn present(dir: &Path, p: &Pin) -> bool {
    std::fs::metadata(dir.join(&p.file)).is_ok_and(|m| m.len() == p.bytes)
}

pub fn supported() -> bool {
    engine().is_some()
}

/// The files one model server runs on.
#[derive(Clone, Debug, PartialEq)]
struct Set {
    server: PathBuf,
    adapter: PathBuf,
    model: PathBuf,
    /// The adapter is the first one, with its own prompt and finishing.
    first: bool,
}

/// Everything this build pins, complete on disk.
fn pinned_set(d: &Dirs) -> Option<Set> {
    let home = d.adapter.join(ADAPTER_VERSION);
    let (a, m) = (adapter(), base_model());
    let server = server_in(&d.engine.join(ENGINE_BUILD), 3)?;
    (present(&home, &a) && present(&d.models, &m)).then(|| Set { server, adapter: home.join(a.file), model: d.models.join(m.file), first: false })
}

/// Folders under `root` other than `current`, the newest first.
fn others(root: &Path, current: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name() != current && !e.file_name().to_string_lossy().ends_with(".extract"))
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path()))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|e| e.1).collect()
}

/// The base model an adapter was trained on: noted beside it, or the first.
fn base_of(adapter_dir: &Path) -> String {
    let note = std::fs::read_to_string(adapter_dir.join("base.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    note.and_then(|v| v["base"].as_str().map(String::from)).filter(|b| !b.is_empty() && Path::new(b).file_name() == Some(b.as_ref())).unwrap_or_else(|| "qwen35-2b-q8_0.gguf".into())
}

/// A working set an earlier build left: each piece the earlier one where
/// there is one, else the pinned one. None when nothing earlier is there.
fn earlier_set(d: &Dirs) -> Option<Set> {
    let old = others(&d.engine, ENGINE_BUILD).iter().find_map(|e| server_in(e, 3));
    let mut earlier = old.is_some();
    let server = old.or_else(|| server_in(&d.engine.join(ENGINE_BUILD), 3))?;
    let found = others(&d.adapter, ADAPTER_VERSION).into_iter().find_map(|dir| {
        let f = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.to_string_lossy().ends_with(".lora.gguf"))?;
        Some((dir, f))
    });
    let home = d.adapter.join(ADAPTER_VERSION);
    let pinned = base_model();
    let (adapter, base, first) = match found {
        Some((dir, f)) => {
            earlier = true;
            (f, base_of(&dir), dir.file_name() == Some("1".as_ref()))
        }
        None if present(&home, &adapter()) => (home.join(adapter().file), pinned.file.clone(), false),
        None => return None,
    };
    let model = d.models.join(&base);
    let there = if base == pinned.file {
        present(&d.models, &pinned)
    } else {
        earlier = true;
        model.is_file()
    };
    (there && earlier).then_some(Set { server, adapter, model, first })
}

/// What the server runs on.
fn active_set() -> Option<Set> {
    let d = dirs()?;
    pinned_set(&d).or_else(|| earlier_set(&d))
}

/// The model this build pins is complete.
fn current() -> bool {
    dirs().is_some_and(|d| pinned_set(&d).is_some())
}

/// A cite model is there to use, this build's or an earlier one.
pub fn ready() -> bool {
    active_set().is_some()
}

/// An earlier model is in use and this build has a newer one to download.
pub fn update_pending() -> bool {
    supported() && dirs().is_some_and(|d| pinned_set(&d).is_none() && earlier_set(&d).is_some())
}

/// `update_pending` for something drawn every frame: looked up again every
/// few seconds.
pub fn update_offered() -> bool {
    static SEEN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut s = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !s.is_some_and(|s| s.0.elapsed() < Duration::from_secs(5)) {
        *s = Some((Instant::now(), update_pending()));
    }
    s.unwrap().1
}

/// What is left to download, in MB.
pub fn pending_mb() -> u64 {
    let Some(d) = dirs() else { return 0 };
    let mut n = 0;
    if server_in(&d.engine.join(ENGINE_BUILD), 3).is_none() {
        n += engine().map_or(0, |e| e.bytes);
    }
    if !present(&d.adapter.join(ADAPTER_VERSION), &adapter()) {
        n += adapter().bytes;
    }
    if !present(&d.models, &base_model()) {
        n += base_model().bytes;
    }
    (n as f64 / 1e6).round() as u64
}

impl Progress {
    /// How far an update is, in percent.
    pub fn percent(&self) -> Option<u64> {
        let (all, had) = self.update?;
        Some(((had + self.got_mb) * 100 / all.max(1)).min(100))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub part: &'static str,
    pub got_mb: u64,
    pub total_mb: u64,
    pub verifying: bool,
    /// This download updates a model already in use: its whole size and what
    /// the finished parts came to, in MB.
    pub update: Option<(u64, u64)>,
    pub done: Option<Result<(), String>>,
}

/// Download `p` into `dir`, picking up a partial file, and give it its name
/// only once its checksum matches.
fn fetch(dir: &Path, p: &Pin, part: &'static str, st: &Mutex<Progress>) -> Result<(), String> {
    if present(dir, p) {
        return Ok(());
    }
    let local = cfg!(test) && p.url.starts_with("http://127.0.0.1");
    if !p.url.starts_with("https://") && !local {
        return Err(format!("Refusing a non-https download ({}).", p.file));
    }
    let err = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir).map_err(err)?;
    let partial = dir.join(format!("{}.part", p.file));
    let mut have = std::fs::metadata(&partial).map_or(0, |m| m.len());
    if have > p.bytes {
        std::fs::remove_file(&partial).map_err(err)?;
        have = 0;
    }
    let say = |got: u64, verifying: bool| {
        let mut s = st.lock().unwrap();
        (s.part, s.got_mb, s.total_mb, s.verifying) = (part, got / 1_000_000, p.bytes / 1_000_000, verifying);
    };
    if have < p.bytes {
        let mut req = ureq::AgentBuilder::new().try_proxy_from_env(true).build().get(&p.url);
        if have > 0 {
            req = req.set("Range", &format!("bytes={have}-"));
        }
        let r = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) => {
                let _ = std::fs::remove_file(&partial);
                return Err(format!("The download of {} could not be resumed - try again.", p.file));
            }
            Err(ureq::Error::Status(c, _)) => return Err(format!("HTTP {c} downloading {}", p.file)),
            Err(e) => return Err(e.to_string()),
        };
        let resumed = r.status() == 206;
        if !resumed {
            have = 0;
        }
        let mut out = std::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&partial).map_err(err)?;
        let mut body = r.into_reader();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            // An interrupted download keeps what it has, for next time.
            let n = match body.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            out.write_all(&buf[..n]).map_err(err)?;
            have += n as u64;
            say(have.min(p.bytes), false);
        }
    }
    say(p.bytes, true);
    let size = std::fs::metadata(&partial).map_err(err)?.len();
    if size < p.bytes {
        return Err(format!("The download of {} was interrupted - try again to resume it.", p.file));
    }
    if sha256(&partial).map_err(err)? != p.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("{} failed its integrity check and was discarded - try again.", p.file));
    }
    std::fs::rename(&partial, dir.join(&p.file)).map_err(err)
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect());
        }
        h.update(&buf[..n]);
    }
}

/// The folders are the Electron app's too, and it may run on another version
/// of the engine or adapter, so other versions are left alone.
/// Smallest first, so an unreachable host fails in seconds, not after 2 GB.
fn download_all(st: &Mutex<Progress>) -> Result<(), String> {
    let d = dirs().ok_or("no data folder")?;
    let e = engine().ok_or("The local cite model is not available for this kind of computer.")?;
    let all = pending_mb();
    if update_pending() {
        st.lock().unwrap().update = Some((all, 0));
    }
    // What the parts already in place came to.
    let step = || {
        let left = pending_mb();
        let mut s = st.lock().unwrap();
        s.update = s.update.map(|u| (u.0, u.0.saturating_sub(left)));
        s.got_mb = 0;
    };
    let home = d.adapter.join(ADAPTER_VERSION);
    fetch(&home, &adapter(), "cite tuning", st)?;
    let _ = std::fs::write(home.join("base.json"), json!({ "base": base_model().file }).to_string());
    step();
    let home = d.engine.join(ENGINE_BUILD);
    if server_in(&home, 3).is_none() {
        let stage = d.engine.join(format!("{ENGINE_BUILD}.extract"));
        let run = || -> Result<(), String> {
            fetch(&d.engine, &e, "model engine", st)?;
            let _ = std::fs::remove_dir_all(&stage);
            std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
            // bsdtar (macOS, Windows 10+) and GNU tar both read these.
            let ok = Command::new("tar").arg("-xf").arg(d.engine.join(&e.file)).arg("-C").arg(&stage).status().map_err(|e| e.to_string())?.success();
            if !ok || server_in(&stage, 3).is_none() {
                return Err("The model engine archive did not contain the server.".into());
            }
            let _ = std::fs::remove_dir_all(&home);
            std::fs::rename(&stage, &home).map_err(|e| e.to_string())
        };
        let r = run();
        // A partial archive stays, to be picked up again.
        let _ = std::fs::remove_file(d.engine.join(&e.file));
        let _ = std::fs::remove_dir_all(&stage);
        r?;
        step();
    }
    fetch(&d.models, &base_model(), "model", st)?;
    if current() { Ok(()) } else { Err("The download finished but the files are incomplete.".into()) }
}

/// Start the download in the background.
pub fn download(ctx: &eframe::egui::Context) -> Arc<Mutex<Progress>> {
    let st = Arc::new(Mutex::new(Progress::default()));
    let (s, c) = (st.clone(), ctx.clone());
    std::thread::spawn(move || {
        let r = download_all(&s);
        s.lock().unwrap().done = Some(r);
        c.request_repaint();
    });
    st
}

/// Give the disk space back.
pub fn delete() {
    unload();
    if let Some(d) = dirs() {
        if let Some(old) = earlier_set(&d) {
            let _ = std::fs::remove_file(old.model);
        }
        let _ = std::fs::remove_dir_all(&d.adapter);
        let _ = std::fs::remove_dir_all(&d.engine);
        let f = base_model().file;
        let _ = std::fs::remove_file(d.models.join(&f));
        let _ = std::fs::remove_file(d.models.join(format!("{f}.part")));
    }
}

// ---------- the server ----------

struct Server {
    child: Child,
    port: u16,
    used: Instant,
    set: Set,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn slot() -> &'static Mutex<Option<Server>> {
    static S: OnceLock<Mutex<Option<Server>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Stop the model now; whether it was loaded.
pub fn unload() -> bool {
    slot().lock().unwrap_or_else(|e| e.into_inner()).take().is_some()
}

fn start(gpu: bool) -> Result<Server, (String, bool)> {
    let fail = |m: &str| (m.to_string(), false);
    let set = active_set().ok_or_else(|| fail("The model engine is missing."))?;
    let bin = &set.server;
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| (e.to_string(), false))?.port();
    // The flags the fine-tune was checked under. Loopback only.
    let mut cmd = Command::new(bin);
    cmd.arg("-m").arg(&set.model).arg("--lora").arg(&set.adapter);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", "4096", "-ngl", if gpu { "99" } else { "0" }, "--jinja", "--reasoning-budget", "0"]);
    cmd.current_dir(bin.parent().unwrap_or(Path::new("."))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| (format!("The model engine failed to start. ({e})"), false))?;
    let tail = Arc::new(Mutex::new(String::new()));
    if let Some(mut err) = child.stderr.take() {
        let t = tail.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut t = t.lock().unwrap();
                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                let cut = t.chars().count().saturating_sub(2000);
                *t = t.chars().skip(cut).collect();
            }
        });
    }
    let mut s = Server { child, port, used: Instant::now(), set };
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
    let began = Instant::now();
    loop {
        if let Ok(Some(code)) = s.child.try_wait() {
            // Windows: a missing DLL, which trying again without the GPU won't fix.
            if code.code() == Some(0xC000_0135_u32 as i32) {
                let build = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
                return Err((format!("This computer is missing Microsoft's Visual C++ runtime, which the model engine needs. Install it from https://aka.ms/vs/17/release/vc_redist.{build}.exe and try again."), true));
            }
            let t = tail.lock().unwrap();
            let last: String = t.trim().lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ").chars().take(300).collect();
            return Err((format!("The model engine failed to start.{}", if last.is_empty() { String::new() } else { format!(" ({last})") }), false));
        }
        if began.elapsed() > Duration::from_secs(120) {
            return Err(fail("The model took too long to load."));
        }
        if agent.get(&format!("http://127.0.0.1:{port}/health")).call().is_ok() {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Requests being answered now.
static BUSY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The running server's port, starting it first when it isn't, and whether it
/// runs the first model. One on an earlier model makes way for the updated
/// one, unless it is in the middle of another cite.
fn ensure() -> Result<(u16, bool), String> {
    static CPU_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    let mut g = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut() {
        let stale = BUSY.load(SeqCst) <= 1 && active_set().is_some_and(|a| a != s.set);
        if !stale && matches!(s.child.try_wait(), Ok(None)) {
            s.used = Instant::now();
            return Ok((s.port, s.set.first));
        }
    }
    *g = None;
    let s = match start(!CPU_ONLY.load(SeqCst)) {
        Ok(s) => s,
        Err((m, true)) => return Err(m),
        // A graphics driver it can't start on: the processor alone.
        Err(_) if !CPU_ONLY.load(SeqCst) => {
            let s = start(false).map_err(|e| e.0)?;
            CPU_ONLY.store(true, SeqCst);
            s
        }
        Err((m, _)) => return Err(m),
    };
    let (port, first) = (s.port, s.set.first);
    *g = Some(s);
    // Stop it once it has sat idle.
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut g = slot().lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some(s) if s.port == port => {
                if s.used.elapsed() >= IDLE {
                    *g = None;
                    return;
                }
            }
            _ => return,
        }
    });
    Ok((port, first))
}

/// Format one cite on this computer. The answer comes in the cloud models'
/// form, so the cite tools take it as they take theirs.
pub fn cite(raw: &str) -> Result<Reply, LlmError> {
    let fail = |m: String| LlmError::new(m, None, Kind::Server);
    if !ready() {
        return Err(LlmError::new("The local cite model isn\u{2019}t downloaded yet. Get it under Settings \u{2192} Comments & AI \u{2192} Local cite model.", None, Kind::Auth));
    }
    struct Busy;
    impl Drop for Busy {
        fn drop(&mut self) {
            BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    BUSY.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _busy = Busy;
    use cardmirror_core::{aicite, localcite};
    use chrono::Datelike as _;
    let (port, first) = ensure().map_err(fail)?;
    let now = chrono::Local::now().date_naive();
    let now = (now.year(), now.month(), now.day());
    let (system, text) = if first { (localcite::FIRST_PROMPT.to_string(), raw.to_string()) } else { (aicite::resolve_cite_prompt(localcite::PROMPT, now), localcite::clean_input(raw)) };
    let body = json!({ "messages": [{ "role": "system", "content": system }, { "role": "user", "content": text }], "temperature": 0, "max_tokens": 600 });
    let r = ureq::AgentBuilder::new().timeout(Duration::from_secs(300)).build().post(&format!("http://127.0.0.1:{port}/v1/chat/completions")).send_json(body);
    if let Some(s) = slot().lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.used = Instant::now();
    }
    let v: Value = r.map_err(|e| fail(format!("The local cite model didn\u{2019}t answer: {e}")))?.into_json().map_err(|e| fail(e.to_string()))?;
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
    let c = if first { localcite::finish_first(raw, text, now) } else { localcite::finish(raw, text, now) }.map_err(fail)?;
    Ok(Reply { text: format!("[[CITE]]\n{}\n[[TOKENS]]\n{}\n[[END]]", c.cite, c.tokens.join("\n")), stop_reason: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_model_keeps_working() {
        let root = std::env::temp_dir().join(format!("cm-cite-{}", std::process::id()));
        let d = Dirs { models: root.join("m"), adapter: root.join("a"), engine: root.join("e") };
        let put = |p: PathBuf, n: u64| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(p).unwrap().set_len(n).unwrap();
        };
        let exe = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        put(d.engine.join(ENGINE_BUILD).join("top").join(exe), 1);
        put(d.models.join(base_model().file), base_model().bytes);
        assert_eq!((pinned_set(&d), earlier_set(&d)), (None, None));
        put(d.adapter.join("1").join("adapter-1.lora.gguf"), 9);
        assert!(pinned_set(&d).is_none() && earlier_set(&d).is_some_and(|s| s.first && s.adapter.ends_with("1/adapter-1.lora.gguf")));
        // One trained on a base that is gone can't be used.
        put(d.adapter.join("2").join("x.lora.gguf"), 9);
        std::fs::remove_dir_all(d.adapter.join("1")).unwrap();
        std::fs::write(d.adapter.join("2").join("base.json"), r#"{"base":"other.gguf"}"#).unwrap();
        assert!(earlier_set(&d).is_none());
        put(d.models.join("other.gguf"), 5);
        assert!(earlier_set(&d).is_some_and(|s| !s.first && s.model.ends_with("other.gguf")));
        put(d.adapter.join(ADAPTER_VERSION).join(adapter().file), adapter().bytes);
        assert!(pinned_set(&d).is_some_and(|s| !s.first));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_download_resumes_and_is_checked() {
        use std::io::BufRead;
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let d = data.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut r = std::io::BufReader::new(s.try_clone().unwrap());
                let mut from = None;
                let mut line = String::new();
                while r.read_line(&mut line).unwrap_or(0) > 2 {
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") {
                        from = v.trim().trim_end_matches('-').parse::<usize>().ok();
                    }
                    line.clear();
                }
                let mut s = s;
                // The first answer breaks off half way.
                let (head, body) = match from {
                    Some(f) => ("206 Partial Content", &d[f..]),
                    None => ("200 OK", &d[..150_000]),
                };
                let _ = write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if from.is_some() { body.len() } else { d.len() });
                let _ = s.write_all(body);
            }
        });
        let dir = std::env::temp_dir().join(format!("cm-citemodel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sum: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        let pin = |sha: &str| Pin { file: "m.gguf".into(), url: format!("http://127.0.0.1:{port}/m.gguf"), sha256: Box::leak(sha.to_string().into_boxed_str()), bytes: data.len() as u64 };
        let st = Mutex::new(Progress::default());
        assert!(fetch(&dir, &pin(&sum), "model", &st).unwrap_err().contains("interrupted"));
        assert!(!dir.join("m.gguf").exists());
        fetch(&dir, &pin(&sum), "model", &st).unwrap();
        assert_eq!(std::fs::read(dir.join("m.gguf")).unwrap(), data);
        std::fs::remove_file(dir.join("m.gguf")).unwrap();
        // A file that isn't the pinned one never gets its name.
        let bad = pin(&"0".repeat(64));
        let _ = fetch(&dir, &bad, "model", &st);
        assert!(fetch(&dir, &bad, "model", &st).unwrap_err().contains("integrity"));
        assert!(!dir.join("m.gguf").exists() && !dir.join("m.gguf.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
