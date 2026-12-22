//! Auto-update (`main.ts`' electron-updater flow, `auto-check-schedule.ts`).
//! A silent check at launch and every 15 minutes while the app has focus puts
//! a chip in the status bar; the manual check (Settings → Updates) says what it
//! found. An update is only installed from here when its release publishes a
//! SHA-256: the installer is downloaded, hashed while it streams and compared.
//! It then replaces the app when that quits (`selfupdate`), or is opened where
//! the app can't replace itself.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cardmirror_core::update::{self, Update};
use eframe::egui::{self, RichText};
use semver::Version;
use sha2::{Digest, Sha256};

use crate::{chrome, dlg};

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Checking,
    /// Checked and nothing newer.
    Latest,
    Available(Box<Update>),
    /// Downloading the installer (percent).
    Downloading(f32),
    /// Downloaded and verified: an installer to open.
    Ready(PathBuf),
    /// Ready to take the app's place when it quits.
    Staged(crate::selfupdate::Staged, Version),
    Error(String),
}

struct Shared {
    phase: Phase,
    /// A manual check found an update: open the dialog once.
    pop_dialog: bool,
}

pub struct Updater {
    shared: Arc<Mutex<Shared>>,
    last_check_ms: Option<u64>,
    pub dialog_open: bool,
    /// What the last manual check said, for Settings.
    manual_said: Option<String>,
    /// The update a failed download came from (to offer it again).
    last_update: Option<Box<Update>>,
    /// "Restart to install" was clicked: open the app again after.
    restart: bool,
}

impl Default for Updater {
    fn default() -> Self {
        Updater { shared: Arc::new(Mutex::new(Shared { phase: Phase::Idle, pop_dialog: false })), last_check_ms: None, dialog_open: false, manual_said: None, last_update: None, restart: false }
    }
}

/// The feed to read: `CARDMIRROR_UPDATE_FEED` (tests, mirrors) else GitHub.
fn feed_url() -> String {
    std::env::var("CARDMIRROR_UPDATE_FEED").unwrap_or_else(|_| update::DEFAULT_FEED.to_string())
}

/// Update checks run in packaged builds; a development build only with a feed
/// set (`runUpdateCheck` is a no-op unless packaged).
fn active() -> bool {
    !cfg!(debug_assertions) || std::env::var_os("CARDMIRROR_UPDATE_FEED").is_some()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(std::time::Duration::from_secs(15)).timeout(std::time::Duration::from_secs(600)).build()
}

fn user_agent() -> String {
    format!("CardMirror-Native/{}", crate::app::APP_VERSION)
}

/// An asset is fetched over https (plain http only to this computer, for tests).
fn url_ok(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost")
}

/// Read the Releases list and say what is newer than `current`.
pub fn fetch_update(agent: &ureq::Agent, feed: &str, current: &Version, os: &str, arch: &str) -> Result<Option<Update>, String> {
    let resp = agent.get(feed).set("User-Agent", &user_agent()).set("Accept", "application/vnd.github+json").call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("the update server answered {code}"),
        other => other.to_string(),
    })?;
    let releases: Vec<update::Release> = resp.into_json().map_err(|e| format!("couldn't read the release list: {e}"))?;
    Ok(update::latest(&releases, current, os, arch))
}

