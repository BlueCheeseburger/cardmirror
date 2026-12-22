//! Installing plugins from GitHub (`plugin-manager.ts`, `plugins-settings-ui.ts`):
//! the network, the dialogs and the state. The rules are in
//! `core/src/plugin_install.rs`. Two phases, like the desktop: a lookup stages
//! the release in memory (nothing touches the disk), a consent dialog names
//! the plugin and the repo the code really comes from, and only consent
//! writes it. Plugins are full-trust code, so only repos on the curated list
//! (the relay's, cached, else the baked one) can be fetched.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use cardmirror_core::plugin_install as pi;
use eframe::egui::{self, RichText};
use serde::Deserialize;
use serde_json::Value;

use crate::plugins::Installed;
use crate::{chrome, dlg};

const ALLOWLIST_CACHE: &str = "plugin-allowlist.json";
const RELAY_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    assets: Vec<Asset>,
}

/// A release read and validated, waiting for consent.
#[derive(Clone, Debug)]
pub struct Staged {
    pub manifest: pi::Manifest,
    pub bundle: String,
    /// The repo it really came from (a manifest can't spoof this).
    pub owner_repo: String,
}

/// GitHub's API (`CARDMIRROR_PLUGIN_API` points tests and mirrors elsewhere).
fn api_base() -> String {
    std::env::var("CARDMIRROR_PLUGIN_API").unwrap_or_else(|_| "https://api.github.com".into())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(60)).build()
}

/// Assets come over https (plain http only to this computer, for tests).
fn url_ok(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost")
}

