//! The Verbatim Flow bridge (`flow-bridge.ts`, Windows only): one
//! long-lived Windows PowerShell running the desktop app's own helper
//! script (embedded here, written next to the app's data on first use),
//! spoken to in newline-delimited JSON, one request at a time. Requests run
//! on a background thread; the app polls for answers each frame. Elsewhere
//! every verb answers "windows-only" and nothing is started.

use std::sync::mpsc::{channel, Receiver, Sender};

use serde_json::{json, Value};

/// The desktop's helper (`apps/desktop/resources/flow/verbatim-flow.ps1`).
#[allow(dead_code)]
const SCRIPT: &str = include_str!("../../../../apps/desktop/resources/flow/verbatim-flow.ps1");

/// What a request was for, so the answer can be acted on.
#[derive(Clone, Debug)]
pub enum Purpose {
    Send(Vec<String>),
    Pull,
    Create,
    Start { silent: bool },
}

pub struct Bridge {
    tx: Sender<(Purpose, String, Value, bool)>,
    pub rx: Receiver<(Purpose, Value)>,
}

impl Bridge {
    pub fn new() -> Bridge {
        let (tx, req_rx) = channel::<(Purpose, String, Value, bool)>();
        let (resp_tx, rx) = channel();
        std::thread::Builder::new()
            .name("flow-bridge".into())
            .spawn(move || {
                let mut host = Host::default();
                while let Ok((purpose, verb, payload, force)) = req_rx.recv() {
                    let answer = host.run(&verb, payload, force);
                    if resp_tx.send((purpose, answer)).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Bridge { tx, rx }
    }

    pub fn request(&self, purpose: Purpose, force: bool) {
        let (verb, payload) = match &purpose {
            Purpose::Send(cells) => ("send", json!({ "cells": cells })),
            Purpose::Pull => ("pull", Value::Null),
            Purpose::Create => ("create", json!({})),
            Purpose::Start { .. } => ("ping", Value::Null),
        };
        let _ = self.tx.send((purpose, verb.into(), payload, force));
    }
}

#[derive(Default)]
struct Host {
    #[cfg(windows)]
    proc: Option<(std::process::Child, std::process::ChildStdin, Receiver<String>)>,
    next_id: u64,
}

impl Host {
    #[cfg(not(windows))]
    fn run(&mut self, _verb: &str, _payload: Value, _force: bool) -> Value {
        self.next_id += 1;
        json!({ "ok": false, "available": false, "error": "windows-only" })
    }

    #[cfg(windows)]
    fn run(&mut self, verb: &str, payload: Value, force: bool) -> Value {
        use std::io::Write;
        if self.proc.is_none() && !self.start() {
            return json!({ "ok": false, "error": "powershell-unavailable" });
        }
        self.next_id += 1;
        let mut req = json!({ "id": self.next_id, "verb": verb });
        if !payload.is_null() {
            req["payload"] = payload;
        }
        if force {
            req["force"] = json!(true);
        }
        let (_, stdin, lines) = self.proc.as_mut().unwrap();
        if writeln!(stdin, "{req}").and_then(|_| stdin.flush()).is_err() {
            self.teardown();
            return json!({ "ok": false, "error": "flow host write failed" });
        }
        // REQUEST_TIMEOUT_MS: a wedged host (a modal stuck in Excel) is torn
        // down; the next request starts a clean one.
        loop {
            match lines.recv_timeout(std::time::Duration::from_secs(20)) {
                Ok(line) if line.trim().is_empty() => continue,
                Ok(line) => {
                    return serde_json::from_str(line.trim()).unwrap_or_else(|_| json!({ "ok": false, "error": format!("bad helper output: {}", line.chars().take(200).collect::<String>()) }))
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    self.teardown();
                    return json!({ "ok": false, "error": "flow host timed out" });
                }
                Err(_) => {
                    self.teardown();
                    return json!({ "ok": false, "error": "flow host exited" });
                }
            }
        }
    }

    #[cfg(windows)]
    fn start(&mut self) -> bool {
        use std::io::BufRead;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let Some(dir) = eframe::storage_dir("CardMirror") else { return false };
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("verbatim-flow.ps1");
        if std::fs::read_to_string(&script).ok().as_deref() != Some(SCRIPT) && std::fs::write(&script, SCRIPT).is_err() {
            return false;
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(mut child) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        else {
            return false;
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return false };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        self.proc = Some((child, stdin, rx));
        true
    }

    #[cfg(windows)]
    fn teardown(&mut self) {
        if let Some((mut c, _, _)) = self.proc.take() {
            let _ = c.kill();
        }
    }
}

#[cfg(windows)]
impl Drop for Host {
    fn drop(&mut self) {
        self.teardown();
    }
}