/// Download `u`'s installer into `dir`, check it against the published SHA-256
/// (a wrong or missing one throws it away), and return where it is.
pub fn download_installer(agent: &ureq::Agent, u: &Update, dir: &Path, progress: &dyn Fn(f32)) -> Result<PathBuf, String> {
    use std::io::{Read, Write};
    let installer = u.installer.as_ref().ok_or("this release has no installer for this computer")?;
    let sums = u.checksum.as_ref().ok_or("this release publishes no SHA-256 for its installer, so it can't be installed from here")?;
    if !url_ok(&installer.browser_download_url) || !url_ok(&sums.browser_download_url) {
        return Err("the release points somewhere that isn't https".into());
    }
    // The name is used on disk: only its last part.
    let name = Path::new(&installer.name).file_name().and_then(|n| n.to_str()).ok_or("the installer has no usable name")?.to_string();
    let mut text = String::new();
    agent.get(&sums.browser_download_url).set("User-Agent", &user_agent()).call().map_err(|e| e.to_string())?.into_reader().take(1 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
    let want = update::expected_sha256(&text, &installer.name).ok_or("couldn't find the installer's SHA-256 in the checksum file")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&name);
    let part = dir.join(format!("{name}.part"));
    let resp = agent.get(&installer.browser_download_url).set("User-Agent", &user_agent()).call().map_err(|e| e.to_string())?;
    let total: f32 = resp.header("content-length").and_then(|l| l.parse().ok()).unwrap_or(installer.size as f32);
    let mut body = resp.into_reader();
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0f32;
    loop {
        let n = body.read(&mut buf).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as f32;
        progress(if total > 0.0 { (got / total * 100.0).min(100.0) } else { 0.0 });
    }
    drop(out);
    let have: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if have != want {
        let _ = std::fs::remove_file(&part);
        return Err("the download didn't match its published SHA-256, so it was thrown away".into());
    }
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Open a downloaded installer the way the system does: run an .exe or an
/// AppImage, mount a .dmg, hand a .deb to the package installer.
pub fn open_installer(path: &Path) -> Result<(), String> {
    use std::process::Command;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let started = if cfg!(target_os = "windows") {
        Command::new("cmd").arg("/C").arg("start").arg("").arg(path).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(path).spawn()
    } else if ext == "appimage" {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
        Command::new(path).spawn()
    } else {
        Command::new("xdg-open").arg(path).spawn()
    };
    started.map(|_| ()).map_err(|e| e.to_string())
}

/// Epoch milliseconds.
fn now_ms() -> u64 {
    crate::reading::now_ms().max(0) as u64
}

fn updates_dir() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("updates"))
}

impl Updater {
    pub fn phase(&self) -> Phase {
        self.shared.lock().unwrap().phase.clone()
    }

    fn busy(&self) -> bool {
        matches!(self.phase(), Phase::Checking | Phase::Downloading(_))
    }

