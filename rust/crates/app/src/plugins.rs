//! Plugins (`plugin-registry.ts`, `plugin-api.ts`, `plugin-settings.ts`,
//! the desktop's `plugin-manager.ts` list / read, and the cross-app
//! `bridge-handshake.ts`). A plugin is a JavaScript bundle that calls
//! `window.__registerCardMirrorPlugin(def)`; its commands get the narrow
//! API the desktop gives them (extract the selection with provenance,
//! jump back to a source, talk to running flow apps, notices, storage,
//! settings, the timer). Bundles run in one long-lived QuickJS context.
//!
//! Plugins come from the desktop app's install folder (the same plugins,
//! installed there), or from a bundle file you pick. Installing from
//! GitHub and the community directory stay in the desktop app.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cardmirror_core::{Doc, Pos};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde_json::{json, Value};

pub const PLUGIN_API_VERSION: u64 = 1;
const MANIFEST_NAME: &str = "cardmirror-plugin.json";
const BUNDLE_NAME: &str = "plugin.js";

/// An installed plugin (its manifest).
#[derive(Clone, Debug)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Where its bundle is.
    pub bundle: PathBuf,
    /// Needs a newer CardMirror (listed, never loaded).
    pub incompatible: Option<String>,
    /// Loaded from a file you picked (not the desktop's install folder).
    pub from_file: bool,
    pub author: String,
    /// "owner/repo" it was installed from, stamped at install time.
    pub repo: Option<String>,
}

/// A registered command: (id, label, keywords, default keys).
#[derive(Clone, Debug)]
pub struct Command {
    pub id: String,
    pub label: String,
    pub keywords: Vec<String>,
    pub default_keys: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Registered {
    pub id: String,
    pub name: String,
    pub commands: Vec<Command>,
    /// The plugin's settings declarations, as given (validated).
    pub settings: Vec<Value>,
}

/// The desktop's plugin folder (`userData/plugins`).
pub fn plugins_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CARDMIRROR_PLUGINS_DIR") {
        return Some(PathBuf::from(d));
    }
    crate::shared::electron_dir().map(|d| d.join("plugins"))
}

pub fn id_ok(id: &str) -> bool {
    let reserved = ["con", "prn", "aux", "nul"];
    !id.is_empty()
        && id.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !reserved.contains(&id)
        && !(id.len() == 4 && (id.starts_with("com") || id.starts_with("lpt")) && id[3..].chars().all(|c| c.is_ascii_digit()))
}

/// `compareVersions` (prereleases order below their release).
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    cardmirror_core::plugin_install::compare_versions(a, b)
}

fn read_manifest(dir: &Path, app_version: &str) -> Option<Installed> {
    let m: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_NAME)).ok()?).ok()?;
    let id = m.get("id")?.as_str()?.to_string();
    if !id_ok(&id) || dir.file_name()?.to_str()? != id || m.get("apiVersion")?.as_u64()? != PLUGIN_API_VERSION {
        return None;
    }
    let name = m.get("name")?.as_str().filter(|s| !s.is_empty())?.to_string();
    let version = m.get("version")?.as_str().filter(|s| !s.is_empty())?.to_string();
    let min = m.get("minAppVersion").and_then(Value::as_str).map(str::to_string);
    let incompatible = min.filter(|v| compare_versions(app_version, v).is_lt());
    Some(Installed { id, name, version, description: m.get("description").and_then(Value::as_str).unwrap_or("").into(), bundle: dir.join(BUNDLE_NAME), incompatible, from_file: false, author: m.get("author").and_then(Value::as_str).unwrap_or("").into(), repo: m.get("repo").and_then(Value::as_str).map(str::to_string) })
}

/// `listInstalled`: the desktop's installs (broken ones skipped,
/// incompatible ones listed but flagged), then bundles picked from files.
pub fn list(app_version: &str, files: &[PathBuf]) -> Vec<Installed> {
    let mut out = Vec::new();
    if let Some(root) = plugins_dir() {
        if let Ok(rd) = std::fs::read_dir(&root) {
            let mut dirs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            out.extend(dirs.iter().filter_map(|d| read_manifest(d, app_version)));
        }
    }
    for f in files {
        // The id is only known once the bundle registers; the file name stands in.
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(Installed { id: format!("file:{}", f.display()), name: stem, version: String::new(), description: f.display().to_string(), bundle: f.clone(), incompatible: None, from_file: true, author: String::new(), repo: None });
    }
    out
}

