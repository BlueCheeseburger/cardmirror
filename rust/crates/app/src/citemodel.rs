//! The local cite model (`apps/desktop/src/cite-model`): a one-time download
//! of a base model, the cite fine-tune and llama.cpp's server, and the server
//! itself, started when a cite tool needs it and stopped after ten idle
//! minutes. Every file is pinned by SHA-256 and kept where the Electron app
//! keeps it, so one download serves both.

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
const ADAPTER_VERSION: &str = "1";
const ENGINE_BUILD: &str = "b12977";
const IDLE: Duration = Duration::from_secs(10 * 60);

fn base_model() -> Pin {
    let file = "qwen35-2b-q8_0.gguf".to_string();
    Pin { url: format!("{MODEL_RELEASE}/{file}"), file, sha256: "829e2feabd9976c6da2b098dbe59ff84da29bbe927f44350098fc542ec96abf3", bytes: 2_076_673_088 }
}

fn adapter() -> Pin {
    let file = "adapter-1.lora.gguf".to_string();
    Pin { url: format!("{MODEL_RELEASE}/{file}"), file, sha256: "f8cbca7599e2363294077394aa280e2866844a8d1667ce92c86fbeea43ab5555", bytes: 12_799_040 }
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
    let data = crate::quick_cards::library_path()?;
    let root = std::env::var_os("CARDMIRROR_CITE_DIR").map(PathBuf::from).unwrap_or_else(|| data.parent().unwrap_or(Path::new(".")).to_path_buf());
    let models = std::env::var_os("CARDMIRROR_TEXT_MODELS_DIR").map(PathBuf::from).unwrap_or_else(|| data.with_file_name("text-models"));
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

pub fn ready() -> bool {
    dirs().is_some_and(|d| server_in(&d.engine.join(ENGINE_BUILD), 3).is_some() && present(&d.adapter.join(ADAPTER_VERSION), &adapter()) && present(&d.models, &base_model()))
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

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub part: &'static str,
    pub got_mb: u64,
    pub total_mb: u64,
    pub verifying: bool,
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

/// Remove everything in `root` but `keep`.
fn sweep(root: &Path, keep: &str) {
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if e.file_name() != keep {
            let _ = std::fs::remove_dir_all(e.path());
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Smallest first, so an unreachable host fails in seconds, not after 2 GB.
fn download_all(st: &Mutex<Progress>) -> Result<(), String> {
    let d = dirs().ok_or("no data folder")?;
    let e = engine().ok_or("The local cite model is not available for this kind of computer.")?;
    fetch(&d.adapter.join(ADAPTER_VERSION), &adapter(), "adapter", st)?;
    sweep(&d.adapter, ADAPTER_VERSION);
    let home = d.engine.join(ENGINE_BUILD);
    if server_in(&home, 3).is_none() {
        let stage = d.engine.join(format!("{ENGINE_BUILD}.extract"));
        let run = || -> Result<(), String> {
            fetch(&d.engine, &e, "engine", st)?;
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
        sweep(&d.engine, ENGINE_BUILD);
    }
    fetch(&d.models, &base_model(), "model", st)?;
    if ready() { Ok(()) } else { Err("The download finished but the files are incomplete.".into()) }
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
    let d = dirs().ok_or_else(|| fail("no data folder"))?;
    let bin = server_in(&d.engine.join(ENGINE_BUILD), 3).ok_or_else(|| fail("The model engine is missing."))?;
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| (e.to_string(), false))?.port();
    // The flags the fine-tune was checked under. Loopback only.
    let mut cmd = Command::new(&bin);
    cmd.arg("-m").arg(d.models.join(base_model().file)).arg("--lora").arg(d.adapter.join(ADAPTER_VERSION).join(adapter().file));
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
    let mut s = Server { child, port, used: Instant::now() };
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

/// The running server's port, starting it first when it isn't.
fn ensure() -> Result<u16, String> {
    static CPU_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    let mut g = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut() {
        if matches!(s.child.try_wait(), Ok(None)) {
            s.used = Instant::now();
            return Ok(s.port);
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
    let port = s.port;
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
    Ok(port)
}

/// Format one cite on this computer. The answer comes in the cloud models'
/// form, so the cite tools take it as they take theirs.
pub fn cite(raw: &str) -> Result<Reply, LlmError> {
    let fail = |m: String| LlmError::new(m, None, Kind::Server);
    if !ready() {
        return Err(LlmError::new("The local cite model isn\u{2019}t downloaded yet. Get it under Settings \u{2192} Comments & AI \u{2192} Local cite model.", None, Kind::Auth));
    }
    let port = ensure().map_err(fail)?;
    let body = json!({ "messages": [{ "role": "system", "content": cardmirror_core::localcite::PROMPT }, { "role": "user", "content": raw }], "temperature": 0, "max_tokens": 600 });
    let r = ureq::AgentBuilder::new().timeout(Duration::from_secs(300)).build().post(&format!("http://127.0.0.1:{port}/v1/chat/completions")).send_json(body);
    if let Some(s) = slot().lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.used = Instant::now();
    }
    let v: Value = r.map_err(|e| fail(format!("The local cite model didn\u{2019}t answer: {e}")))?.into_json().map_err(|e| fail(e.to_string()))?;
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
    let now = chrono::Local::now().date_naive();
    use chrono::Datelike as _;
    let c = cardmirror_core::localcite::finish(raw, text, (now.year(), now.month(), now.day())).map_err(fail)?;
    Ok(Reply { text: format!("[[CITE]]\n{}\n[[TOKENS]]\n{}\n[[END]]", c.cite, c.tokens.join("\n")), stop_reason: None })
}

#[cfg(test)]
mod tests {
    use super::*;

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