    /// Start a check; a manual one says what it found.
    pub fn check(&mut self, manual: bool, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        if !active() {
            if manual {
                self.manual_said = Some("Update checks are only active in packaged builds.".into());
            }
            return;
        }
        self.last_check_ms = Some(now_ms());
        if manual {
            self.manual_said = None;
        }
        // A waiting update stays waiting while a manual check looks again.
        let staged = matches!(self.phase(), Phase::Staged(..));
        let keep = staged || matches!(self.phase(), Phase::Available(_) | Phase::Ready(_));
        if !keep {
            self.shared.lock().unwrap().phase = Phase::Checking;
        }
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let current = Version::parse(crate::app::APP_VERSION).unwrap_or_else(|_| Version::new(0, 0, 0));
            let r = fetch_update(&agent(), &feed_url(), &current, std::env::consts::OS, std::env::consts::ARCH);
            let mut s = shared.lock().unwrap();
            match r {
                // One that is ready to install stays; the next is found after it.
                Ok(Some(_)) if staged => s.pop_dialog = manual,
                Ok(Some(u)) => {
                    s.phase = Phase::Available(Box::new(u));
                    s.pop_dialog = manual;
                }
                Ok(None) => {
                    if !keep {
                        s.phase = Phase::Latest;
                    }
                }
                Err(e) => {
                    // An automatic check that fails says nothing (offline at boot is common).
                    s.phase = if manual { Phase::Error(e) } else if keep { s.phase.clone() } else { Phase::Idle };
                }
            }
            drop(s);
            ctx.request_repaint();
        });
    }

    /// The silent checks: at launch, then about every 15 minutes while the app
    /// has focus, never with an update already waiting or checks paused.
    pub fn tick(&mut self, ctx: &egui::Context, auto_on: bool, paused_until_ms: u64) {
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(400));
            return;
        }
        let now = now_ms();
        if !auto_on || now < paused_until_ms || !active() || !ctx.input(|i| i.focused) {
            return;
        }
        let pending = matches!(self.phase(), Phase::Available(_) | Phase::Ready(_) | Phase::Downloading(_) | Phase::Staged(..));
        if update::auto_check_due(now, self.last_check_ms, pending) {
            self.check(false, ctx);
        }
    }

    /// Download the waiting update's installer.
    pub fn download(&mut self, ctx: &egui::Context) {
        let Phase::Available(u) = self.phase() else { return };
        let Some(dir) = updates_dir() else {
            self.shared.lock().unwrap().phase = Phase::Error("no folder to download into".into());
            return;
        };
        self.last_update = Some(u.clone());
        self.shared.lock().unwrap().phase = Phase::Downloading(0.0);
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let progress = |p: f32| {
                shared.lock().unwrap().phase = Phase::Downloading(p);
                ctx.request_repaint();
            };
            let r = download_installer(&agent(), &u, &dir, &progress);
            let phase = match r {
                Ok(p) => match crate::selfupdate::stage(&p) {
                    Ok(Some(s)) => Phase::Staged(s, u.version.clone()),
                    Ok(None) => Phase::Ready(p),
                    Err(e) => {
                        eprintln!("update: {e}; opening the installer instead");
                        Phase::Ready(p)
                    }
                },
                Err(e) => Phase::Error(e),
            };
            shared.lock().unwrap().phase = phase;
            ctx.request_repaint();
        });
    }

    pub fn restart_now(&mut self) {
        self.restart = true;
    }

    /// "Restart to install" was clicked: the app should quit (`request_quit`).
    pub fn wants_restart(&self) -> bool {
        self.restart
    }

    /// The person stayed (an unsaved document): it installs on a later quit.
    pub fn keep_running(&mut self) {
        self.restart = false;
    }

    /// The app is exiting, everything saved: install what is waiting.
    pub fn on_exit(&mut self) {
        if let Phase::Staged(s, _) = self.phase() {
            if let Err(e) = crate::selfupdate::apply(&s, self.restart) {
                eprintln!("update: {e}");
            }
        }
    }

    /// The status-bar chip.
    pub fn chip(&mut self, ui: &mut egui::Ui) {
        match self.phase() {
            Phase::Available(u) => {
                ui.separator();
                if ui.button(RichText::new(format!("Update {} available", u.version)).strong()).on_hover_text("Click to see what's new and install it").clicked() {
                    self.dialog_open = true;
                }
            }
            Phase::Downloading(p) => {
                ui.separator();
                ui.label(format!("Downloading update… {p:.0}%"));
            }
            Phase::Staged(_, v) => {
                ui.separator();
                if ui.button(RichText::new(format!("Update {v} ready \u{2014} restart to install")).strong()).on_hover_text("Restart CardMirror now to finish installing the update").clicked() {
                    self.restart_now();
                }
            }
            Phase::Ready(_) => {
                ui.separator();
                if ui.button(RichText::new("Update downloaded — open installer").strong()).clicked() {
                    self.dialog_open = true;
                }
            }
            _ => {}
        }
    }

    /// For the test driver: the dialog in one of its states.
    pub fn show_sample(&mut self, what: &str) {
        let asset = || update::Asset { name: "a.dmg".into(), browser_download_url: String::new(), size: 1 };
        self.shared.lock().unwrap().phase = match what {
            "update-busy" => Phase::Downloading(42.0),
            "update-error" => Phase::Error("The download stopped halfway.".into()),
            _ => Phase::Available(Box::new(Update {
                version: Version::new(9, 0, 0),
                tag: String::new(),
                notes: "### Added\n\n- **The Inbox has filters.** Pick a sender, a date or a tag, and the list shows only those messages.\n- **Tick several messages** to archive them at once.\n\n### Fixed\n\n- **The page jumped.** It stays where you left it now.".into(),
                page: String::new(),
                installer: Some(asset()),
                checksum: Some(asset()),
            })),
        };
        self.dialog_open = true;
    }

    /// The "Update available" dialog (drawn in the window that has the app's dialogs).
    pub fn dialog(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.shared.lock().unwrap().pop_dialog) {
            self.dialog_open = true;
        }
        if !self.dialog_open {
            return;
        }
        let phase = self.phase();
        let mut act: Option<&str> = None;
        let title = match &phase {
            Phase::Available(u) => format!("CardMirror Native {} is available", u.version),
            Phase::Downloading(_) => "Downloading the update".to_string(),
            Phase::Staged(_, v) => format!("CardMirror Native {v} is ready"),
            Phase::Ready(_) => "The update is downloaded".to_string(),
            Phase::Error(_) => "Couldn\u{2019}t finish the update".to_string(),
            _ => "No update is waiting".to_string(),
        };
        let ((), open) = dlg::bulk(ctx, "update", &title, 460.0, |ui| match &phase {
            Phase::Available(u) => {
                dlg::blurb(ui, &format!("You have {}.", crate::app::APP_VERSION));
                if !u.notes.trim().is_empty() {
                    notes_box(ui, &u.notes);
                }
                let can = u.installer.is_some() && u.checksum.is_some();
                dlg::text(ui, match (&u.installer, &u.checksum) {
                    (Some(_), Some(_)) => "The download is checked against the SHA-256 the release publishes. Then restart to install it, or it installs the next time you quit.",
                    (Some(_), None) => "This release publishes no SHA-256 for its installer, so it can't be installed from here. Download it from the release page.",
                    (None, _) => "This release has no installer for this computer yet.",
                });
                dlg::footer(ui, |ui| {
                    if can && dlg::primary(ui, "Download update", true, false).clicked() {
                        act = Some("download");
                    }
                    if dlg::btn(ui, "Open release page").clicked() {
                        act = Some("page");
                    }
                });
            }
            Phase::Downloading(p) => {
                dlg::progress(ui, *p / 100.0);
                dlg::blurb(ui, &format!("Downloading… {p:.0}%"));
            }
            Phase::Staged(..) => {
                dlg::text(ui, "It installs when you quit. Restart to do it now; you'll be asked about unsaved changes first.");
                dlg::footer(ui, |ui| {
                    if dlg::primary(ui, "Restart now", true, false).clicked() {
                        act = Some("restart");
                    }
                });
            }
            Phase::Ready(path) => {
                dlg::text(ui, "The installer is downloaded and matches its published SHA-256.");
                dlg::blurb(ui, &path.display().to_string());
                dlg::footer(ui, |ui| {
                    if dlg::primary(ui, "Open installer", true, false).clicked() {
                        act = Some("open");
                    }
                    if dlg::btn(ui, "Show in folder").clicked() {
                        act = Some("folder");
                    }
                });
            }
            Phase::Error(e) => {
                dlg::error(ui, e);
                dlg::footer(ui, |ui| {
                    if self.last_update.is_some() && dlg::primary(ui, "Try again", true, false).clicked() {
                        act = Some("retry");
                    }
                    if dlg::btn(ui, "Open release page").clicked() {
                        act = Some("page");
                    }
                });
            }
            _ => dlg::text(ui, "You have the latest version."),
        });
        match act {
            Some("download") => self.download(ctx),
            Some("page") => {
                let url = match &phase {
                    Phase::Available(u) => u.page.clone(),
                    _ => update::RELEASES_URL.to_string(),
                };
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            Some("restart") => {
                self.restart_now();
                self.dialog_open = false;
            }
            Some("open") => {
                if let Phase::Ready(p) = &phase {
                    if let Err(e) = open_installer(p) {
                        self.shared.lock().unwrap().phase = Phase::Error(format!("couldn't open the installer: {e}"));
                    }
                }
            }
            Some("folder") => {
                if let Phase::Ready(p) = &phase {
                    if let Some(d) = p.parent() {
                        ctx.open_url(egui::OpenUrl::new_tab(format!("file://{}", d.display())));
                    }
                }
            }
            Some("retry") => {
                if let Some(u) = self.last_update.clone() {
                    self.shared.lock().unwrap().phase = Phase::Available(u);
                    self.download(ctx);
                }
            }
            _ => {}
        }
        if !open {
            self.dialog_open = false;
        }
    }

    /// Settings → Updates.
    pub fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, no_auto: &mut bool, paused_until_ms: &mut u64) {
        // The desktop's "About this install" update controls.
        let mut on = !*no_auto;
        if ui.checkbox(&mut on, "Check for updates automatically").on_hover_text("A silent check at launch and about every 15 minutes while the app has focus; an update found shows as a chip in the status bar.").changed() {
            *no_auto = !on;
        }
        ui.horizontal(|ui| {
            let busy = self.busy();
            if ui.add_enabled(!busy, egui::Button::new("Check for updates")).on_hover_text("Always works, even with automatic checks off or paused").clicked() {
                self.check(true, ctx);
            }
            if ui.button("What\u{2019}s new").clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(update::RELEASES_URL));
            }
        });
        let said = match self.phase() {
            Phase::Checking => Some("Checking\u{2026}".to_string()),
            Phase::Latest if self.manual_said.is_none() => Some(format!("You're on the latest version ({}).", crate::app::APP_VERSION)),
            Phase::Available(u) => Some(format!("{} is available \u{2014} click the Update chip in the status bar.", u.version)),
            Phase::Staged(_, v) => Some(format!("{v} is ready \u{2014} click the Update chip in the status bar to restart, or it installs when you quit.")),
            Phase::Error(e) => Some(format!("Couldn't check for updates: {e}. You can get the latest build from {}", update::RELEASES_URL)),
            _ => self.manual_said.clone(),
        };
        if let Some(s) = said {
            ui.label(RichText::new(s).size(13.6));
        }
        let now = now_ms();
        ui.add_space(4.0);
        if now < *paused_until_ms {
            ui.label(RichText::new("Automatic checks are paused for a week (tournament mode).").size(13.6));
            if ui.button("Resume update checks").clicked() {
                *paused_until_ms = 0;
            }
        } else {
            ui.label(RichText::new("Going to a tournament? Pausing stops automatic update checks and downloads; manual checks still work.").size(13.6));
            if ui.button("Pause update checks for 1 week").clicked() {
                *paused_until_ms = now + update::PAUSE_MS;
            }
        }
    }
}

