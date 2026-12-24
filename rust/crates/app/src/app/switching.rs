//! Moving between the Electron app and this one. That app's Settings →
//! General → CardMirror Native closes it and opens this one, leaving a note
//! in this app's folder (`writeHandoff` in its `native-switch.ts`): its
//! settings, the documents that were open and where that app is. Going back
//! closes this app and opens that one with the documents open here.

use std::path::{Path, PathBuf};
use std::process::Command;

use eframe::egui::{self, RichText};
use serde_json::{json, Map, Value};

use super::{App, Settings};
use crate::chrome;

const HANDOFF: &str = "switch-from-electron.json";
/// Where the Electron app is, kept for going back.
const CAME_FROM: &str = "switched-from.json";
const ELECTRON_BUNDLE_ID: &str = "com.cardmirror.app";
const DOWNLOAD: &str = "https://github.com/BlueCheeseburger/cardmirror/releases/latest";
/// Documents left behind longer ago than this aren't what the person was just
/// working on (this app didn't open when it was meant to).
const FRESH_MS: i64 = 10 * 60 * 1000;

#[derive(Default)]
pub struct Switching {
    /// "You're now in CardMirror Native" is showing.
    welcome: bool,
    /// The switch brought settings.
    copied: bool,
    /// "Go back to CardMirror?" is showing.
    ask: bool,
    /// Open this app once everything here has closed.
    back_to: Option<PathBuf>,
    /// The app to go back to, looked for once.
    found: Option<Option<PathBuf>>,
    had_focus: bool,
}

/// What the Electron app left for this one.
#[derive(Debug, Default, PartialEq)]
pub struct Handoff {
    settings: Option<Map<String, Value>>,
    pub files: Vec<PathBuf>,
    /// The first switch on this computer.
    first: bool,
}

/// Take the note, if there is one, and remember where it came from.
pub fn take(dir: &Path, now: i64) -> Option<Handoff> {
    let file = dir.join(HANDOFF);
    let raw = std::fs::read(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let mut h = Handoff { first: !dir.join(CAME_FROM).exists(), ..Default::default() };
    if let Some(app) = v["app"].as_str().filter(|a| !a.is_empty()) {
        let _ = std::fs::write(dir.join(CAME_FROM), json!({ "app": app }).to_string());
    }
    h.settings = v["settings"].as_object().cloned();
    let age = now - v["at"].as_f64().unwrap_or(0.0) as i64;
    if (-FRESH_MS..FRESH_MS).contains(&age) {
        h.files = v["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).filter(|p| p.is_file()).collect();
    }
    Some(h)
}

fn take_ours() -> Option<Handoff> {
    take(&crate::shared::own_dir()?, crate::reading::now_ms() as i64)
}

/// The Electron app: where the last switch came from, else its usual place.
fn find_electron(dir: Option<&Path>) -> Option<PathBuf> {
    let noted = dir
        .and_then(|d| std::fs::read(d.join(CAME_FROM)).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["app"].as_str().map(PathBuf::from));
    let mut places: Vec<PathBuf> = noted.into_iter().collect();
    if cfg!(target_os = "macos") {
        places.push("/Applications/CardMirror.app".into());
        places.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join("Applications/CardMirror.app")));
    }
    places.into_iter().find(|p| is_electron(p))
}

fn is_electron(p: &Path) -> bool {
    if cfg!(target_os = "macos") {
        let info = p.join("Contents/Info.plist");
        info.is_file()
            && Command::new("/usr/bin/plutil")
                .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
                .arg(info)
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == ELECTRON_BUNDLE_ID)
    } else {
        p.is_file()
    }
}

/// Quoted for a shell script.
fn shq(p: &str) -> String {
    format!("'{}'", p.replace('\'', r"'\''"))
}

/// Quoted for PowerShell.
fn psq(p: &str) -> String {
    format!("'{}'", p.replace('\'', "''"))
}

