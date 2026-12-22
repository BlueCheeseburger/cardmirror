//! Auto-update, the pure part. The desktop app lets electron-updater read
//! `latest.yml` from its GitHub Releases; the native edition reads the
//! Releases list itself. Releases of this edition are tagged
//! `native-vX.Y.Z-bcb.N`, after the desktop app's `vX.Y.Z-bcb.N` they match
//! (up to 0.4.0 they had their own numbers), and an update is
//! only offered when the release publishes a SHA-256 for its installer.
//! Scheduling is `auto-check-schedule.ts`.

use semver::Version;
use serde::Deserialize;

/// Where the Releases list lives, and the page people can open by hand.
/// 100 (GitHub's most) so the desktop app's releases don't push this
/// edition's off the page.
pub const DEFAULT_FEED: &str = "https://api.github.com/repos/BlueCheeseburger/cardmirror/releases?per_page=100";
pub const RELEASES_URL: &str = "https://github.com/BlueCheeseburger/cardmirror/releases";
/// Tags of this edition's releases.
pub const TAG_PREFIX: &str = "native-v";
/// Automatic checks are at least this far apart (`AUTO_UPDATE_CHECK_GAP_MS`).
pub const AUTO_CHECK_GAP_MS: u64 = 15 * 60 * 1000;
/// "Pause update checks for 1 week" (tournament mode).
pub const PAUSE_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// An update newer than the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub tag: String,
    pub notes: String,
    /// The release's page.
    pub page: String,
    /// The installer for this platform, if the release has one.
    pub installer: Option<Asset>,
    /// A file holding its SHA-256. Without one the app won't install it.
    pub checksum: Option<Asset>,
}

/// The version a release tag names (`native-v0.2.0` or `v0.2.0`), if it is one.
pub fn tag_version(tag: &str) -> Option<Version> {
    let t = tag.strip_prefix(TAG_PREFIX)?;
    Version::parse(t).ok()
}

/// The newest published release of this edition that is newer than `current`
/// and has an installer for this OS and CPU. Drafts and other tags (the
/// desktop app's) are skipped; GitHub pre-releases count like any other (the
/// `cardmirror-rust` branch ships its builds as pre-releases), and a release
/// built only for other systems (the Linux-only previews) is passed over.
pub fn latest(releases: &[Release], current: &Version, os: &str, arch: &str) -> Option<Update> {
    let best = releases.iter().filter(|r| !r.draft && pick_installer(&r.assets, os, arch).is_some()).filter_map(|r| tag_version(&r.tag_name).map(|v| (v, r))).max_by(|a, b| a.0.cmp(&b.0))?;
    if &best.0 <= current {
        return None;
    }
    let (version, r) = best;
    let installer = pick_installer(&r.assets, os, arch).cloned();
    let checksum = installer.as_ref().and_then(|i| pick_checksum(&r.assets, &i.name)).cloned();
    Some(Update { version, tag: r.tag_name.clone(), notes: r.body.clone().unwrap_or_default(), page: if r.html_url.is_empty() { RELEASES_URL.to_string() } else { r.html_url.clone() }, installer, checksum })
}

/// Which installer files suit an OS, best first.
fn extensions(os: &str) -> &'static [&'static str] {
    match os {
        "macos" => &[".dmg"],
        "windows" => &["-setup.exe", ".exe"],
        "linux" => &[".AppImage", ".deb"],
        _ => &[],
    }
}

/// Words in a file name that mean a CPU.
fn arch_words(arch: &str) -> &'static [&'static str] {
    match arch {
        "x86_64" => &["x64", "x86_64", "amd64"],
        "aarch64" => &["aarch64", "arm64"],
        _ => &[],
    }
}

/// The installer for this OS and CPU: by extension, then by the CPU named in
/// the file (one naming another CPU is out; one naming none is fine).
pub fn pick_installer<'a>(assets: &'a [Asset], os: &str, arch: &str) -> Option<&'a Asset> {
    let mine = arch_words(arch);
    let others: Vec<&str> = ["x64", "x86_64", "amd64", "aarch64", "arm64"].into_iter().filter(|w| !mine.contains(w)).collect();
    for ext in extensions(os) {
        let of_ext: Vec<&Asset> = assets.iter().filter(|a| a.name.ends_with(ext) && !a.name.ends_with(".blockmap")).collect();
        if let Some(a) = of_ext.iter().find(|a| mine.iter().any(|w| a.name.to_lowercase().contains(w))) {
            return Some(a);
        }
        if let Some(a) = of_ext.iter().find(|a| !others.iter().any(|w| a.name.to_lowercase().contains(w))) {
            return Some(a);
        }
    }
    None
}