// ---------- the cross-app bridge (`bridge-handshake.ts`) ----------

/// The shared folder flow apps register in.
pub fn bridge_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CARDMIRROR_BRIDGE_DIR") {
        return Some(PathBuf::from(d));
    }
    if cfg!(target_os = "linux") {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        return Some(base.join("cardmirror-bridge"));
    }
    crate::shared::app_data().map(|d| d.join("cardmirror-bridge"))
}

fn read_json_capped(p: &Path) -> Option<Value> {
    let meta = std::fs::metadata(p).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// (port, token, pid) of a session file.
fn session_of(v: &Value) -> Option<(u64, String, i64)> {
    let port = v.get("port")?.as_u64().filter(|p| (1..=65535).contains(p))?;
    let token = v.get("token")?.as_str().filter(|t| !t.is_empty())?.to_string();
    Some((port, token, v.get("pid").and_then(Value::as_i64).unwrap_or(0)))
}

/// A session file without a pid says nothing either way.
fn pid_alive(pid: i64) -> bool {
    pid <= 0 || crate::shared::pid_alive(pid)
}

/// An app's own name and version, from the file it registered with.
pub fn app_label(id: &str) -> Option<String> {
    let (ident, _) = app_files(id)?;
    let v = ident.get("appVersion").and_then(Value::as_str).unwrap_or("");
    Some(format!("{}{}{v}", ident["app"].as_str()?, if v.is_empty() { "" } else { " v" }))
}

fn app_files(id: &str) -> Option<(Value, Option<(u64, String, i64)>)> {
    if !id_ok(id) {
        return None;
    }
    let dir = bridge_dir()?;
    let ident = read_json_capped(&dir.join(format!("{id}.json")))?;
    ident.get("app")?.as_str()?;
    ident.get("kind")?.as_str()?;
    let session = read_json_capped(&dir.join(format!("{id}.session.json"))).and_then(|v| session_of(&v)).or_else(|| session_of(&ident));
    Some((ident, session))
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(std::time::Duration::from_millis(3000)).try_proxy_from_env(false).build()
}

fn ping(port: u64, token: &str) -> bool {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_millis(1500))
        .try_proxy_from_env(false)
        .build()
        .get(&format!("http://127.0.0.1:{port}/ping"))
        .set("X-Bridge-Token", token)
        .call()
        .is_ok()
}

/// `scanFlowApps`: every registered flow app, with a live `running` flag.
pub fn flow_apps() -> Value {
    let Some(dir) = bridge_dir() else { return json!([]) };
    let Ok(rd) = std::fs::read_dir(&dir) else { return json!([]) };
    let mut names: Vec<String> = rd.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for n in names {
        let Some(id) = n.strip_suffix(".json").filter(|_| !n.ends_with(".session.json")) else { continue };
        let Some((ident, session)) = app_files(id) else { continue };
        if ident["kind"] != "flow" {
            continue;
        }
        let running = session.as_ref().is_some_and(|(port, token, pid)| pid_alive(*pid) && ping(*port, token));
        out.push(json!({ "id": id, "app": ident["app"], "appVersion": ident.get("appVersion").and_then(Value::as_str).unwrap_or(""), "schema": ident.get("schema").and_then(Value::as_u64).unwrap_or(0), "kind": "flow", "running": running }));
    }
    json!(out)
}