/// Run in the background: waits for process `pid` to be gone, then opens
/// `app` with `files` (or, if it can't be opened, `this` one again).
fn launch_command(os: &str, pid: u32, app: &str, files: &[String], this: &str) -> (&'static str, Vec<String>) {
    if os == "windows" {
        // Each argument is quoted: Start-Process joins them with spaces. A
        // Windows path has no quotes in it.
        let args = files.iter().map(|f| psq(&format!("\"{f}\""))).collect::<Vec<_>>().join(",");
        let args = if args.is_empty() { String::new() } else { format!(" -ArgumentList {args}") };
        let script = format!(
            "Wait-Process -Id {pid} -Timeout 300 -ErrorAction SilentlyContinue; if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 1 }}; try {{ Start-Process -FilePath {}{args} -ErrorAction Stop }} catch {{ Start-Process -FilePath {} }}",
            psq(app),
            psq(this)
        );
        return ("powershell", ["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script].map(String::from).to_vec());
    }
    let wait = format!("for _ in $(seq 1 600); do kill -0 {pid} 2>/dev/null || break; sleep 0.5; done; kill -0 {pid} 2>/dev/null && exit 1; ");
    let files: String = files.iter().map(|f| format!(" {}", shq(f))).collect();
    let (app, this) = (shq(app), shq(this));
    let run = if os == "macos" {
        format!("open -a {app}{files} || open {this}")
    } else {
        // This AppImage's own surroundings aren't the other's. Without FUSE an
        // AppImage can still unpack itself and run.
        format!("unset APPDIR APPIMAGE ARGV0 OWD; ldconfig -p 2>/dev/null | grep -q libfuse.so.2 || export APPIMAGE_EXTRACT_AND_RUN=1; if [ -x {app} ]; then exec {app}{files}; else exec {this}; fi")
    };
    ("/bin/bash", vec!["-c".into(), wait + &run])
}

fn open_after_exit(app: &Path, files: &[PathBuf]) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let this = if cfg!(target_os = "macos") {
        exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).unwrap_or(&exe).to_path_buf()
    } else {
        std::env::var_os("APPIMAGE").map(PathBuf::from).unwrap_or(exe)
    };
    let files: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    let (cmd, args) = launch_command(std::env::consts::OS, std::process::id(), &app.to_string_lossy(), &files, &this.to_string_lossy());
    let mut c = Command::new(cmd);
    c.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        // Its own group: closing a terminal this app was started from leaves it be.
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.spawn().map(|_| ())
}

impl Switching {
    /// As the app starts: the note's settings go over `settings` before
    /// anything is made from them. Returns the documents to open.
    pub fn start(&mut self, settings: &mut Settings) -> Vec<PathBuf> {
        let Some(h) = take_ours() else { return Vec::new() };
        if let Some(map) = &h.settings {
            super::electron_settings::apply(map, settings);
        }
        (self.welcome, self.copied) = (h.first, h.settings.is_some());
        h.files
    }
}

