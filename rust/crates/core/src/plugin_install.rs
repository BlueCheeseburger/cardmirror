//! Installing plugins from GitHub, the pure part (`apps/desktop/src/plugin-manager.ts`).
//! A plugin repo publishes two release assets, `cardmirror-plugin.json` and
//! `plugin.js`; installs live in `plugins/<id>/`, the folder the desktop app
//! uses, so a plugin installed in either shows up in both. Plugins are
//! full-trust code, so the installer only fetches from a curated allowlist.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::Path;

use regex::Regex;
use serde_json::{Map, Value};

pub const MANIFEST_NAME: &str = "cardmirror-plugin.json";
pub const BUNDLE_NAME: &str = "plugin.js";
pub const PLUGIN_API_VERSION: u64 = 1;
/// A release asset larger than this is refused.
pub const MAX_ASSET_BYTES: usize = 5 * 1024 * 1024;

/// Curated install sources: the floor when neither the relay nor its cached
/// copy is available (`PLUGIN_INSTALL_ALLOWLIST`).
pub const BAKED_ALLOWLIST: &[&str] = &["shreerammodi/ebb", "bluecheeseburger/policy-flow"];
/// This fork's own plugins, always allowed on top of whichever list resolved
/// (the relay's list replaces the baked one and doesn't know these).
pub const FORK_ALLOWLIST: &[&str] = &["bluecheeseburger/policy-flow"];
const ALLOWLIST_MAX_ENTRIES: usize = 200;
const DIRECTORY_MAX_ENTRIES: usize = 200;
const DIRECTORY_STR_MAX: usize = 400;

/// `parseRepoRef`: `owner/repo` or a github.com URL.
pub fn parse_repo_ref(input: &str) -> Option<(String, String)> {
    let s = input.trim();
    let short = Regex::new(r"^([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)$").unwrap();
    let url = Regex::new(r"^https://(?:www\.)?github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?(?:[/?#].*)?$").unwrap();
    let c = short.captures(s).or_else(|| url.captures(s))?;
    Some((c[1].to_string(), c[2].to_string()))
}

/// `compareVersions`: x.y.z, and a prerelease (`-beta.17`) below its release,
/// numeric parts compared as numbers. Like the desktop, only the text up to a
/// second `-` counts as the prerelease, and a non-number part reads as 0.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    enum Pre {
        Num(u64),
        Str(String),
    }
    fn lead_int(s: &str) -> u64 {
        let digits: String = s.trim_start().chars().take_while(char::is_ascii_digit).collect();
        digits.parse().unwrap_or(0)
    }
    fn parse(v: &str) -> (Vec<u64>, Option<Vec<Pre>>) {
        let mut parts = v.splitn(3, '-');
        let main = parts.next().unwrap_or("");
        let pre = parts.next();
        (
            main.split('.').map(lead_int).collect(),
            pre.map(|p| p.split('.').map(|x| if !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()) { Pre::Num(x.parse().unwrap_or(0)) } else { Pre::Str(x.to_string()) }).collect()),
        )
    }
    let (ma, pa) = parse(a);
    let (mb, pb) = parse(b);
    for i in 0..3 {
        let o = ma.get(i).copied().unwrap_or(0).cmp(&mb.get(i).copied().unwrap_or(0));
        if o.is_ne() {
            return o;
        }
    }
    match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            for i in 0..x.len().max(y.len()) {
                let (Some(p), Some(q)) = (x.get(i), y.get(i)) else {
                    return if x.get(i).is_none() { Ordering::Less } else { Ordering::Greater };
                };
                match (p, q) {
                    (Pre::Num(m), Pre::Num(n)) => {
                        if m != n {
                            return m.cmp(n);
                        }
                    }
                    (Pre::Str(m), Pre::Str(n)) => {
                        if m != n {
                            return m.cmp(n);
                        }
                    }
                    (Pre::Num(m), Pre::Str(n)) => {
                        let m = m.to_string();
                        if &m != n {
                            return m.cmp(n);
                        }
                    }
                    (Pre::Str(m), Pre::Num(n)) => {
                        let n = n.to_string();
                        if m != &n {
                            return m.cmp(&n);
                        }
                    }
                }
            }
            Ordering::Equal
        }
    }
}