/// `flowPost`: POST JSON to a running flow app's route.
pub fn flow_post(app_id: &str, route: &str, body: &Value) -> Value {
    let Some((ident, session)) = app_files(app_id) else { return json!({ "ok": false, "error": "no-such-app" }) };
    if ident["kind"] != "flow" {
        return json!({ "ok": false, "error": "no-such-app" });
    }
    let Some((port, token, pid)) = session.filter(|s| pid_alive(s.2)) else { return json!({ "ok": false, "error": "app-not-running" }) };
    let _ = pid;
    let path = if route.starts_with('/') { route.to_string() } else { format!("/{route}") };
    let body = if body.is_null() { json!({}) } else { body.clone() };
    match agent().post(&format!("http://127.0.0.1:{port}{path}")).set("Content-Type", "application/json").set("X-Bridge-Token", &token).send_string(&body.to_string()) {
        Ok(r) => {
            let status = r.status();
            match r.into_json::<Value>() {
                Ok(b) => json!({ "ok": true, "status": status, "body": b }),
                Err(_) => json!({ "ok": false, "error": "bad-response" }),
            }
        }
        Err(ureq::Error::Status(status, r)) => match r.into_json::<Value>() {
            Ok(b) => json!({ "ok": true, "status": status, "body": b }),
            Err(_) => json!({ "ok": false, "error": "bad-response" }),
        },
        Err(ureq::Error::Transport(t)) if t.kind() == ureq::ErrorKind::Io && t.to_string().contains("timed out") => json!({ "ok": false, "error": "timeout" }),
        Err(_) => json!({ "ok": false, "error": "app-not-running" }),
    }
}

// ---------- the runtime ----------

/// A document a plugin can see: (doc id or None, title, document, selection).
#[derive(Clone)]
pub struct DocView {
    pub tab: usize,
    pub doc_id: Option<String>,
    pub title: String,
    pub doc: Doc,
    pub sel: (Pos, Pos),
}

/// What plugin code asked the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Toast(String),
    Timer(String, Value),
    /// Select paragraph `para` of tab `tab` and scroll to it.
    Jump { tab: usize, para: usize },
    /// Give tab `tab` this document id (stamped into its file).
    SetDocId { tab: usize, id: String },
}

#[derive(Default)]
struct Shared {
    /// The focused document, then the other open ones.
    docs: Vec<DocView>,
    effects: Vec<Effect>,
    timer: Value,
    storage: serde_json::Map<String, Value>,
    storage_dirty: bool,
    registered: Vec<Registered>,
    errors: Vec<String>,
    timer_subscribers: bool,
    app_version: String,
}

pub struct Host {
    rt: Runtime,
    ctx: Context,
    shared: Rc<RefCell<Shared>>,
    storage_path: Option<PathBuf>,
}