impl App {
    /// Once a frame: a note that came while this app was open already, the
    /// questions, and going back.
    pub(super) fn switching_step(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)));
        if focused && !self.switching.had_focus {
            if let Some(h) = take_ours() {
                let came_with = h.settings.is_some();
                if let Some(map) = &h.settings {
                    super::electron_settings::apply(map, &mut self.settings);
                    self.settings_replaced(ctx);
                }
                for f in h.files {
                    if super::is_flow_file(&f) {
                        self.open_flow_path(&f);
                    } else {
                        self.open_picked(&f);
                    }
                }
                self.switching.welcome |= h.first;
                self.switching.copied = came_with;
                self.switching.found = None;
            }
        }
        self.switching.had_focus = focused;

        if self.switching.welcome {
            let what = if self.switching.copied { "settings and open documents" } else { "open documents" };
            let detail = &format!("Your {what} came with you. To go back, open Settings \u{2192} General \u{2192} CardMirror Native.");
            match chrome::ask(ctx, "native-welcome", "You\u{2019}re now in CardMirror Native", detail, &[("Got it", "Start using Native"), ("Go back", "Return to CardMirror now")], "") {
                Some(Some(1)) => {
                    self.switching.welcome = false;
                    self.go_back(ctx);
                }
                Some(_) => self.switching.welcome = false,
                None => {}
            }
        } else if self.switching.ask {
            let detail = "You\u{2019}ll be asked about unsaved changes, and your open documents reopen there. Settings you changed in Native stay in Native. Native stays installed, so switching again won\u{2019}t need a download.";
            if let Some(pick) = chrome::ask(ctx, "native-back", "Go back to CardMirror?", detail, &[("Go back", "Closes Native and opens CardMirror")], "Cancel") {
                self.switching.ask = false;
                if pick.is_some() {
                    self.go_back(ctx);
                }
            }
        }
        // Someone chose to stay when asked about a document.
        if !self.quitting {
            self.switching.back_to = None;
        }
    }

    fn electron_app(&mut self) -> Option<PathBuf> {
        self.switching.found.get_or_insert_with(|| find_electron(crate::shared::own_dir().as_deref())).clone()
    }

    fn go_back(&mut self, ctx: &egui::Context) {
        // It may have been moved or removed since it was found.
        self.switching.found = None;
        let Some(app) = self.electron_app() else {
            self.problem("Couldn\u{2019}t go back", "CardMirror isn\u{2019}t where it was. Open it yourself, or download it from Settings \u{2192} General \u{2192} CardMirror Native.");
            return;
        };
        self.show_settings = false;
        self.switching.back_to = Some(app);
        self.request_quit(ctx);
    }

    /// Everything is closed and saved: hand over.
    pub(super) fn switching_on_exit(&mut self) {
        let Some(app) = self.switching.back_to.take().filter(|_| self.quit_ok) else { return };
        let mut files: Vec<PathBuf> = Vec::new();
        for p in self.all_tabs().filter_map(|t| t.path.clone()).chain(self.flows.saved_file()) {
            if p.is_file() && !files.contains(&p) {
                files.push(p);
            }
        }
        if let Err(e) = open_after_exit(&app, &files) {
            eprintln!("switch back: {e}");
        }
    }

    /// Settings → General → CardMirror Native.
    pub(super) fn switching_section(&mut self, ui: &mut egui::Ui) {
        let t = chrome::tokens_ui(ui);
        let has = self.electron_app().is_some();
        let line = if has {
            "You\u{2019}re using the preview of CardMirror Native. The regular CardMirror app is still installed."
        } else {
            "You\u{2019}re using the preview of CardMirror Native. The regular CardMirror app isn\u{2019}t on this computer, or hasn\u{2019}t been switched from yet."
        };
        let mut clicked = false;
        let mut button = |ui: &mut egui::Ui| clicked = ui.button(if has { "Go back to CardMirror\u{2026}" } else { "Download CardMirror" }).clicked();
        if chrome::settings_query(ui.ctx()).is_empty() {
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(line).size(13.6).color(t.text)).wrap());
            ui.add_space(4.0);
            ui.horizontal(button);
            ui.add_space(12.0);
        } else {
            // Search finds rows.
            chrome::setting_row(ui, "Go back to CardMirror", Some(line), &mut button);
        }
        if clicked && has {
            self.switching.ask = true;
        } else if clicked {
            ui.ctx().open_url(egui::OpenUrl::new_tab(DOWNLOAD));
        }
    }

    /// For the test driver.
    pub(super) fn show_switching(&mut self, what: &str) {
        (self.switching.welcome, self.switching.copied) = (what == "welcome", true);
        self.switching.ask = what == "back";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-switch-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_note_is_taken_once() {
        let d = dir("take");
        let doc = d.join("it's a doc.docx");
        std::fs::write(&doc, "x").unwrap();
        let note = |at: i64| std::fs::write(d.join(HANDOFF), json!({"version": 1, "at": at, "app": "/x/CardMirror.app", "settings": {"theme": "dark"}, "files": [doc, "/gone.docx"]}).to_string()).unwrap();
        note(1_000_000);
        let h = take(&d, 1_005_000).unwrap();
        assert_eq!((h.files.as_slice(), h.first), ([doc.clone()].as_slice(), true));
        assert_eq!(h.settings.unwrap()["theme"], "dark");
        assert_eq!(take(&d, 1_005_000), None, "gone once read");
        // Left behind yesterday: the settings still count, the documents don't.
        note(1_000_000);
        let h = take(&d, 1_000_000 + 24 * 3600 * 1000).unwrap();
        assert!(h.files.is_empty() && h.settings.is_some() && !h.first);
        std::fs::write(d.join(HANDOFF), "{ half a").unwrap();
        assert_eq!(take(&d, 0), None);
        assert!(!d.join(HANDOFF).exists(), "one that can't be read doesn't stay");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The real script, with stand-ins for `open` and the apps.
    #[cfg(unix)]
    #[test]
    fn the_other_app_opens_once_this_one_is_gone() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("wait");
        let script = |name: &str, body: String| {
            let p = d.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p.to_string_lossy().into_owned()
        };
        let log = d.join("log");
        let say = |who: &str| format!("for a in {who} \"$@\"; do echo \"$a\" >> '{}'; done\n", log.display());
        script("open", say("open"));
        let other = script("Card Mirror's", say("other"));
        let this = script("this", say("this"));
        let files = ["/a b/it's.docx".to_string(), "/c.cmir".to_string()];
        let path = format!("{}:{}", d.display(), std::env::var("PATH").unwrap());
        for (os, want) in [("macos", vec!["open", "-a", &other, &files[0], &files[1]]), ("linux", vec!["other", &files[0], &files[1]])] {
            let _ = std::fs::remove_file(&log);
            let mut old = Command::new("sleep").arg("30").spawn().unwrap();
            let (cmd, args) = launch_command(os, old.id(), &other, &files, &this);
            let mut run = Command::new(cmd).args(args).env("PATH", &path).spawn().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(700));
            assert!(!log.exists(), "{os}: it waits");
            old.kill().unwrap();
            old.wait().unwrap();
            run.wait().unwrap();
            assert_eq!(std::fs::read_to_string(&log).unwrap().lines().collect::<Vec<_>>(), want, "{os}");
        }
        // The other app is gone: this one comes back.
        let _ = std::fs::remove_file(&log);
        let (cmd, args) = launch_command("linux", 999_999, "/nowhere/CardMirror.AppImage", &files, &this);
        Command::new(cmd).args(args).env("PATH", &path).status().unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "this");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn windows_paths_stay_whole() {
        let (cmd, args) = launch_command("windows", 7, r"C:\Kim's\CardMirror.exe", &[r"C:\a b\c.docx".into(), r"C:\d.docx".into()], r"C:\n.exe");
        assert_eq!(cmd, "powershell");
        let s = args.last().unwrap();
        assert!(s.contains(r#"Start-Process -FilePath 'C:\Kim''s\CardMirror.exe' -ArgumentList '"C:\a b\c.docx"','"C:\d.docx"' -ErrorAction Stop"#), "{s}");
        let (_, args) = launch_command("windows", 7, r"C:\e.exe", &[], r"C:\n.exe");
        assert!(!args.last().unwrap().contains("ArgumentList"));
    }
}