/// A plugin's manifest. The original object is kept, so fields this app
/// doesn't know survive being written back.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub min_app_version: Option<String>,
    /// Where it was installed from ("owner/repo"), stamped at install.
    pub repo: Option<String>,
    raw: Map<String, Value>,
}

impl Manifest {
    /// The manifest as written to disk (pretty, with `repo` stamped).
    pub fn to_json(&self) -> String {
        let mut m = self.raw.clone();
        if let Some(r) = &self.repo {
            m.insert("repo".into(), Value::String(r.clone()));
        }
        serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default()
    }
}

/// Whether `id` is a safe plugin folder name (`ID_RE`, no Windows device names).
pub fn id_ok(id: &str) -> bool {
    let shape = Regex::new(r"^[a-z0-9][a-z0-9-]*$").unwrap();
    let reserved = Regex::new(r"(?i)^(con|prn|aux|nul|com\d|lpt\d)$").unwrap();
    shape.is_match(id) && !reserved.is_match(id)
}

/// `validateManifest`.
pub fn validate_manifest(v: &Value) -> Result<Manifest, String> {
    let m = v.as_object().ok_or("manifest is not an object")?;
    let id = m.get("id").and_then(Value::as_str).filter(|s| id_ok(s)).ok_or("bad plugin id")?.to_string();
    let name = m.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("missing name")?.to_string();
    let version = m.get("version").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("missing version")?.to_string();
    if m.get("apiVersion").and_then(Value::as_f64) != Some(PLUGIN_API_VERSION as f64) {
        let got = m.get("apiVersion").map_or("undefined".to_string(), |x| x.to_string());
        return Err(format!("plugin needs apiVersion {got}; this CardMirror supports {PLUGIN_API_VERSION}"));
    }
    let text = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(Manifest { id, name, version, description: text("description"), author: text("author"), min_app_version: text("minAppVersion"), repo: text("repo"), raw: m.clone() })
}

/// Guard against an id hijack: a second repo publishing a manifest with an
/// id an installed plugin owns would overwrite it. A same-repo reinstall (the
/// update path) is fine; an existing install with no stored repo can't be
/// proven to match, so it blocks.
pub fn check_install_collision(existing: Option<&Manifest>, repo: &str) -> Option<String> {
    let e = existing?;
    if e.repo.as_deref() == Some(repo) {
        return None;
    }
    Some(format!("A different plugin (\"{}\") already owns the id \"{}\". Uninstall it first.", e.repo.as_deref().unwrap_or("unknown source"), e.id))
}

/// The effective allowlist from a relay's answer, if it is one: `repos` as
/// owner/repo strings, lower-cased. Empty or malformed reads as a failed
/// fetch (so a server hiccup falls back to the cache and the baked list
/// rather than blocking everything).
pub fn parse_allowlist_response(body: &Value) -> Option<BTreeSet<String>> {
    let repos = body.get("repos")?.as_array()?;
    let slug = Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap();
    let out: BTreeSet<String> = repos.iter().take(ALLOWLIST_MAX_ENTRIES).filter_map(Value::as_str).map(str::trim).filter(|r| slug.is_match(r)).map(str::to_lowercase).collect();
    if out.is_empty() { None } else { Some(out) }
}

/// The baked floor.
pub fn baked_allowlist() -> BTreeSet<String> {
    BAKED_ALLOWLIST.iter().map(|s| s.to_string()).collect()
}

/// `list` plus the fork's own plugins (`currentAllowlist`).
pub fn with_fork_plugins(mut list: BTreeSet<String>) -> BTreeSet<String> {
    list.extend(FORK_ALLOWLIST.iter().map(|s| s.to_string()));
    list
}

/// `checkInstallAllowed`: `None` to allow, a message to block (case-insensitive).
pub fn check_install_allowed(owner_repo: &str, allowlist: &BTreeSet<String>) -> Option<String> {
    if allowlist.contains(&owner_repo.to_lowercase()) {
        None
    } else {
        Some("This repository is not on the curated plugin list.".into())
    }
}

/// One entry of the relay's plugin directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub repo: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
}

fn directory_string(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(DIRECTORY_STR_MAX).collect())
}