const PRELUDE: &str = r#"
var window = globalThis; globalThis.self = globalThis;
globalThis.console = { log: function () { __cmLog(Array.prototype.join.call(arguments, ' ')); } };
console.warn = console.log; console.error = console.log; console.info = console.log; console.debug = console.log;
globalThis.setTimeout = function (fn) { var a = Array.prototype.slice.call(arguments, 2); Promise.resolve().then(function () { fn.apply(null, a); }); return 0; };
globalThis.clearTimeout = function () {};
globalThis.__cmDefs = {}; globalThis.__cmApis = {}; globalThis.__cmSubs = {};
globalThis.__cmLoading = null;
globalThis.__registerCardMirrorPlugin = function (def) {
  if (!def || typeof def !== 'object') return;
  var meta = { id: def.id, name: def.name, apiVersion: def.apiVersion,
    commands: (def.commands || []).map(function (c) { return { id: c && c.id, label: c && c.label, keywords: (c && c.keywords) || [], defaultKey: (c && c.defaultKey) == null ? null : c.defaultKey, hasRun: !!(c && typeof c.run === 'function') }; }),
    settings: def.settings || [] };
  var err = __cmRegister(JSON.stringify(meta));
  if (err) { __cmLog('plugin ' + String(def.id) + ' rejected: ' + err); return; }
  __cmDefs[def.id] = def;
};
function __cmApi(pid) {
  if (__cmApis[pid]) return __cmApis[pid];
  var call = function (m, a) { return JSON.parse(__cmCall(pid, m, JSON.stringify(a === undefined ? null : a))); };
  var subs = { timer: [], settings: [] }; __cmSubs[pid] = subs;
  var off = function (list, cb) { return function () { var i = list.indexOf(cb); if (i >= 0) list.splice(i, 1); }; };
  var api = {
    appVersion: call('appVersion'),
    extractSelection: function () { return call('extract'); },
    jumpToSource: function (t) { return Promise.resolve(call('jump', t)); },
    flowApps: function () { return Promise.resolve(call('flowApps')); },
    flowPost: function (id, route, body) { return Promise.resolve(call('flowPost', [id, route, body])); },
    docInfo: function () { return call('docInfo'); },
    showToast: function (m) { call('toast', String(m)); },
    storage: { get: function (k) { return call('storageGet', k); }, set: function (k, v) { call('storageSet', [k, v === undefined ? null : v]); } },
    settings: { get: function (k) { return call('settingGet', k); }, onChanged: function (cb) { subs.settings.push(cb); return off(subs.settings, cb); } },
    timer: {
      get: function () { return call('timerGet'); },
      onChanged: function (cb) { subs.timer.push(cb); call('timerSubscribe'); return off(subs.timer, cb); },
      start: function () { call('timer', ['start']); }, pause: function () { call('timer', ['pause']); },
      reset: function () { call('timer', ['reset']); }, selectMode: function (m) { call('timer', ['selectMode', m]); },
      loadPreset: function (m) { call('timer', ['loadPreset', m]); }, setActiveMs: function (ms) { call('timer', ['setActiveMs', ms]); }
    }
  };
  __cmApis[pid] = api;
  return api;
}
function __cmFail(pid, e) { __cmCall(pid, 'error', JSON.stringify(String((e && e.message) || e))); }
globalThis.__cmActivate = function (pid) {
  var def = __cmDefs[pid]; if (!def || typeof def.activate !== 'function') return;
  try { var r = def.activate(__cmApi(pid)); if (r && typeof r.then === 'function') r.then(null, function (e) { __cmFail(pid, e); }); } catch (e) { __cmFail(pid, e); }
};
globalThis.__cmRun = function (cmdId) {
  var pid = cmdId.split('.')[0]; var def = __cmDefs[pid]; if (!def) return;
  var cmd = (def.commands || []).filter(function (c) { return c.id === cmdId; })[0]; if (!cmd) return;
  try { var r = cmd.run(__cmApi(pid)); if (r && typeof r.then === 'function') r.then(null, function (e) { __cmFail(pid, e); }); } catch (e) { __cmFail(pid, e); }
};
globalThis.__cmNotifyTimer = function (json) {
  var s = JSON.parse(json);
  Object.keys(__cmSubs).forEach(function (pid) { __cmSubs[pid].timer.slice().forEach(function (cb) { try { cb(s); } catch (e) {} }); });
};
globalThis.__cmNotifySetting = function (pid, key, json) {
  var subs = __cmSubs[pid]; if (!subs) return; var v = JSON.parse(json);
  subs.settings.slice().forEach(function (cb) { try { cb(key, v); } catch (e) {} });
};
"#;

/// `validateSettings`, roughly: keep well-formed entries of known types.
fn valid_settings(raw: &Value) -> Result<Vec<Value>, String> {
    let Some(list) = raw.as_array() else { return if raw.is_null() { Ok(Vec::new()) } else { Err("settings must be an array".into()) } };
    let mut out = Vec::new();
    let mut seen = Vec::new();
    for s in list {
        let key = s.get("key").and_then(Value::as_str).filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).ok_or("a setting key is invalid")?;
        if seen.contains(&key) {
            return Err(format!("duplicate setting key \"{key}\""));
        }
        s.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()).ok_or(format!("setting \"{key}\" has no label"))?;
        let ty = s.get("type").and_then(Value::as_str).unwrap_or("");
        if !["boolean", "text", "multiline", "number", "select", "info"].contains(&ty) {
            continue;
        }
        seen.push(key);
        out.push(s.clone());
    }
    Ok(out)
}

/// A setting's value: the stored one when it fits the type, else the default
/// (`effectivePluginSettingValue`).
pub fn setting_value(def: &Value, stored: Option<&Value>) -> Value {
    let ty = def.get("type").and_then(Value::as_str).unwrap_or("");
    let fits = |v: &Value| match ty {
        "boolean" => v.is_boolean(),
        "number" => v.as_f64().is_some_and(f64::is_finite),
        "text" | "multiline" => v.is_string(),
        "select" => v.as_str().is_some_and(|s| def.get("options").and_then(Value::as_array).is_some_and(|o| o.iter().any(|x| x == s))),
        _ => false,
    };
    match stored {
        Some(v) if fits(v) => v.clone(),
        _ => def.get("default").cloned().unwrap_or(Value::Null),
    }
}