fn fetch_latest_release(agent: &ureq::Agent, base: &str, owner: &str, repo: &str) -> Result<Option<Release>, String> {
    match agent.get(&format!("{base}/repos/{owner}/{repo}/releases/latest")).set("Accept", "application/vnd.github+json").set("User-Agent", "cardmirror").call() {
        Ok(r) => r.into_json::<Release>().map(Some).map_err(|e| e.to_string()),
        Err(ureq::Error::Status(..)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// A release asset's text, or nothing if it is missing, too big or not fetchable.
fn download_asset(agent: &ureq::Agent, rel: &Release, name: &str) -> Option<String> {
    let a = rel.assets.iter().find(|a| a.name == name)?;
    if !url_ok(&a.browser_download_url) {
        return None;
    }
    let resp = agent.get(&a.browser_download_url).set("User-Agent", "cardmirror").call().ok()?;
    if resp.header("content-length").and_then(|l| l.parse::<usize>().ok()).is_some_and(|n| n > pi::MAX_ASSET_BYTES) {
        return None;
    }
    let mut text = String::new();
    resp.into_reader().take(pi::MAX_ASSET_BYTES as u64 + 1).read_to_string(&mut text).ok()?;
    (text.len() <= pi::MAX_ASSET_BYTES).then_some(text)
}

/// The effective allowlist: the relay's live list (cached when it answers),
/// else the cached copy, else the baked floor, always plus this fork's own.
pub fn resolve_allowlist(agent: &ureq::Agent, relay_url: &str, cache: Option<&Path>) -> BTreeSet<String> {
    let relay = relay_url.trim().trim_end_matches('/');
    let fetched = (!relay.is_empty())
        .then(|| agent.get(&format!("{relay}/plugin-allowlist")).timeout(RELAY_TIMEOUT).call().ok())
        .flatten()
        .and_then(|r| r.into_json::<Value>().ok())
        .and_then(|v| pi::parse_allowlist_response(&v));
    if let Some(list) = fetched {
        if let Some(c) = cache {
            // Best effort: the cache is only for the next time the relay is away.
            let _ = std::fs::write(c, serde_json::json!({ "repos": list.iter().collect::<Vec<_>>() }).to_string());
        }
        return pi::with_fork_plugins(list);
    }
    let cached = cache.and_then(|c| std::fs::read_to_string(c).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| pi::parse_allowlist_response(&v));
    pi::with_fork_plugins(cached.unwrap_or_else(pi::baked_allowlist))
}

/// Where the allowlist is cached: beside the plugins folder (the desktop's file).
fn cache_path(plugins_dir: &Path) -> Option<PathBuf> {
    plugins_dir.parent().map(|p| p.join(ALLOWLIST_CACHE))
}

/// Installs from outside the curated list (`communityInstallsUnlocked`). Off
/// unless switched on with `--plugins=community-on`: plugins run with full
/// access, so this is deliberately not a setting anyone comes across.
static COMMUNITY: AtomicBool = AtomicBool::new(false);

pub fn set_community(on: bool) {
    COMMUNITY.store(on, Ordering::Relaxed);
}

/// What `--plugins=<cmd>` does (`window.__plugins`): the switch's new state
/// (None: unchanged) and the line to print.
pub fn community_command(cmd: &str, now: bool) -> (Option<bool>, &'static str) {
    match cmd {
        "community-on" => (
            Some(true),
            "Community plugin installs are ON: the installer now accepts any GitHub repository. Plugins run with full access to CardMirror and your documents; only install sources you trust. Turn this off with --plugins=community-off.",
        ),
        "community-off" => (Some(false), "Community plugin installs are off (curated list only)."),
        "status" if now => (None, "Community plugin installs: ON"),
        "status" => (None, "Community plugin installs: off (curated list only)"),
        _ => (None, "Usage: --plugins=community-on, --plugins=community-off or --plugins=status"),
    }
}

/// Phase one of an install (`inspectFromGithub`): fetch and check a release,
/// stage it, write nothing.
pub fn inspect(agent: &ureq::Agent, api: &str, relay_url: &str, plugins_dir: &Path, reference: &str, app_version: &str) -> Result<Staged, String> {
    inspect_from(agent, api, relay_url, plugins_dir, reference, app_version, COMMUNITY.load(Ordering::Relaxed))
}

fn inspect_from(agent: &ureq::Agent, api: &str, relay_url: &str, plugins_dir: &Path, reference: &str, app_version: &str, unlocked: bool) -> Result<Staged, String> {
    let (owner, repo) = pi::parse_repo_ref(reference).ok_or("Enter a GitHub URL or owner/repo.")?;
    let owner_repo = format!("{owner}/{repo}");
    if !unlocked {
        let allow = resolve_allowlist(agent, relay_url, cache_path(plugins_dir).as_deref());
        if let Some(blocked) = pi::check_install_allowed(&owner_repo, &allow) {
            return Err(blocked);
        }
    }
    let rel = fetch_latest_release(agent, api, &owner, &repo).map_err(|_| "Could not reach GitHub.".to_string())?.ok_or("No releases found for that repository.")?;
    let (manifest_text, bundle) = (download_asset(agent, &rel, pi::MANIFEST_NAME), download_asset(agent, &rel, pi::BUNDLE_NAME));
    let (Some(manifest_text), Some(bundle)) = (manifest_text, bundle) else {
        return Err(format!("The latest release must attach {} and {}.", pi::MANIFEST_NAME, pi::BUNDLE_NAME));
    };
    let value: Value = serde_json::from_str(&manifest_text).map_err(|_| format!("{} is not valid JSON.", pi::MANIFEST_NAME))?;
    let mut manifest = pi::validate_manifest(&value)?;
    if let Some(min) = &manifest.min_app_version {
        if pi::compare_versions(app_version, min).is_lt() {
            return Err(format!("This plugin needs CardMirror {min} or newer."));
        }
    }
    if let Some(c) = pi::check_install_collision(pi::read_installed_manifest(plugins_dir, &manifest.id).as_ref(), &owner_repo) {
        return Err(c);
    }
    // Written into the saved manifest, so update checks know the source.
    manifest.repo = Some(owner_repo.clone());
    Ok(Staged { manifest, bundle, owner_repo })
}

/// Phase two (`commitPendingInstall`): write the staged files.
pub fn commit(plugins_dir: &Path, staged: &Staged) -> Result<(), String> {
    pi::write_install(plugins_dir, &staged.manifest, &staged.bundle).map_err(|e| e.to_string())
}

/// `checkPluginUpdate`: the latest version a plugin's repo has, and whether it is newer.
pub fn check_update(agent: &ureq::Agent, api: &str, installed: &Installed) -> Result<(String, bool), String> {
    let (owner, repo) = pi::parse_repo_ref(installed.repo.as_deref().unwrap_or("")).ok_or("bad repo ref")?;
    let rel = fetch_latest_release(agent, api, &owner, &repo).map_err(|_| "Could not reach GitHub.".to_string())?.ok_or("No releases found.")?;
    let text = download_asset(agent, &rel, pi::MANIFEST_NAME).ok_or("Release has no manifest.")?;
    let latest = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("version").and_then(Value::as_str).map(str::to_string)).ok_or("Bad manifest in release.")?;
    let newer = pi::compare_versions(&latest, &installed.version).is_gt();
    Ok((latest, newer))
}

/// The relay's browsable directory, kept to what Install would accept.
pub fn fetch_directory(agent: &ureq::Agent, relay_url: &str, plugins_dir: &Path) -> Result<Vec<pi::DirectoryEntry>, String> {
    let relay = relay_url.trim().trim_end_matches('/');
    if relay.is_empty() {
        return Err("No relay is configured.".into());
    }
    let resp = agent.get(&format!("{relay}/plugin-directory")).timeout(RELAY_TIMEOUT).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("The plugin directory answered {code}."),
        _ => "Could not reach the plugin directory. Are you online?".to_string(),
    })?;
    let body: Value = resp.into_json().map_err(|_| "The plugin directory looked malformed.".to_string())?;
    pi::parse_directory(&body, &resolve_allowlist(agent, relay_url, cache_path(plugins_dir).as_deref()), COMMUNITY.load(Ordering::Relaxed))
}

