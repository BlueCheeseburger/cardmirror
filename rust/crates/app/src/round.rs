//! Round Mode's files (`round-mode-owner.ts`): the state and the round's log
//! in the app's data folder, and the one place that writes them. Anything in
//! the app may add a record from any thread.

use cardmirror_core::round_mode::{self as rm, AppInfo, State};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

struct Owner {
    dir: PathBuf,
    state: State,
    once: HashSet<String>,
}

static OWNER: Mutex<Option<Owner>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn sha256(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn info() -> AppInfo {
    let platform = if cfg!(target_os = "macos") { "macOS" } else if cfg!(windows) { "Windows" } else { "Linux" };
    AppInfo { version: env!("CARGO_PKG_VERSION").into(), edition: "Native".into(), platform: platform.into() }
}

/// Minutes east of UTC at a time.
pub fn offset(ms: i64) -> i32 {
    use chrono::{Local, Offset, TimeZone};
    Local.timestamp_millis_opt(ms).single().map_or(0, |t| t.offset().fix().local_minus_utc() / 60)
}

pub fn now() -> i64 {
    crate::reading::now_ms()
}

impl Owner {
    fn state_file(&self) -> PathBuf {
        self.dir.join("round-mode.json")
    }

    fn log_file(&self) -> PathBuf {
        self.dir.join("round-mode-log.jsonl")
    }

    fn read_log(&self) -> String {
        std::fs::read_to_string(self.log_file()).unwrap_or_default()
    }

    fn write_state(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("round-mode.json.tmp");
        std::fs::write(&tmp, serde_json::to_string(&self.state).unwrap_or_default())?;
        std::fs::rename(tmp, self.state_file())
    }

    fn append(&mut self, line: &str) -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.log_file())?;
        f.write_all(format!("{line}\n").as_bytes())
    }

    fn open(dir: PathBuf) -> Owner {
        let mut o = Owner { dir, state: State::default(), once: HashSet::new() };
        if let Ok(t) = std::fs::read_to_string(o.state_file()) {
            o.state = State::parse(&t);
        }
        if o.state.active.is_some() {
            let text = o.read_log();
            let lines = rm::split_log(&text);
            o.once = rm::once_keys(&lines);
            if let Some(a) = o.state.active.as_mut() {
                rm::adopt(a, &lines, &sha256);
            }
            o.log(rm::launch_entry(&info()), None);
        }
        o
    }

    fn log(&mut self, e: Map<String, Value>, once: Option<&str>) {
        if once.is_some_and(|k| self.once.contains(k)) {
            return;
        }
        let Some(mut a) = self.state.active.clone() else { return };
        let line = rm::append(&mut a, now(), &e, once, &sha256);
        if let Err(e) = self.append(&line) {
            eprintln!("Round Mode: a record was not written: {e}");
            return;
        }
        if let Some(k) = once {
            self.once.insert(k.to_string());
        }
        self.state.active = Some(a);
        let _ = self.write_state();
    }

    fn start(&mut self) -> std::io::Result<()> {
        if self.state.active.is_some() {
            return Ok(());
        }
        let id: String = uuid_hex();
        let (a, line) = rm::start(id, now(), &info(), &sha256);
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.log_file(), format!("{line}\n"))?;
        self.once.clear();
        self.state.active = Some(a);
        self.write_state().inspect_err(|_| self.state.active = None)
    }

    fn stop(&mut self) {
        rm::stop(&mut self.state, now());
        let _ = std::fs::remove_file(self.log_file());
        self.once.clear();
        let _ = self.write_state();
    }
}

/// 12 random bytes in hex.
fn uuid_hex() -> String {
    use rand_core::RngCore;
    let mut b = [0u8; 12];
    rand_core::OsRng.fill_bytes(&mut b);
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn with<R>(f: impl FnOnce(&mut Owner) -> R) -> Option<R> {
    let mut g = OWNER.lock().unwrap_or_else(|e| e.into_inner());
    let r = g.as_mut().map(f);
    ACTIVE.store(g.as_ref().is_some_and(|o| o.state.active.is_some()), Ordering::Relaxed);
    r
}

/// Read the saved state; a round still on goes on, with this start noted.
pub fn load() {
    let Some(dir) = eframe::storage_dir("CardMirror") else { return };
    *OWNER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Owner::open(dir));
    with(|_| ());
}

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn state() -> State {
    with(|o| o.state.clone()).unwrap_or_default()
}

/// Turn a round on; false when its record can't be stored.
pub fn start() -> bool {
    with(|o| o.start().is_ok()).unwrap_or(false) && active()
}

pub fn stop() {
    with(Owner::stop);
}

pub fn clear_past() {
    with(|o| {
        o.state.past.clear();
        let _ = o.write_state();
    });
}

/// Add a record; nothing while Round Mode is off. `once` writes at most one
/// record with that key per round.
pub fn log(e: Map<String, Value>, once: Option<&str>) {
    if active() {
        with(|o| o.log(e, once));
    }
}

pub fn log_text() -> String {
    with(|o| o.read_log()).unwrap_or_default()
}

/// "on for 5 min, since 2026-09-21 07:13:20 UTC-07:00".
pub fn on_since(started: i64) -> String {
    format!("on for {}, since {}", rm::elapsed(now() - started), rm::format_time(started, &offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_survives_a_restart_and_its_log_goes_when_it_ends() {
        let dir = std::env::temp_dir().join(format!("cm-round-{}", uuid_hex()));
        let mut o = Owner::open(dir.clone());
        o.start().unwrap();
        o.log(rm::entry(serde_json::json!({"k": "card-in", "label": "A"})), Some("in:1"));
        o.log(rm::entry(serde_json::json!({"k": "card-in", "label": "A"})), Some("in:1"));
        assert_eq!(o.state.active.as_ref().unwrap().count, 2);
        let o2 = Owner::open(dir.clone());
        let a = o2.state.active.clone().unwrap();
        // The restart is a record of its own, and the chain still holds.
        assert_eq!(a.count, 3);
        let text = o2.read_log();
        assert_eq!(rm::verify(&a, &rm::split_log(&text), &sha256), Ok(()));
        assert!(o2.once.contains("in:1"));
        let mut o3 = o2;
        o3.stop();
        assert!(!o3.log_file().exists());
        assert_eq!(Owner::open(dir.clone()).state.past.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