impl Shared {
    fn bag(&mut self, pid: &str) -> &mut serde_json::Map<String, Value> {
        let e = self.storage.entry(pid.to_string()).or_insert_with(|| json!({}));
        if !e.is_object() {
            *e = json!({});
        }
        e.as_object_mut().unwrap()
    }

    /// One API call from plugin code (`createPluginApi`).
    fn call(&mut self, pid: &str, method: &str, arg: Value) -> Value {
        match method {
            "appVersion" => json!(self.app_version),
            "toast" => {
                self.effects.push(Effect::Toast(arg.as_str().unwrap_or("").chars().take(300).collect()));
                Value::Null
            }
            "error" => {
                self.errors.push(format!("{pid}: {}", arg.as_str().unwrap_or("")));
                Value::Null
            }
            "docInfo" => match self.docs.first() {
                Some(d) => json!({ "docId": d.doc_id.clone().unwrap_or_default(), "docTitle": d.title }),
                None => Value::Null,
            },
            "extract" => {
                let Some(d) = self.docs.first().cloned() else { return json!({ "ok": false, "error": "no-active-doc" }) };
                // Extract first, so a failure never mints an id onto the file.
                match cardmirror_core::plugin_extract::extract(&d.doc, d.sel.0, d.sel.1, d.doc_id.as_deref().unwrap_or(""), &d.title) {
                    Err(e) => json!({ "ok": false, "error": e }),
                    Ok(items) => {
                        let (doc_id, items) = match d.doc_id.clone() {
                            Some(id) => (id, items),
                            None => {
                                let id = cardmirror_core::new_heading_id();
                                self.docs[0].doc_id = Some(id.clone());
                                self.effects.push(Effect::SetDocId { tab: d.tab, id: id.clone() });
                                let items = cardmirror_core::plugin_extract::extract(&d.doc, d.sel.0, d.sel.1, &id, &d.title).unwrap_or(items);
                                (id, items)
                            }
                        };
                        json!({ "ok": true, "docId": doc_id, "docTitle": d.title, "items": items })
                    }
                }
            }
            "jump" => {
                let Some(src) = arg.as_str().and_then(cardmirror_core::plugin_extract::parse_token) else { return json!({ "ok": false, "error": "bad-request" }) };
                let Some(d) = self.docs.iter().find(|d| d.doc_id.as_deref() == Some(src.doc_id.as_str())) else {
                    return json!({ "ok": false, "error": "doc-not-open", "docTitle": src.doc_title });
                };
                match cardmirror_core::plugin_extract::resolve_source(&d.doc, &src) {
                    Some(para) => {
                        self.effects.push(Effect::Jump { tab: d.tab, para });
                        json!({ "ok": true })
                    }
                    None => json!({ "ok": false, "error": "not-found", "docTitle": src.doc_title }),
                }
            }
            "flowApps" => flow_apps(),
            "flowPost" => {
                let a = arg.as_array().cloned().unwrap_or_default();
                let id = a.first().and_then(Value::as_str).unwrap_or("");
                let route = a.get(1).and_then(Value::as_str).unwrap_or("");
                flow_post(id, route, a.get(2).unwrap_or(&Value::Null))
            }
            "storageGet" => {
                let k = arg.as_str().unwrap_or("");
                self.bag(pid).get(k).cloned().unwrap_or(Value::Null)
            }
            "storageSet" => {
                let a = arg.as_array().cloned().unwrap_or_default();
                if let Some(k) = a.first().and_then(Value::as_str) {
                    let v = a.get(1).cloned().unwrap_or(Value::Null);
                    self.bag(pid).insert(k.to_string(), v);
                    self.storage_dirty = true;
                }
                Value::Null
            }
            "settingGet" => {
                let k = arg.as_str().unwrap_or("");
                let def = self.registered.iter().find(|r| r.id == pid).and_then(|r| r.settings.iter().find(|s| s["key"] == k).cloned());
                match def.filter(|d| d["type"] != "info") {
                    Some(d) => {
                        let stored = self.bag(pid).get("__settings").and_then(|s| s.get(k)).cloned();
                        setting_value(&d, stored.as_ref())
                    }
                    None => Value::Null,
                }
            }
            "timerGet" => self.timer.clone(),
            "timerSubscribe" => {
                self.timer_subscribers = true;
                Value::Null
            }
            "timer" => {
                let a = arg.as_array().cloned().unwrap_or_default();
                let op = a.first().and_then(Value::as_str).unwrap_or("").to_string();
                self.effects.push(Effect::Timer(op, a.get(1).cloned().unwrap_or(Value::Null)));
                Value::Null
            }
            _ => Value::Null,
        }
    }