/// Release notes as plain text: the markdown's marks dropped, bullets kept.
#[derive(Debug, PartialEq)]
enum NoteLine {
    Heading(String),
    /// Whether it is a bullet, and its pieces: every second one is bold.
    Text(bool, Vec<String>),
}

fn note_lines(md: &str) -> Vec<NoteLine> {
    md.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("<!--"))
        .map(|l| {
            if l.starts_with('#') {
                return NoteLine::Heading(l.trim_start_matches('#').trim().to_string());
            }
            let rest = l.strip_prefix("- ").or_else(|| l.strip_prefix("* "));
            NoteLine::Text(rest.is_some(), rest.unwrap_or(l).replace('`', "").split("**").map(str::to_string).collect())
        })
        .collect()
}

/// A release's notes: headings as small capitals, bullets with a hanging
/// indent, a bullet's bold lead kept bold.
fn notes_box(ui: &mut egui::Ui, md: &str) {
    let t = chrome::tokens_ui(ui);
    egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0_f32, t.border_soft)).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for l in note_lines(md) {
                let (bullet, parts) = match l {
                    NoteLine::Heading(h) => {
                        ui.add_space(3.0);
                        ui.label(chrome::css_job(&h.to_uppercase(), 11.2, chrome::bold_family(), t.text_muted, 0.5, 400.0));
                        continue;
                    }
                    NoteLine::Text(bullet, parts) => (bullet, parts),
                };
                let mut job = egui::text::LayoutJob::default();
                for (i, part) in parts.iter().enumerate() {
                    let family = if i % 2 == 1 { chrome::bold_family() } else { egui::FontFamily::Proportional };
                    job.append(part, 0.0, egui::TextFormat { font_id: egui::FontId::new(12.8, family), color: t.text, line_height: Some(18.0), ..Default::default() });
                }
                ui.horizontal_top(|ui| {
                    if bullet {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new("•").size(12.8).color(t.text_muted));
                    }
                    ui.add(egui::Label::new(job).wrap());
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A one-thread HTTP server over fixed paths: path -> body.
    fn serve(files: Vec<(String, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                match files.iter().find(|f| f.0 == path) {
                    Some((_, body)) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        base
    }

    /// No proxy: ureq ignores NO_PROXY, and these talk to this computer.
    fn agent() -> ureq::Agent {
        ureq::AgentBuilder::new().build()
    }

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn feed(base: &str, tag: &str, assets: &[&str]) -> Vec<u8> {
        let assets: Vec<_> = assets.iter().map(|n| serde_json::json!({"name": n, "browser_download_url": format!("{base}/{n}"), "size": 0})).collect();
        serde_json::to_vec(&serde_json::json!([{"tag_name": tag, "name": tag, "body": "## New\n- **faster**", "draft": false, "prerelease": false, "html_url": format!("{base}/page"), "assets": assets}])).unwrap()
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-update-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_newer_release_is_found_downloaded_verified_and_kept() {
        let installer = b"pretend installer bytes ".repeat(5000);
        let name = "N_9.9.9_amd64.AppImage";
        let sums = format!("{}  {name}\n", sha(&installer));
        let server = serve(vec![(format!("/{name}"), installer.clone()), (format!("/{name}.sha256"), sums.into_bytes())]);
        let list = feed(&server, "native-v9.9.9", &[name, &format!("{name}.sha256")]);
        let server2 = serve(vec![("/feed".into(), list)]);

        let a = agent();
        let found = fetch_update(&a, &format!("{server2}/feed"), &Version::new(0, 1, 0), "linux", "x86_64").unwrap().expect("an update");
        assert_eq!(found.version, Version::new(9, 9, 9));
        assert_eq!(found.installer.as_ref().unwrap().name, name);
        assert!(found.checksum.is_some());
        assert!(found.notes.contains("faster"));

        let dir = tmp("ok");
        let last = Mutex::new(0f32);
        let path = download_installer(&a, &found, &dir, &|p| *last.lock().unwrap() = p).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), installer);
        assert!(*last.lock().unwrap() > 99.0, "progress reached the end");
        assert!(!dir.join(format!("{name}.part")).exists());
        // Nothing newer than what is running.
        assert!(fetch_update(&a, &format!("{server2}/feed"), &Version::new(9, 9, 9), "linux", "x86_64").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_doesnt_match_its_hash_is_thrown_away() {
        let installer = b"the real bytes".repeat(100);
        let name = "N_9.9.9_amd64.AppImage";
        let wrong = format!("{}  {name}\n", sha(b"something else entirely"));
        let server = serve(vec![(format!("/{name}"), installer), (format!("/{name}.sha256"), wrong.into_bytes())]);
        let list = feed(&server, "native-v9.9.9", &[name, &format!("{name}.sha256")]);
        let feed_server = serve(vec![("/feed".into(), list)]);
        let a = agent();
        let u = fetch_update(&a, &format!("{feed_server}/feed"), &Version::new(0, 1, 0), "linux", "x86_64").unwrap().unwrap();
        let dir = tmp("bad");
        let err = download_installer(&a, &u, &dir, &|_| {}).unwrap_err();
        assert!(err.contains("SHA-256") && err.contains("thrown away"), "{err}");
        // Neither the file nor its partial is left.
        assert!(std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_release_without_a_published_hash_is_not_installed() {
        let name = "N_9.9.9_amd64.AppImage";
        let server = serve(vec![(format!("/{name}"), b"bytes".to_vec())]);
        let list = feed(&server, "native-v9.9.9", &[name]);
        let feed_server = serve(vec![("/feed".into(), list)]);
        let a = agent();
        let u = fetch_update(&a, &format!("{feed_server}/feed"), &Version::new(0, 1, 0), "linux", "x86_64").unwrap().unwrap();
        assert!(u.installer.is_some() && u.checksum.is_none());
        let dir = tmp("nohash");
        let err = download_installer(&a, &u, &dir, &|_| {}).unwrap_err();
        assert!(err.contains("no SHA-256"), "{err}");
        assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().count() == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_checksum_file_that_doesnt_name_the_installer_is_refused() {
        let name = "N_9.9.9_amd64.AppImage";
        let sums = format!("{}  some-other-file.dmg\n", sha(b"x"));
        let server = serve(vec![(format!("/{name}"), b"x".to_vec()), ("/SHA256SUMS".into(), sums.into_bytes())]);
        let list = feed(&server, "native-v9.9.9", &[name, "SHA256SUMS"]);
        let feed_server = serve(vec![("/feed".into(), list)]);
        let a = agent();
        let u = fetch_update(&a, &format!("{feed_server}/feed"), &Version::new(0, 1, 0), "linux", "x86_64").unwrap().unwrap();
        let err = download_installer(&a, &u, &tmp("named"), &|_| {}).unwrap_err();
        assert!(err.contains("couldn't find"), "{err}");
    }

    #[test]
    fn a_missing_feed_is_an_error_not_a_panic() {
        let server = serve(vec![]);
        let err = fetch_update(&agent(), &format!("{server}/nope"), &Version::new(0, 1, 0), "linux", "x86_64").unwrap_err();
        assert!(err.contains("404"), "{err}");
    }

    #[test]
    fn only_https_or_this_computer_is_downloaded_from() {
        assert!(url_ok("https://github.com/x"));
        assert!(url_ok("http://127.0.0.1:8000/a"));
        assert!(!url_ok("http://evil.example/a"));
        assert!(!url_ok("ftp://x"));
        assert!(!url_ok("file:///etc/passwd"));
    }

    #[test]
    fn release_notes_lose_their_markdown_marks() {
        let text = |b, parts: &[&str]| NoteLine::Text(b, parts.iter().map(|p| p.to_string()).collect());
        assert_eq!(note_lines("## New\n\n- **faster** `x`\nplain"), [NoteLine::Heading("New".into()), text(true, &["", "faster", " x"]), text(false, &["plain"])]);
    }
}