// ---------- the UI ----------

enum Event {
    Inspected { staged: Result<Staged, String>, update: bool },
    Checked { name: String, repo: String, res: Result<(String, bool), String> },
    Directory(Result<Vec<pi::DirectoryEntry>, String>),
    /// The automatic check finished: installed plugins with a newer release.
    AutoFound(Vec<PluginUpd>),
    /// "Update all" finished.
    AutoApplied { updated: Vec<String>, failed: Vec<String> },
}

/// An installed plugin with a newer release (`PluginUpdate`).
#[derive(Clone, Debug)]
pub struct PluginUpd {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub current: String,
    pub latest: String,
}

/// What the app should do after a dialog acted.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Installed(String),
    Uninstalled(String),
}

struct UpdateAsk {
    name: String,
    repo: String,
    latest: String,
}

#[derive(Default)]
struct Browse {
    entries: Option<Result<Vec<pi::DirectoryEntry>, String>>,
    search: String,
}

pub struct PluginInstaller {
    pub reference: String,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    busy: Option<String>,
    /// A line under the install box: (text, is an error).
    note: Option<(String, bool)>,
    consent: Option<Staged>,
    update_ask: Option<UpdateAsk>,
    uninstall_ask: Option<(String, String)>,
    browse: Option<Browse>,
    outcomes: Vec<Outcome>,
    /// Automatic plugin update checks: when the last one ran, what it found,
    /// and whether a check or the install is running.
    auto_last: Option<u64>,
    auto_busy: bool,
    pending: Vec<PluginUpd>,
    asking_all: bool,
}

impl Default for PluginInstaller {
    fn default() -> Self {
        let (tx, rx) = channel();
        PluginInstaller { reference: String::new(), tx, rx, busy: None, note: None, consent: None, update_ask: None, uninstall_ask: None, browse: None, outcomes: Vec::new(), auto_last: None, auto_busy: false, pending: Vec::new(), asking_all: false }
    }
}

impl PluginInstaller {
    fn spawn_inspect(&mut self, reference: String, update: bool, relay_url: &str, ctx: &egui::Context) {
        let Some(dir) = crate::plugins::plugins_dir() else {
            self.note = Some(("No folder to install plugins into.".into(), true));
            return;
        };
        self.busy = Some(if update { "Updating…".into() } else { "Looking up the release…".into() });
        self.note = None;
        let (tx, ctx, relay) = (self.tx.clone(), ctx.clone(), relay_url.to_string());
        std::thread::spawn(move || {
            let staged = inspect(&agent(), &api_base(), &relay, &dir, &reference, crate::app::APP_VERSION);
            let _ = tx.send(Event::Inspected { staged, update });
            ctx.request_repaint();
        });
    }

    fn spawn_check(&mut self, p: &Installed, ctx: &egui::Context) {
        self.busy = Some(format!("Checking {} for updates…", p.name));
        self.note = None;
        let (tx, ctx, p) = (self.tx.clone(), ctx.clone(), p.clone());
        std::thread::spawn(move || {
            let res = check_update(&agent(), &api_base(), &p);
            let _ = tx.send(Event::Checked { name: p.name.clone(), repo: p.repo.clone().unwrap_or_default(), res });
            ctx.request_repaint();
        });
    }