    /// `__registerCardMirrorPlugin`'s checks. Err = why it was refused.
    fn register(&mut self, meta: &Value) -> Result<(), String> {
        let id = meta.get("id").and_then(Value::as_str).filter(|id| id_ok(id)).ok_or("bad plugin id")?.to_string();
        if meta.get("apiVersion").and_then(Value::as_u64) != Some(PLUGIN_API_VERSION) {
            return Err(format!("needs plugin API version {}", meta["apiVersion"]));
        }
        if self.registered.iter().any(|r| r.id == id) {
            return Err("already registered".into());
        }
        let name = meta.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).ok_or("missing name")?.to_string();
        let mut commands = Vec::new();
        for c in meta.get("commands").and_then(Value::as_array).into_iter().flatten() {
            let cid = c.get("id").and_then(Value::as_str).unwrap_or("");
            if !cid.starts_with(&format!("{id}.")) || cid.len() <= id.len() + 1 {
                return Err(format!("command \"{cid}\" must start with \"{id}.\""));
            }
            let label = c.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()).ok_or(format!("command \"{cid}\" has no label"))?;
            if c.get("hasRun") != Some(&Value::Bool(true)) {
                return Err(format!("command \"{cid}\" has no run()"));
            }
            let keys = match c.get("defaultKey") {
                Some(Value::String(k)) => vec![k.clone()],
                Some(Value::Array(a)) => a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect(),
                _ => Vec::new(),
            };
            let keywords = c.get("keywords").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect()).unwrap_or_default();
            commands.push(Command { id: cid.into(), label: label.into(), keywords, default_keys: keys });
        }
        let settings = valid_settings(meta.get("settings").unwrap_or(&Value::Null))?;
        self.registered.push(Registered { id, name, commands, settings });
        Ok(())
    }
}