/// The relay's directory, kept to repos the install check allows (Browse
/// must never offer what Install would refuse); malformed rows are dropped.
/// `unlocked`: list every repo, not only the curated ones.
pub fn parse_directory(body: &Value, allowlist: &BTreeSet<String>, unlocked: bool) -> Result<Vec<DirectoryEntry>, String> {
    let list = body.get("plugins").and_then(Value::as_array).ok_or("The plugin directory looked malformed.")?;
    let slug = Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap();
    let mut out = Vec::new();
    for item in list.iter().take(DIRECTORY_MAX_ENTRIES) {
        let Some(o) = item.as_object() else { continue };
        let repo = o.get("repo").and_then(Value::as_str).map(|r| r.trim().to_lowercase()).unwrap_or_default();
        if !slug.is_match(&repo) || !(unlocked || allowlist.contains(&repo)) {
            continue;
        }
        let f = |k: &str| o.get(k).and_then(directory_string);
        out.push(DirectoryEntry { repo, name: f("name"), description: f("description"), author: f("author"), version: f("version") });
    }
    Ok(out)
}

/// Read an installed plugin's manifest (`readInstalledManifest`).
pub fn read_installed_manifest(plugins_dir: &Path, id: &str) -> Option<Manifest> {
    if !id_ok(id) {
        return None;
    }
    let raw = std::fs::read_to_string(plugins_dir.join(id).join(MANIFEST_NAME)).ok()?;
    validate_manifest(&serde_json::from_str(&raw).ok()?).ok()
}

/// Write an install: the manifest and bundle, each through a temp file and a
/// rename so a crash never leaves half a file (`commitPendingInstall`).
pub fn write_install(plugins_dir: &Path, m: &Manifest, bundle: &str) -> std::io::Result<()> {
    if !id_ok(&m.id) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad plugin id"));
    }
    let dir = plugins_dir.join(&m.id);
    std::fs::create_dir_all(&dir)?;
    for (name, text) in [(MANIFEST_NAME, m.to_json()), (BUNDLE_NAME, bundle.to_string())] {
        let fin = dir.join(name);
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &fin)?;
    }
    Ok(())
}