    fn spawn_directory(&mut self, relay_url: &str, ctx: &egui::Context) {
        let Some(dir) = crate::plugins::plugins_dir() else { return };
        let (tx, ctx, relay) = (self.tx.clone(), ctx.clone(), relay_url.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(Event::Directory(fetch_directory(&agent(), &relay, &dir)));
            ctx.request_repaint();
        });
    }

    /// Take what the workers have finished.
    fn poll(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Inspected { staged, update } => {
                    self.busy = None;
                    match staged {
                        Err(e) => self.note = Some((format!("{} failed: {e}", if update { "Update" } else { "Install" }), true)),
                        // An update of an installed plugin: the "Update to vX?" confirm was the consent.
                        Ok(s) if update => self.commit_staged(s),
                        Ok(s) => self.consent = Some(s),
                    }
                }
                Event::Checked { name, repo, res } => {
                    self.busy = None;
                    match res {
                        Err(e) => self.note = Some((format!("Update check failed: {e}"), true)),
                        Ok((_, false)) => self.note = Some((format!("{name} is up to date."), false)),
                        Ok((latest, true)) => self.update_ask = Some(UpdateAsk { name, repo, latest }),
                    }
                }
                Event::AutoFound(v) => {
                    self.auto_busy = false;
                    self.pending = v;
                }
                Event::AutoApplied { updated, failed } => {
                    self.auto_busy = false;
                    self.pending.retain(|p| !updated.contains(&p.name));
                    for _ in 0..updated.len().min(1) {
                        self.outcomes.push(Outcome::Installed(String::new()));
                    }
                    self.note = Some(match (updated.len(), failed.len()) {
                        (n, 0) => (format!("Updated {n} plugin{}.", if n == 1 { "" } else { "s" }), false),
                        (_, _) => (format!("Couldn't update: {}", failed.join("; ")), true),
                    });
                }
                Event::Directory(r) => {
                    if let Some(b) = &mut self.browse {
                        b.entries = Some(r);
                    }
                }
            }
        }
    }

    fn commit_staged(&mut self, s: Staged) {
        let Some(dir) = crate::plugins::plugins_dir() else { return };
        match commit(&dir, &s) {
            Ok(()) => {
                self.note = Some((format!("Installed {} v{}. Tick it in the list to turn it on.", s.manifest.name, s.manifest.version), false));
                self.outcomes.push(Outcome::Installed(s.manifest.id.clone()));
            }
            Err(e) => self.note = Some((format!("Install failed: {e}"), true)),
        }
    }

    /// The "Install a plugin" box in Settings → Plugins.
    pub fn install_box(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, relay_url: &str) {
        ui.label(RichText::new("Install a plugin").strong());
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.reference).hint_text("GitHub URL or owner/repo").desired_width(240.0));
            let go = ui.add_enabled(self.busy.is_none(), egui::Button::new("Install")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && self.busy.is_none());
            if go {
                let reference = self.reference.clone();
                self.spawn_inspect(reference, false, relay_url, ctx);
            }
            if ui.button("Browse…").clicked() {
                self.browse = Some(Browse::default());
                self.spawn_directory(relay_url, ctx);
            }
        });
        if let Some(b) = &self.busy {
            ui.label(RichText::new(b).small().weak());
        }
        if let Some((t, err)) = &self.note {
            ui.label(RichText::new(t).small().color(if *err { egui::Color32::from_rgb(0xC0, 0x40, 0x30) } else { ui.visuals().text_color() }));
        }
    }

    /// Automatic plugin update checks, whenever the app checks itself
    /// (`findPluginUpdates`): at launch and every 15 minutes while it's in use,
    /// one plugin at a time to stay under GitHub's rate limit.
    pub fn tick(&mut self, ctx: &egui::Context, auto_on: bool, paused_until_ms: u64, installed: &[Installed]) {
        self.poll();
        if self.auto_busy || !auto_on || !ctx.input(|i| i.focused) {
            return;
        }
        let now = crate::sessions::now_ms();
        if now < paused_until_ms || !cardmirror_core::update::auto_check_due(now, self.auto_last, !self.pending.is_empty()) {
            return;
        }
        let list: Vec<Installed> = installed.iter().filter(|p| p.repo.is_some() && p.incompatible.is_none() && !p.from_file).cloned().collect();
        if list.is_empty() {
            return;
        }
        self.auto_last = Some(now);
        self.auto_busy = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (agent, api) = (agent(), api_base());
            let found = list
                .iter()
                .filter_map(|p| match check_update(&agent, &api, p) {
                    Ok((latest, true)) => Some(PluginUpd { id: p.id.clone(), name: p.name.clone(), repo: p.repo.clone()?, current: p.version.clone(), latest }),
                    _ => None,
                })
                .collect();
            let _ = tx.send(Event::AutoFound(found));
            ctx.request_repaint();
        });
    }

    /// The status-bar chip: plugins with an update waiting.
    pub fn chip(&mut self, ui: &mut egui::Ui) {
        if self.pending.is_empty() {
            return;
        }
        ui.separator();
        let n = self.pending.len();
        let label = if self.auto_busy { "Updating plugins…".to_string() } else { format!("{n} plugin update{} available", if n == 1 { "" } else { "s" }) };
        if ui.add_enabled(!self.auto_busy, egui::Button::new(RichText::new(label).strong())).on_hover_text("Click to see which plugins and install the updates").clicked() {
            self.asking_all = true;
        }
    }

    /// Check for updates / Uninstall on an installed plugin's row.
    pub fn row_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Installed) {
        if p.from_file {
            return;
        }
        if p.repo.is_some() && ui.add_enabled(self.busy.is_none(), egui::Button::new("Check for updates").small()).clicked() {
            self.spawn_check(p, ctx);
        }
        if ui.small_button("Uninstall").clicked() {
            self.uninstall_ask = Some((p.id.clone(), p.name.clone()));
        }
    }

    /// For the test driver: one of the windows, filled in.
    pub fn show_sample(&mut self, what: &str) {
        let e = |repo: &str, name: Option<&str>, d: Option<&str>| pi::DirectoryEntry { repo: repo.into(), name: name.map(str::to_string), description: d.map(str::to_string), author: name.map(|_| "Alex".into()), version: name.map(|_| "1.2.0".into()) };
        match what {
            "plugins" => self.browse = Some(Browse { entries: Some(Ok(vec![e("alex/word-count", Some("Word Count"), Some("Counts the words you read aloud in each block, and adds them up for the whole speech as you go.")), e("jamie/cites", None, None)])), search: String::new() }),
            _ => self.uninstall_ask = Some(("x".into(), "Word Count".into())),
        }
    }

    /// The consent, update and uninstall confirmations and the Browse list;
    /// drawn every frame in the window that has the app's dialogs.
    pub fn dialogs(&mut self, ctx: &egui::Context, relay_url: &str, installed: &[Installed]) -> Vec<Outcome> {
        self.poll();
        // Install consent: names the plugin and the repo the code really comes from.
        if let Some(s) = self.consent.clone() {
            let mut msg = format!("Install {} v{} by {} from github.com/{}?\n\nThis plugin runs with full access to CardMirror and your documents.", s.manifest.name, s.manifest.version, s.manifest.author.as_deref().unwrap_or("an unknown author"), s.owner_repo);
            if let Some(d) = &s.manifest.description {
                msg.push_str(&format!("\n\n\u{201c}{d}\u{201d}"));
            }
            let said = chrome::confirm(ctx, "plugin-install", "Install plugin?", &msg, "Install", "Cancel");
            let (yes, no) = (said == Some(true), said == Some(false));
            if yes {
                self.consent = None;
                self.commit_staged(s);
            } else if no {
                // Declining throws the staged release away; nothing was written.
                self.consent = None;
            }
        }
        // An update of an installed plugin.
        if let Some(a) = self.update_ask.take() {
            let said = chrome::confirm(ctx, "plugin-update", "Update plugin?", &format!("Update {} to v{}?", a.name, a.latest), "Update", "Cancel");
            let (yes, no) = (said == Some(true), said == Some(false));
            if yes {
                self.spawn_inspect(a.repo, true, relay_url, ctx);
            } else if !no {
                self.update_ask = Some(a);
            }
        }
        // Every plugin with an update waiting; the click is the consent.
        if self.asking_all && !self.pending.is_empty() {
            let list = self.pending.iter().map(|p| format!("{}: v{} → v{}", p.name, p.current, p.latest)).collect::<Vec<_>>().join("\n");
            let said = chrome::confirm(ctx, "plugins-update", "Update plugins?", &list, "Update all", "Not now");
            let (yes, no) = (said == Some(true), said == Some(false));
            if yes {
                self.asking_all = false;
                self.auto_busy = true;
                let (tx, ctx, relay, list) = (self.tx.clone(), ctx.clone(), relay_url.to_string(), self.pending.clone());
                std::thread::spawn(move || {
                    let (mut updated, mut failed) = (Vec::new(), Vec::new());
                    if let Some(dir) = crate::plugins::plugins_dir() {
                        for p in &list {
                            match inspect(&agent(), &api_base(), &relay, &dir, &p.repo, crate::app::APP_VERSION).and_then(|s| commit(&dir, &s)) {
                                Ok(()) => updated.push(p.name.clone()),
                                Err(e) => failed.push(format!("{}: {e}", p.name)),
                            }
                        }
                    }
                    let _ = tx.send(Event::AutoApplied { updated, failed });
                    ctx.request_repaint();
                });
            } else if no {
                self.asking_all = false;
            }
        }
        // Uninstall.
        if let Some((id, name)) = self.uninstall_ask.clone() {
            let said = chrome::confirm(ctx, "plugin-uninstall", "Uninstall plugin?", &format!("Uninstall {name}?"), "Uninstall", "Cancel");
            let (yes, no) = (said == Some(true), said == Some(false));
            if yes {
                self.uninstall_ask = None;
                if let Some(dir) = crate::plugins::plugins_dir() {
                    match pi::uninstall(&dir, &id) {
                        Ok(()) => self.outcomes.push(Outcome::Uninstalled(id)),
                        Err(e) => self.note = Some((format!("Uninstall failed: {e}"), true)),
                    }
                }
            } else if no {
                self.uninstall_ask = None;
            }
        }
        self.browse_ui(ctx, relay_url, installed);
        std::mem::take(&mut self.outcomes)
    }

    /// Browse plugins: the relay's directory; Install runs the same
    /// lookup → consent → write flow as typing the repo, so one click saves
    /// typing, never consent.
    fn browse_ui(&mut self, ctx: &egui::Context, relay_url: &str, installed: &[Installed]) {
        let Some(mut b) = self.browse.take() else { return };
        let have: BTreeSet<String> = installed.iter().filter_map(|p| p.repo.as_ref()).map(|r| r.to_lowercase()).collect();
        let mut install: Option<String> = None;
        let t = chrome::tokens(ctx);
        let ((), open) = dlg::bulk(ctx, "browse-plugins", "Browse plugins", 544.0, |ui| {
            let r = dlg::input(ui, &mut b.search, "Search plugins…", f32::INFINITY);
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let list = match &b.entries {
                None => return dlg::blurb(ui, "Loading…"),
                Some(Err(e)) => return dlg::error(ui, e),
                Some(Ok(list)) if list.is_empty() => return dlg::blurb(ui, "No plugins are listed yet."),
                Some(Ok(list)) => list,
            };
            let q = b.search.to_lowercase();
            egui::ScrollArea::vertical().max_height(ui.ctx().screen_rect().height() * 0.55).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut any = false;
                for e in list {
                    let hay = [e.name.as_deref(), e.description.as_deref(), e.author.as_deref(), Some(e.repo.as_str())].iter().flatten().cloned().collect::<Vec<_>>().join(" ").to_lowercase();
                    if !q.split_whitespace().all(|t| hay.contains(t)) {
                        continue;
                    }
                    any = true;
                    dlg::strip(ui, egui::Margin::symmetric(0, 9), true, egui::Color32::TRANSPARENT, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 96.0);
                                ui.spacing_mut().item_spacing.y = 3.0;
                                // A repo whose manifest the relay couldn't read still lists, by its repo name.
                                let mut title = e.name.clone().unwrap_or_else(|| e.repo.split('/').nth(1).unwrap_or(&e.repo).to_string());
                                if let Some(v) = &e.version {
                                    title.push_str(&format!(" v{v}"));
                                }
                                if let Some(a) = &e.author {
                                    title.push_str(&format!(" — {a}"));
                                }
                                ui.add(egui::Label::new(chrome::bold(title).size(15.2).color(t.text)).wrap());
                                if let Some(d) = &e.description {
                                    ui.add(egui::Label::new(RichText::new(d).size(13.6).color(t.text_muted)).wrap());
                                }
                                ui.label(RichText::new(format!("github.com/{}", e.repo)).size(12.5).color(t.text_muted));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(10.0);
                                if have.contains(&e.repo) {
                                    dlg::btn_if(ui, "Installed", false);
                                } else if dlg::btn_if(ui, "Install", self.busy.is_none()).clicked() {
                                    install = Some(e.repo.clone());
                                }
                            });
                        });
                    });
                }
                if !any {
                    ui.add_space(8.0);
                    dlg::blurb(ui, "No plugins match.");
                }
            });
        });
        if let Some(repo) = install {
            self.spawn_inspect(repo, false, relay_url, ctx);
        }
        if open {
            self.browse = Some(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A one-thread HTTP server over fixed paths; returns its base URL and the
    /// paths it was asked for.
    fn serve(files: Vec<(String, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let log = hits.clone();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(path.clone());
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
        (base, hits)
    }

    /// No proxy: ureq ignores NO_PROXY, and these talk to this computer.
    fn plain() -> ureq::Agent {
        ureq::AgentBuilder::new().build()
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-plugin-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn manifest(extra: &str) -> String {
        format!(r#"{{"id":"demo","name":"Demo Plugin","version":"1.2.0","apiVersion":1,"author":"Sam"{extra}}}"#)
    }

    /// A GitHub-shaped API for `owner/repo`, its assets, and a relay allowlist.
    struct Fake {
        api: String,
        relay: String,
        api_hits: Arc<Mutex<Vec<String>>>,
    }

    fn fake(repo: &str, manifest_text: Option<String>, bundle: Option<Vec<u8>>, allow: &[&str]) -> Fake {
        let mut assets = Vec::new();
        let mut files = Vec::new();
        // The release's assets are served by a second server so the release can name them.
        let mut asset_files = Vec::new();
        if let Some(m) = manifest_text {
            asset_files.push((format!("/{}", pi::MANIFEST_NAME), m.into_bytes()));
        }
        if let Some(b) = bundle {
            asset_files.push((format!("/{}", pi::BUNDLE_NAME), b));
        }
        let names: Vec<String> = asset_files.iter().map(|f| f.0.trim_start_matches('/').to_string()).collect();
        let (assets_base, _) = serve(asset_files);
        for n in names {
            assets.push(serde_json::json!({"name": n, "browser_download_url": format!("{assets_base}/{n}")}));
        }
        files.push((format!("/repos/{repo}/releases/latest"), serde_json::to_vec(&serde_json::json!({"tag_name": "v1", "assets": assets})).unwrap()));
        let (api, api_hits) = serve(files);
        let (relay, _) = serve(vec![("/plugin-allowlist".into(), serde_json::to_vec(&serde_json::json!({"repos": allow})).unwrap())]);
        Fake { api, relay, api_hits }
    }

    #[test]
    fn an_allowlisted_release_is_staged_then_written_only_on_commit() {
        // GitHub's API ignores case; the fake is served under the spelling the test types.
        let f = fake("Good/Demo", Some(manifest("")), Some(b"registerPlugin()".to_vec()), &["good/demo"]);
        let dir = tmp("ok");
        let s = inspect(&plain(), &f.api, &f.relay, &dir, "https://github.com/Good/Demo", "0.1.0").unwrap();
        // The repo is the one the release was fetched from, as typed.
        assert_eq!(s.owner_repo, "Good/Demo");
        assert_eq!(s.manifest.repo.as_deref(), Some("Good/Demo"));
        assert_eq!(s.manifest.author.as_deref(), Some("Sam"));
        // Phase one wrote nothing.
        assert!(!dir.join("demo").exists());
        commit(&dir, &s).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("demo/plugin.js")).unwrap(), "registerPlugin()");
        assert_eq!(pi::read_installed_manifest(&dir, "demo").unwrap().repo.as_deref(), Some("Good/Demo"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repo_off_the_list_is_refused_before_github_is_asked() {
        let f = fake("evil/demo", Some(manifest("")), Some(b"x".to_vec()), &["good/demo"]);
        let dir = tmp("blocked");
        let e = inspect(&plain(), &f.api, &f.relay, &dir, "evil/demo", "0.1.0").unwrap_err();
        assert!(e.contains("curated"), "{e}");
        assert!(f.api_hits.lock().unwrap().is_empty(), "no request went to GitHub");
        // With community installs switched on, the same repo is staged.
        let s = inspect_from(&plain(), &f.api, &f.relay, &dir, "evil/demo", "0.1.0", true).unwrap();
        assert_eq!(s.owner_repo, "evil/demo");
        assert_eq!(community_command("community-on", false).0, Some(true));
        assert_eq!(community_command("community-off", true).0, Some(false));
        assert_eq!((community_command("status", true).0, community_command("nonsense", true).0), (None, None));
        assert!(!dir.join("demo").exists());
        assert_eq!(inspect(&plain(), &f.api, &f.relay, &dir, "not a ref", "0.1.0").unwrap_err(), "Enter a GitHub URL or owner/repo.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_the_relay_away_the_cached_list_then_the_baked_one_decide() {
        let dir = tmp("cache");
        let plugins = dir.join("plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        let cache = cache_path(&plugins).unwrap();
        let (relay_ok, _) = serve(vec![("/plugin-allowlist".into(), br#"{"repos":["Cached/One"]}"#.to_vec())]);
        let a = plain();
        // A live answer is used, and cached (lower-cased) for next time.
        let live = resolve_allowlist(&a, &relay_ok, Some(&cache));
        assert!(live.contains("cached/one") && !live.contains("shreerammodi/ebb"));
        assert!(live.contains("bluecheeseburger/policy-flow"), "the fork's own plugin is always allowed");
        // Relay gone: the cached copy.
        let away = "http://127.0.0.1:9";
        let cached = resolve_allowlist(&a, away, Some(&cache));
        assert!(cached.contains("cached/one") && !cached.contains("shreerammodi/ebb"));
        // No relay answer and no cache: the baked floor.
        let _ = std::fs::remove_file(&cache);
        let baked = resolve_allowlist(&a, away, Some(&cache));
        assert!(baked.contains("shreerammodi/ebb") && !baked.contains("cached/one"));
        // An empty answer is a failure, not "block everything".
        let (empty, _) = serve(vec![("/plugin-allowlist".into(), br#"{"repos":[]}"#.to_vec())]);
        assert!(resolve_allowlist(&a, &empty, None).contains("shreerammodi/ebb"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_release_missing_an_asset_is_refused_with_both_names() {
        let f = fake("good/demo", Some(manifest("")), None, &["good/demo"]);
        let dir = tmp("noasset");
        let e = inspect(&plain(), &f.api, &f.relay, &dir, "good/demo", "0.1.0").unwrap_err();
        assert!(e.contains("cardmirror-plugin.json") && e.contains("plugin.js"), "{e}");
        let f = fake("good/demo", None, None, &["good/demo"]);
        assert!(inspect(&plain(), &f.api, &f.relay, &dir, "nobody/nothing", "0.1.0").unwrap_err().contains("curated"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_asset_over_five_mib_is_refused() {
        let f = fake("good/demo", Some(manifest("")), Some(vec![b'x'; pi::MAX_ASSET_BYTES + 1]), &["good/demo"]);
        let dir = tmp("big");
        let e = inspect(&plain(), &f.api, &f.relay, &dir, "good/demo", "0.1.0").unwrap_err();
        assert!(e.contains("must attach"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_manifest_a_newer_app_requirement_and_an_id_clash_are_each_refused() {
        let dir = tmp("checks");
        let bad = fake("good/demo", Some("{ not json".into()), Some(b"x".to_vec()), &["good/demo"]);
        assert!(inspect(&plain(), &bad.api, &bad.relay, &dir, "good/demo", "0.1.0").unwrap_err().contains("not valid JSON"));
        let wrong_api = fake("good/demo", Some(r#"{"id":"demo","name":"D","version":"1","apiVersion":2}"#.into()), Some(b"x".to_vec()), &["good/demo"]);
        assert!(inspect(&plain(), &wrong_api.api, &wrong_api.relay, &dir, "good/demo", "0.1.0").unwrap_err().contains("apiVersion 2"));
        let needs_new = fake("good/demo", Some(manifest(r#","minAppVersion":"9.0.0""#)), Some(b"x".to_vec()), &["good/demo"]);
        assert!(inspect(&plain(), &needs_new.api, &needs_new.relay, &dir, "good/demo", "0.1.0").unwrap_err().contains("needs CardMirror 9.0.0"));
        // Another repo already owns the id "demo": blocked; the same repo is the update path.
        let ok = fake("good/demo", Some(manifest("")), Some(b"v1".to_vec()), &["good/demo", "other/demo"]);
        let s = inspect(&plain(), &ok.api, &ok.relay, &dir, "good/demo", "0.1.0").unwrap();
        commit(&dir, &s).unwrap();
        assert!(inspect(&plain(), &ok.api, &ok.relay, &dir, "good/demo", "0.1.0").is_ok(), "same repo may reinstall");
        let other = fake("other/demo", Some(manifest("")), Some(b"evil".to_vec()), &["good/demo", "other/demo"]);
        let e = inspect(&plain(), &other.api, &other.relay, &dir, "other/demo", "0.1.0").unwrap_err();
        assert!(e.contains("already owns the id"), "{e}");
        assert_eq!(std::fs::read_to_string(dir.join("demo/plugin.js")).unwrap(), "v1", "the installed plugin was not touched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_checks_compare_the_release_to_what_is_installed() {
        let f = fake("good/demo", Some(manifest("")), Some(b"x".to_vec()), &["good/demo"]);
        let mut p = Installed { id: "demo".into(), name: "Demo Plugin".into(), version: "1.1.0".into(), description: String::new(), bundle: PathBuf::new(), incompatible: None, from_file: false, author: String::new(), repo: Some("good/demo".into()) };
        assert_eq!(check_update(&plain(), &f.api, &p).unwrap(), ("1.2.0".to_string(), true));
        p.version = "1.2.0".into();
        assert_eq!(check_update(&plain(), &f.api, &p).unwrap(), ("1.2.0".to_string(), false));
        p.version = "1.3.0-beta.1".into();
        assert!(!check_update(&plain(), &f.api, &p).unwrap().1);
        p.repo = None;
        assert_eq!(check_update(&plain(), &f.api, &p).unwrap_err(), "bad repo ref");
        p.repo = Some("good/missing".into());
        assert_eq!(check_update(&plain(), &f.api, &p).unwrap_err(), "No releases found.");
    }

    #[test]
    fn browse_lists_only_what_install_would_accept() {
        let dir = tmp("browse");
        let (relay, _) = serve(vec![
            ("/plugin-allowlist".into(), br#"{"repos":["good/one"]}"#.to_vec()),
            ("/plugin-directory".into(), br#"{"plugins":[{"repo":"Good/One","name":" Neat ","version":"1.0.0"},{"repo":"unlisted/else","name":"Sneaky"},{"repo":"BlueCheeseburger/policy-flow"}]}"#.to_vec()),
        ]);
        let list = fetch_directory(&plain(), &relay, &dir).unwrap();
        assert_eq!(list.iter().map(|e| e.repo.as_str()).collect::<Vec<_>>(), ["good/one", "bluecheeseburger/policy-flow"]);
        assert_eq!(list[0].name.as_deref(), Some("Neat"));
        assert_eq!(fetch_directory(&plain(), "", &dir).unwrap_err(), "No relay is configured.");
        assert!(fetch_directory(&plain(), "http://127.0.0.1:9", &dir).unwrap_err().contains("Could not reach"));
        let (bad, _) = serve(vec![("/plugin-directory".into(), br#"{"plugins":"nope"}"#.to_vec())]);
        assert!(fetch_directory(&plain(), &bad, &dir).unwrap_err().contains("malformed"));
        let (missing, _) = serve(vec![]);
        assert!(fetch_directory(&plain(), &missing, &dir).unwrap_err().contains("404"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn assets_come_over_https_or_from_this_computer_only() {
        assert!(url_ok("https://github.com/x"));
        assert!(url_ok("http://127.0.0.1:1/x"));
        assert!(!url_ok("http://github.com/x"));
        assert!(!url_ok("file:///etc/passwd"));
    }
}