impl Host {
    pub fn new(app_version: &str, storage_path: Option<PathBuf>) -> Option<Host> {
        let rt = Runtime::new().ok()?;
        let ctx = Context::full(&rt).ok()?;
        let storage = storage_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<serde_json::Map<String, Value>>(&t).ok()).unwrap_or_default();
        let shared = Rc::new(RefCell::new(Shared { storage, app_version: app_version.into(), ..Default::default() }));
        let ok = ctx.with(|ctx| -> rquickjs::Result<()> {
            let g = ctx.globals();
            g.set("__cmLog", Function::new(ctx.clone(), |s: String| eprintln!("[plugin] {s}"))?)?;
            let sh = shared.clone();
            g.set(
                "__cmCall",
                Function::new(ctx.clone(), move |pid: String, method: String, arg: String| -> String {
                    let arg: Value = serde_json::from_str(&arg).unwrap_or(Value::Null);
                    sh.borrow_mut().call(&pid, &method, arg).to_string()
                })?,
            )?;
            let sh = shared.clone();
            g.set(
                "__cmRegister",
                Function::new(ctx.clone(), move |meta: String| -> String {
                    let meta: Value = serde_json::from_str(&meta).unwrap_or(Value::Null);
                    sh.borrow_mut().register(&meta).err().unwrap_or_default()
                })?,
            )?;
            ctx.eval::<(), _>(PRELUDE)
        });
        ok.ok()?;
        Some(Host { rt, ctx, shared, storage_path })
    }

    fn drain(&self) {
        let mut n = 0;
        while self.rt.is_job_pending() && n < 10_000 {
            let _ = self.rt.execute_pending_job();
            n += 1;
        }
    }

    /// Run a bundle; then activate what it registered. Err = why it failed.
    pub fn load(&self, source: &str) -> Result<Vec<String>, String> {
        let before: Vec<String> = self.shared.borrow().registered.iter().map(|r| r.id.clone()).collect();
        self.ctx.with(|ctx| ctx.eval::<(), _>(source).catch(&ctx).map_err(|e| e.to_string()))?;
        self.drain();
        let new: Vec<String> = self.shared.borrow().registered.iter().map(|r| r.id.clone()).filter(|id| !before.contains(id)).collect();
        for id in &new {
            let id = id.clone();
            self.ctx.with(|ctx| -> rquickjs::Result<()> {
                let f: Function = ctx.globals().get("__cmActivate")?;
                f.call::<_, ()>((id,))
            })
            .map_err(|e| e.to_string())?;
        }
        self.drain();
        Ok(new)
    }

    pub fn registered(&self) -> Vec<Registered> {
        self.shared.borrow().registered.clone()
    }

    /// Run a command with the open documents (the focused one first) and
    /// the timer as plugin code will see them; returns what it asked for.
    pub fn run(&self, command: &str, docs: Vec<DocView>, timer: Value) -> (Vec<Effect>, Vec<String>) {
        {
            let mut s = self.shared.borrow_mut();
            s.docs = docs;
            s.timer = timer;
        }
        let id = command.to_string();
        let _ = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            let f: Function = ctx.globals().get("__cmRun")?;
            f.call::<_, ()>((id,))
        });
        self.drain();
        self.finish()
    }

    /// Hand subscribers a new timer snapshot (only when someone listens).
    pub fn notify_timer(&self, snapshot: Value, docs: Vec<DocView>) -> (Vec<Effect>, Vec<String>) {
        if !self.shared.borrow().timer_subscribers {
            return (Vec::new(), Vec::new());
        }
        {
            let mut s = self.shared.borrow_mut();
            s.timer = snapshot.clone();
            s.docs = docs;
        }
        let j = snapshot.to_string();
        let _ = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            let f: Function = ctx.globals().get("__cmNotifyTimer")?;
            f.call::<_, ()>((j,))
        });
        self.drain();
        self.finish()
    }

    pub fn wants_timer(&self) -> bool {
        self.shared.borrow().timer_subscribers
    }

    /// A plugin setting's stored value (for the settings controls).
    pub fn setting(&self, pid: &str, def: &Value) -> Value {
        let mut s = self.shared.borrow_mut();
        let stored = s.bag(pid).get("__settings").and_then(|v| v.get(def["key"].as_str().unwrap_or(""))).cloned();
        setting_value(def, stored.as_ref())
    }

    /// Store a plugin setting and tell its `onChanged` listeners.
    pub fn set_setting(&self, pid: &str, key: &str, value: Value) {
        {
            let mut s = self.shared.borrow_mut();
            let bag = s.bag(pid);
            let settings = bag.entry("__settings").or_insert_with(|| json!({}));
            if !settings.is_object() {
                *settings = json!({});
            }
            settings.as_object_mut().unwrap().insert(key.into(), value.clone());
            s.storage_dirty = true;
        }
        let (p, k, v) = (pid.to_string(), key.to_string(), value.to_string());
        let _ = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            let f: Function = ctx.globals().get("__cmNotifySetting")?;
            f.call::<_, ()>((p, k, v))
        });
        self.drain();
        self.save_storage();
    }

    fn save_storage(&self) {
        let mut s = self.shared.borrow_mut();
        if !s.storage_dirty {
            return;
        }
        s.storage_dirty = false;
        if let Some(p) = &self.storage_path {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = crate::persist::write_atomic(p, serde_json::to_string(&s.storage).unwrap_or_default().as_bytes());
        }
    }

    fn finish(&self) -> (Vec<Effect>, Vec<String>) {
        self.save_storage();
        let mut s = self.shared.borrow_mut();
        (std::mem::take(&mut s.effects), std::mem::take(&mut s.errors))
    }
}