/// The file with an installer's SHA-256: its own `.sha256`, else a sums file.
pub fn pick_checksum<'a>(assets: &'a [Asset], installer: &str) -> Option<&'a Asset> {
    let own = format!("{installer}.sha256");
    assets.iter().find(|a| a.name == own).or_else(|| assets.iter().find(|a| matches!(a.name.to_lowercase().as_str(), "sha256sums" | "sha256sums.txt" | "checksums.txt" | "sha256sum.txt")))
}

/// The hash `file_name` has in a checksum file: `sha256sum`'s `<hex>  <name>`
/// lines (`*` marks binary mode), or a file that is nothing but one hash.
pub fn expected_sha256(text: &str, file_name: &str) -> Option<String> {
    let is_hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() == 1 && is_hex(lines[0]) {
        return Some(lines[0].to_lowercase());
    }
    for l in lines {
        let Some((hash, name)) = l.split_once(char::is_whitespace) else { continue };
        let name = name.trim().trim_start_matches('*');
        // Paths in a sums file count by their last part.
        if is_hex(hash) && name.rsplit(['/', '\\']).next() == Some(file_name) {
            return Some(hash.to_lowercase());
        }
    }
    None
}

/// Whether an automatic check is due (`planAutoCheck`): the first one always,
/// then every 15 minutes, and none while an update is already waiting.
pub fn auto_check_due(now_ms: u64, last_ms: Option<u64>, update_pending: bool) -> bool {
    if update_pending {
        return false;
    }
    match last_ms {
        None => true,
        Some(t) => now_ms.saturating_sub(t) >= AUTO_CHECK_GAP_MS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(n: &str) -> Asset {
        Asset { name: n.into(), browser_download_url: format!("https://x/{n}"), size: 1 }
    }

    fn rel(tag: &str, draft: bool, assets: &[&str]) -> Release {
        Release { tag_name: tag.into(), name: None, body: Some("notes".into()), draft, prerelease: false, html_url: format!("https://x/r/{tag}"), assets: assets.iter().map(|n| asset(n)).collect() }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn only_native_tags_are_versions() {
        assert_eq!(tag_version("native-v0.2.0"), Some(v("0.2.0")));
        assert_eq!(tag_version("native-v1.0.0-beta.2"), Some(v("1.0.0-beta.2")));
        // The desktop app's releases are not this edition's.
        assert_eq!(tag_version("v1.6.0-bcb.3"), None);
        assert_eq!(tag_version("native-vnope"), None);
        assert_eq!(tag_version("nightly"), None);
    }

    #[test]
    fn the_newest_newer_published_native_release_wins() {
        let rs = vec![
            rel("v9.9.9", false, &[]),
            rel("native-v0.2.0", false, &["CardMirror Native_0.2.0_x64.dmg"]),
            rel("native-v0.3.0", true, &[]), // a draft
            rel("native-v0.2.1", false, &["a_0.2.1_x64.dmg", "a_0.2.1_x64.dmg.sha256"]),
            rel("native-v0.1.0", false, &[]),
        ];
        let u = latest(&rs, &v("0.1.0"), "macos", "x86_64").unwrap();
        assert_eq!(u.version, v("0.2.1"));
        assert_eq!(u.installer.unwrap().name, "a_0.2.1_x64.dmg");
        assert_eq!(u.checksum.unwrap().name, "a_0.2.1_x64.dmg.sha256");
        assert_eq!(u.notes, "notes");
        // Nothing newer than what is running.
        assert!(latest(&rs, &v("0.2.1"), "macos", "x86_64").is_none());
        assert!(latest(&rs, &v("1.0.0"), "macos", "x86_64").is_none());
        assert!(latest(&[], &v("0.1.0"), "macos", "x86_64").is_none());
    }

    /// From 0.4.0 on, Native has the version of the Electron release it matches.
    #[test]
    fn releases_numbered_like_the_electron_app_follow_the_old_ones() {
        let tags = ["native-v0.4.0", "native-v1.19.0-bcb.1", "native-v1.19.0-bcb.1.1", "native-v1.19.0-bcb.2", "native-v1.19.0-bcb.10", "native-v1.20.0-bcb.1"];
        for w in tags.windows(2) {
            let rs = vec![rel(w[1], false, &["CardMirror-Native_x64-setup.exe"]), rel(w[0], false, &["CardMirror-Native_x64-setup.exe"])];
            assert_eq!(latest(&rs, &tag_version(w[0]).unwrap(), "windows", "x86_64").unwrap().tag, w[1]);
            assert!(latest(&rs, &tag_version(w[1]).unwrap(), "windows", "x86_64").is_none());
        }
    }

    #[test]
    fn a_prerelease_is_older_than_its_release() {
        let rs = vec![rel("native-v0.2.0-beta.1", false, &["N.AppImage"]), rel("native-v0.2.0", false, &["N.AppImage"])];
        assert_eq!(latest(&rs, &v("0.2.0-beta.1"), "linux", "x86_64").unwrap().version, v("0.2.0"));
        let only_beta = vec![rel("native-v0.2.0-beta.1", false, &["N.AppImage"])];
        assert!(latest(&only_beta, &v("0.2.0"), "linux", "x86_64").is_none());
        assert!(latest(&only_beta, &v("0.1.0"), "linux", "x86_64").is_some());
    }

    #[test]
    fn github_prereleases_are_offered_but_only_where_they_have_an_installer() {
        let mut linux_only = rel("native-v0.3.0", false, &["CardMirror Native_0.3.0_x86_64.AppImage", "SHA256SUMS"]);
        linux_only.prerelease = true;
        let rs = vec![linux_only, rel("native-v0.2.0", false, &["N_0.2.0_x64.dmg", "N_0.2.0_amd64.AppImage"])];
        // Linux gets the pre-release.
        assert_eq!(latest(&rs, &v("0.2.0"), "linux", "x86_64").unwrap().tag, "native-v0.3.0");
        // A Mac has nothing to install from it: the newest it can use.
        assert_eq!(latest(&rs, &v("0.1.0"), "macos", "x86_64").unwrap().tag, "native-v0.2.0");
        assert!(latest(&rs, &v("0.2.0"), "macos", "x86_64").is_none());
    }

    #[test]
    fn the_installer_follows_the_os_and_cpu() {
        let assets: Vec<Asset> = ["N_0.2.0_aarch64.dmg", "N_0.2.0_x64.dmg", "N_0.2.0_x64-setup.exe", "N_0.2.0_amd64.deb", "N_0.2.0_amd64.AppImage", "PKGBUILD", "N_0.2.0_x64-setup.exe.blockmap"].iter().map(|n| asset(n)).collect();
        assert_eq!(pick_installer(&assets, "macos", "aarch64").unwrap().name, "N_0.2.0_aarch64.dmg");
        assert_eq!(pick_installer(&assets, "macos", "x86_64").unwrap().name, "N_0.2.0_x64.dmg");
        assert_eq!(pick_installer(&assets, "windows", "x86_64").unwrap().name, "N_0.2.0_x64-setup.exe");
        // The AppImage is preferred over the .deb.
        assert_eq!(pick_installer(&assets, "linux", "x86_64").unwrap().name, "N_0.2.0_amd64.AppImage");
        // Nothing built for this CPU: none, rather than the wrong one.
        let only_arm = vec![asset("N_0.2.0_aarch64.dmg")];
        assert!(pick_installer(&only_arm, "macos", "x86_64").is_none());
        // A name that says no CPU suits any.
        let plain = vec![asset("CardMirror-Native.dmg")];
        assert!(pick_installer(&plain, "macos", "aarch64").is_some());
        assert!(pick_installer(&assets, "freebsd", "x86_64").is_none());
    }

    #[test]
    fn checksums_come_from_the_installers_own_file_or_a_sums_file() {
        let assets = vec![asset("a.dmg"), asset("SHA256SUMS"), asset("a.dmg.sha256")];
        assert_eq!(pick_checksum(&assets, "a.dmg").unwrap().name, "a.dmg.sha256");
        assert_eq!(pick_checksum(&assets[..2], "a.dmg").unwrap().name, "SHA256SUMS");
        assert!(pick_checksum(&assets[..1], "a.dmg").is_none());
    }

    #[test]
    fn sha256_files_parse_in_both_shapes() {
        let h1 = "a".repeat(64);
        let h2 = "B".repeat(64);
        let sums = format!("{h1}  one.dmg\n{h2} *two-setup.exe\n\n{h1}  dist/three.deb\nnot a line\n");
        assert_eq!(expected_sha256(&sums, "one.dmg"), Some(h1.clone()));
        assert_eq!(expected_sha256(&sums, "two-setup.exe"), Some("b".repeat(64)));
        assert_eq!(expected_sha256(&sums, "three.deb"), Some(h1.clone()));
        assert_eq!(expected_sha256(&sums, "four.dmg"), None);
        // A file holding one bare hash is that file's.
        assert_eq!(expected_sha256(&format!("{h1}\n"), "anything.dmg"), Some(h1));
        // Not a hash.
        assert_eq!(expected_sha256("zz  one.dmg", "one.dmg"), None);
        assert_eq!(expected_sha256("", "one.dmg"), None);
    }

    #[test]
    fn checks_run_at_first_then_every_fifteen_minutes_and_never_with_an_update_waiting() {
        assert!(auto_check_due(1_000, None, false));
        assert!(!auto_check_due(1_000, None, true));
        let t = 10_000_000;
        assert!(!auto_check_due(t + AUTO_CHECK_GAP_MS - 1, Some(t), false));
        assert!(auto_check_due(t + AUTO_CHECK_GAP_MS, Some(t), false));
        assert!(!auto_check_due(t + AUTO_CHECK_GAP_MS * 5, Some(t), true));
        // A clock that went back never makes one due.
        assert!(!auto_check_due(t - 5, Some(t), false));
    }
}