/// `uninstallPlugin`: remove a plugin's folder (an unsafe id removes nothing).
pub fn uninstall(plugins_dir: &Path, id: &str) -> std::io::Result<()> {
    if !id_ok(id) {
        return Ok(());
    }
    let dir = plugins_dir.join(id);
    if dir.is_dir() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn repo_refs() {
        let ok = |s: &str| parse_repo_ref(s);
        assert_eq!(ok("smodi/cardmirror-ebb"), Some(("smodi".into(), "cardmirror-ebb".into())));
        assert_eq!(ok("https://github.com/smodi/cardmirror-ebb"), Some(("smodi".into(), "cardmirror-ebb".into())));
        assert_eq!(ok("https://github.com/smodi/cardmirror-ebb.git"), Some(("smodi".into(), "cardmirror-ebb".into())));
        assert_eq!(ok("https://github.com/smodi/cardmirror-ebb/releases"), Some(("smodi".into(), "cardmirror-ebb".into())));
        assert_eq!(ok("  https://www.github.com/a/b?tab=x "), Some(("a".into(), "b".into())));
        assert_eq!(ok("https://gitlab.com/a/b"), None);
        assert_eq!(ok("not a ref"), None);
        assert_eq!(ok(""), None);
        // Not just any host that ends in github.com.
        assert_eq!(ok("https://evilgithub.com/a/b"), None);
        assert_eq!(ok("http://github.com/a/b"), None);
    }

    #[test]
    fn versions_order_like_the_desktop() {
        use Ordering::*;
        assert_eq!(compare_versions("1.2.0", "1.1.9"), Greater);
        assert_eq!(compare_versions("0.1.0", "0.1.0"), Equal);
        // A release beats its own prerelease; prereleases order numerically.
        assert_eq!(compare_versions("0.1.0", "0.1.0-beta.17"), Greater);
        assert_eq!(compare_versions("0.1.0-beta.18", "0.1.0-beta.17"), Greater);
        assert_eq!(compare_versions("0.1.0-beta.2", "0.1.0-beta.10"), Less);
        // A shorter prerelease is lower; missing parts are 0; a non-number part is 0.
        assert_eq!(compare_versions("1.0.0-beta", "1.0.0-beta.1"), Less);
        assert_eq!(compare_versions("1.2", "1.2.0"), Equal);
        assert_eq!(compare_versions("1.x.0", "1.0.0"), Equal);
        assert_eq!(compare_versions("1.0.0-alpha", "1.0.0-beta"), Less);
    }

    fn good() -> Value {
        json!({"id": "cardmirror-ebb", "name": "ebb Flow Integration", "version": "0.1.0", "apiVersion": 1})
    }

    #[test]
    fn manifests() {
        let m = validate_manifest(&good()).unwrap();
        assert_eq!((m.id.as_str(), m.name.as_str(), m.version.as_str()), ("cardmirror-ebb", "ebb Flow Integration", "0.1.0"));
        let with = |k: &str, v: Value| {
            let mut g = good();
            g[k] = v;
            g
        };
        assert!(validate_manifest(&with("id", json!("../evil"))).is_err());
        assert!(validate_manifest(&with("id", json!("Upper"))).is_err());
        assert!(validate_manifest(&with("id", Value::Null)).is_err());
        assert!(validate_manifest(&with("apiVersion", json!(99))).unwrap_err().contains("apiVersion 99"));
        assert!(validate_manifest(&with("version", json!(7))).is_err());
        assert!(validate_manifest(&with("name", json!(""))).is_err());
        // Windows device names are never folder names.
        for bad in ["con", "com1", "LPT9", "nul", "aux", "prn"] {
            assert!(validate_manifest(&with("id", json!(bad))).is_err(), "{bad}");
        }
        assert!(validate_manifest(&json!("nope")).is_err());
    }

    #[test]
    fn an_install_keeps_unknown_fields_and_stamps_its_repo() {
        let mut v = good();
        v["author"] = json!("Sam");
        v["futureField"] = json!({"x": 1});
        let mut m = validate_manifest(&v).unwrap();
        m.repo = Some("owner/demo".into());
        let back: Value = serde_json::from_str(&m.to_json()).unwrap();
        assert_eq!(back["futureField"]["x"], 1);
        assert_eq!(back["repo"], "owner/demo");
        assert_eq!(validate_manifest(&back).unwrap().repo.as_deref(), Some("owner/demo"));
    }

    #[test]
    fn collisions() {
        let existing = Manifest { repo: Some("owner/demo".into()), ..validate_manifest(&json!({"id": "demo", "name": "Demo", "version": "1.0.0", "apiVersion": 1})).unwrap() };
        assert_eq!(check_install_collision(Some(&existing), "owner/demo"), None);
        assert!(check_install_collision(Some(&existing), "evil/demo").unwrap().contains("already owns the id"));
        assert_eq!(check_install_collision(None, "owner/demo"), None);
        let no_repo = Manifest { repo: None, ..existing };
        assert!(check_install_collision(Some(&no_repo), "owner/demo").unwrap().contains("already owns the id"));
    }

    #[test]
    fn the_allowlist_is_curated_case_blind_and_replaceable() {
        let baked = baked_allowlist();
        assert_eq!(check_install_allowed("shreerammodi/ebb", &baked), None);
        assert_eq!(check_install_allowed("BlueCheeseburger/policy-flow", &baked), None);
        assert_eq!(check_install_allowed("ShreeramModi/Ebb", &baked), None);
        assert!(check_install_allowed("somebody/some-plugin", &baked).unwrap().contains("curated"));
        // A served list replaces the baked one (that is what makes revocation possible)...
        let server = set(&["newauthor/new-plugin"]);
        assert_eq!(check_install_allowed("newauthor/new-plugin", &server), None);
        assert!(check_install_allowed("shreerammodi/ebb", &server).unwrap().contains("curated"));
        // ...except for the fork's own plugins, which are added to whichever list resolved.
        assert_eq!(check_install_allowed("bluecheeseburger/policy-flow", &with_fork_plugins(server)), None);
    }

    #[test]
    fn a_served_allowlist_is_parsed_strictly() {
        let s = parse_allowlist_response(&json!({"schema": 1, "repos": ["ShreeramModi/ebb", "shreerammodi/cardmirror-ebb"]})).unwrap();
        assert!(s.contains("shreerammodi/ebb"));
        assert_eq!(s.len(), 2);
        let s = parse_allowlist_response(&json!({"repos": ["ok/repo", "https://github.com/x/y", "", 42]})).unwrap();
        assert_eq!(s.into_iter().collect::<Vec<_>>(), ["ok/repo"]);
        // Empty or malformed is a failed fetch, not "block everything".
        assert!(parse_allowlist_response(&json!({"repos": []})).is_none());
        assert!(parse_allowlist_response(&json!({"repos": "nope"})).is_none());
        assert!(parse_allowlist_response(&Value::Null).is_none());
        assert!(parse_allowlist_response(&json!("[]")).is_none());
    }

    #[test]
    fn the_directory_is_folded_sanitized_and_kept_to_the_allowlist() {
        let allow = with_fork_plugins(set(&["good/one"]));
        let body = json!({"schema": 1, "plugins": [{"repo": "Good/One", "name": "  Neat Plugin ", "description": "Does things.", "version": "1.2.0"}]});
        assert_eq!(parse_directory(&body, &allow, false).unwrap(), vec![DirectoryEntry { repo: "good/one".into(), name: Some("Neat Plugin".into()), description: Some("Does things.".into()), author: None, version: Some("1.2.0".into()) }]);
        // Browse never offers what Install would refuse.
        let body = json!({"plugins": [{"repo": "good/one"}, {"repo": "unlisted/elsewhere", "name": "Sneaky"}]});
        assert_eq!(parse_directory(&body, &allow, false).unwrap().iter().map(|e| e.repo.as_str()).collect::<Vec<_>>(), ["good/one"]);
        // The fork's own plugins stay even when the relay's list omits them.
        let body = json!({"plugins": [{"repo": "good/one"}, {"repo": "BlueCheeseburger/policy-flow"}]});
        assert_eq!(parse_directory(&body, &allow, false).unwrap().iter().map(|e| e.repo.as_str()).collect::<Vec<_>>(), ["good/one", "bluecheeseburger/policy-flow"]);
        // Bad rows are dropped, not fatal.
        let body = json!({"plugins": [{"repo": "good/one"}, {"repo": "not a slug"}, 42, null, {"name": "no repo"}]});
        assert_eq!(parse_directory(&body, &allow, false).unwrap().len(), 1);
        assert!(parse_directory(&json!({"plugins": "nope"}), &allow, false).is_err());
        assert!(parse_directory(&json!({}), &allow, false).is_err());
        // Over-long text is cut.
        let long = "x".repeat(900);
        let e = &parse_directory(&json!({"plugins": [{"repo": "good/one", "name": long}]}), &allow, false).unwrap()[0];
        assert_eq!(e.name.as_ref().unwrap().chars().count(), 400);
    }

    #[test]
    fn installs_are_written_atomically_read_back_and_removed() {
        let dir = std::env::temp_dir().join(format!("cm-plugin-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = validate_manifest(&good()).unwrap();
        m.repo = Some("owner/ebb".into());
        write_install(&dir, &m, "console.log('hi')").unwrap();
        let p = dir.join("cardmirror-ebb");
        assert_eq!(std::fs::read_to_string(p.join(BUNDLE_NAME)).unwrap(), "console.log('hi')");
        assert!(!p.join(format!("{BUNDLE_NAME}.tmp")).exists() && !p.join(format!("{MANIFEST_NAME}.tmp")).exists());
        let back = read_installed_manifest(&dir, "cardmirror-ebb").unwrap();
        assert_eq!(back.repo.as_deref(), Some("owner/ebb"));
        // An unsafe id writes and removes nothing.
        let mut bad = m.clone();
        bad.id = "../evil".into();
        assert!(write_install(&dir, &bad, "x").is_err());
        uninstall(&dir, "../cardmirror-ebb").unwrap();
        assert!(p.exists());
        uninstall(&dir, "cardmirror-ebb").unwrap();
        assert!(!p.exists());
        assert!(read_installed_manifest(&dir, "cardmirror-ebb").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