/// `timerSnapshot` for plugins.
pub fn timer_snapshot(rs: &crate::reading::ReadingSettings, now: i64) -> Value {
    use cardmirror_core::timer::Mode;
    let t = &rs.timer;
    let mode = |m: Mode| match m {
        Mode::Speech => "speech",
        Mode::AffPrep => "affPrep",
        Mode::NegPrep => "negPrep",
    };
    let presets: Vec<f64> = rs.speech_presets.iter().copied().take(if rs.show_fourth_preset { 4 } else { 3 }).collect();
    json!({
        "mode": mode(t.mode),
        "running": t.running,
        "speechMs": if t.mode == Mode::Speech { t.visible_ms(now) } else if t.stopwatch { t.stopwatch_base_ms } else { t.speech_base_ms },
        "affPrepMs": t.prep_ms(true, now),
        "negPrepMs": t.prep_ms(false, now),
        "stopwatch": t.is_stopwatch(),
        "expiredMode": t.expired.map(mode),
        "speechTotalMs": t.speech_total_ms,
        "prepTotalMs": t.prep_total_ms,
        "presets": presets,
        "at": now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_registers_runs_and_uses_the_api() {
        let dir = std::env::temp_dir().join(format!("cm-plugin-test-{}", std::process::id()));
        let host = Host::new("1.0.0", Some(dir.join("storage.json"))).unwrap();
        let src = r#"
          window.__registerCardMirrorPlugin({
            id: 'demo', name: 'Demo', apiVersion: 1,
            settings: [{ key: 'greeting', label: 'Greeting', type: 'text', default: 'hi' }],
            commands: [{ id: 'demo.go', label: 'Go', defaultKey: 'Mod-Alt-g', run: async (api) => {
              const r = api.extractSelection();
              api.storage.set('count', (api.storage.get('count') || 0) + 1);
              api.showToast(api.settings.get('greeting') + ' ' + (r.ok ? r.items.map(i => i.kind + ':' + i.text).join('|') : r.error));
              const j = await api.jumpToSource(r.items[0].source);
              api.showToast('jump ' + j.ok);
              api.timer.loadPreset(6);
            } }],
          });
          window.__registerCardMirrorPlugin({ id: 'Bad Id', name: 'x', apiVersion: 1, commands: [] });
        "#;
        assert_eq!(host.load(src).unwrap(), vec!["demo".to_string()]);
        let r = host.registered();
        assert_eq!(r[0].commands[0].default_keys, vec!["Mod-Alt-g".to_string()]);
        let mut doc = Doc::new(vec![cardmirror_core::Para::text_para(cardmirror_core::Kind::Tag, "A tag"), cardmirror_core::Para::text_para(cardmirror_core::Kind::Normal, "body")]);
        doc.paras[0].id = Some("h1".into());
        let view = DocView { tab: 0, doc_id: Some("d1".into()), title: "T".into(), doc, sel: (Pos::new(1, 1), Pos::new(1, 1)) };
        let (effects, errors) = host.run("demo.go", vec![view], json!({}));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(effects[0], Effect::Toast("hi tag:A tag".into()));
        assert_eq!(effects[1], Effect::Jump { tab: 0, para: 0 });
        assert_eq!(effects[2], Effect::Toast("jump true".into()));
        assert_eq!(effects[3], Effect::Timer("loadPreset".into(), json!(6)));
        host.set_setting("demo", "greeting", json!("hello"));
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("storage.json")).unwrap()).unwrap();
        assert_eq!(stored["demo"]["count"], 1);
        assert_eq!(stored["demo"]["__settings"]["greeting"], "hello");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flow_apps_from_the_bridge_folder() {
        let dir = std::env::temp_dir().join(format!("cm-bridge-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("myflow.json"), r#"{"schema":1,"app":"My Flow","appVersion":"2.0","kind":"flow"}"#).unwrap();
        std::fs::write(dir.join("editor.json"), r#"{"schema":1,"app":"Ed","appVersion":"1","kind":"editor"}"#).unwrap();
        std::env::set_var("CARDMIRROR_BRIDGE_DIR", &dir);
        let apps = flow_apps();
        assert_eq!(apps, json!([{ "id": "myflow", "app": "My Flow", "appVersion": "2.0", "schema": 1, "kind": "flow", "running": false }]));
        assert_eq!(flow_post("myflow", "x", &json!({})), json!({ "ok": false, "error": "app-not-running" }));
        assert_eq!(flow_post("nope", "x", &json!({})), json!({ "ok": false, "error": "no-such-app" }));
        std::env::remove_var("CARDMIRROR_BRIDGE_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }
}
