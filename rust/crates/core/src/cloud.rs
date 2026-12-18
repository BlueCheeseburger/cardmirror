//! Which cloud-sync service, if any, holds a file (a port of
//! `apps/desktop/src/cloud-roots.ts`): by path prefix against the folders each
//! client uses. A miss means no badge; saving is guarded regardless.
//!
//! Pure: the environment is passed in so it can be tested on any platform.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Dropbox,
    OneDrive,
    GoogleDrive,
    ICloud,
    Other,
}

impl Provider {
    /// The name the badge shows.
    pub fn label(self) -> &'static str {
        match self {
            Provider::Dropbox => "Dropbox",
            Provider::OneDrive => "OneDrive",
            Provider::GoogleDrive => "Google Drive",
            Provider::ICloud => "iCloud Drive",
            Provider::Other => "a synced folder",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CloudEnv {
    pub windows: bool,
    pub mac: bool,
    pub home: String,
    /// OneDrive, OneDriveCommercial, OneDriveConsumer (when set).
    pub onedrive_roots: Vec<String>,
    /// Folders named by Dropbox's `info.json`.
    pub dropbox_roots: Vec<String>,
}

fn trim(p: &str) -> &str {
    p.trim_end_matches(['/', '\\'])
}

fn is_under(path: &str, root: &str) -> bool {
    let r = trim(root);
    !r.is_empty() && path.len() > r.len() && path.starts_with(r) && matches!(path.as_bytes()[r.len()], b'/' | b'\\')
}

fn join(a: &str, b: &str, win: bool) -> String {
    format!("{}{}{}", trim(a), if win { '\\' } else { '/' }, b)
}

/// The provider for an absolute, symlink-resolved path.
pub fn classify(path: &str, env: &CloudEnv) -> Option<Provider> {
    locate(path, env).map(|(p, _)| p)
}

/// The path as the provider writes it (`cloudRelativePath`): from its sync
/// folder, with forward slashes and a leading one, so `/Neg files/1NC.docx`
/// rather than the whole path. None outside a sync folder.
pub fn relative_path(path: &str, env: &CloudEnv) -> Option<String> {
    let (_, root) = locate(path, env)?;
    let rest = &path[trim(&root).len()..];
    Some(format!("/{}", rest.split(['/', '\\']).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")))
}

/// The provider and its sync folder (`locateCloudRoot`).
fn locate(path: &str, env: &CloudEnv) -> Option<(Provider, String)> {
    if let Some(r) = env.dropbox_roots.iter().find(|r| is_under(path, r)) {
        return Some((Provider::Dropbox, r.clone()));
    }
    let home_dropbox = join(&env.home, "Dropbox", env.windows);
    if is_under(path, &home_dropbox) {
        return Some((Provider::Dropbox, home_dropbox));
    }
    if env.mac {
        let cs = join(&env.home, "Library/CloudStorage", false);
        if is_under(path, &cs) {
            let mount = path[trim(&cs).len() + 1..].split('/').next().unwrap_or("");
            let root = join(&cs, mount, false);
            let lower = mount.to_lowercase();
            let p = if lower.starts_with("dropbox") {
                Provider::Dropbox
            } else if lower.starts_with("onedrive") {
                Provider::OneDrive
            } else if lower.starts_with("googledrive") {
                Provider::GoogleDrive
            } else {
                Provider::Other
            };
            return Some((p, root));
        }
        let icloud = join(&env.home, "Library/Mobile Documents/com~apple~CloudDocs", false);
        if is_under(path, &icloud) {
            return Some((Provider::ICloud, icloud));
        }
    }
    if let Some(r) = env.onedrive_roots.iter().find(|r| is_under(path, r)) {
        return Some((Provider::OneDrive, r.clone()));
    }
    if env.windows {
        // Google Drive for desktop mounts a drive letter whose root holds "My Drive".
        let b = path.as_bytes();
        if b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            let rest = path[2..].trim_start_matches(['/', '\\']);
            if ["my drive", "shared drives"].iter().any(|d| rest.to_lowercase().starts_with(&format!("{d}/")) || rest.to_lowercase().starts_with(&format!("{d}\\"))) {
                return Some((Provider::GoogleDrive, format!("{}\\", &path[..2])));
            }
        }
    }
    let gd = join(&env.home, "Google Drive", env.windows);
    if is_under(path, &gd) {
        return Some((Provider::GoogleDrive, gd));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_service_holding_a_file() {
        let mac = CloudEnv { mac: true, home: "/Users/me".into(), dropbox_roots: vec!["/Volumes/Work/Dropbox".into()], ..Default::default() };
        assert_eq!(classify("/Users/me/Dropbox/neg/1nc.docx", &mac), Some(Provider::Dropbox));
        assert_eq!(classify("/Volumes/Work/Dropbox/a.docx", &mac), Some(Provider::Dropbox));
        assert_eq!(classify("/Users/me/Library/CloudStorage/OneDrive-School/a.docx", &mac), Some(Provider::OneDrive));
        assert_eq!(classify("/Users/me/Library/CloudStorage/GoogleDrive-me@x.com/My Drive/a.docx", &mac), Some(Provider::GoogleDrive));
        assert_eq!(classify("/Users/me/Library/CloudStorage/Box-Box/a.docx", &mac), Some(Provider::Other));
        assert_eq!(classify("/Users/me/Library/Mobile Documents/com~apple~CloudDocs/a.docx", &mac), Some(Provider::ICloud));
        assert_eq!(classify("/Users/me/Documents/a.docx", &mac), None);
        assert_eq!(classify("/Users/me/Dropbox", &mac), None, "the folder itself is not a file in it");
        assert_eq!(classify("/Users/me/Dropboxes/a.docx", &mac), None);
        let win = CloudEnv { windows: true, home: "C:\\Users\\me".into(), onedrive_roots: vec!["C:\\Users\\me\\OneDrive - School".into()], ..Default::default() };
        assert_eq!(classify("C:\\Users\\me\\OneDrive - School\\a.docx", &win), Some(Provider::OneDrive));
        assert_eq!(classify("G:\\My Drive\\a.docx", &win), Some(Provider::GoogleDrive));
        assert_eq!(classify("C:\\Users\\me\\Dropbox\\a.docx", &win), Some(Provider::Dropbox));
        assert_eq!(classify("C:\\Users\\me\\Desktop\\a.docx", &win), None);
    }

    #[test]
    fn the_path_as_the_sync_service_writes_it() {
        let mac = CloudEnv { mac: true, home: "/Users/me".into(), ..Default::default() };
        assert_eq!(relative_path("/Users/me/Library/CloudStorage/Dropbox/2026 HI/NEG/[F] 1NC.cmir", &mac).as_deref(), Some("/2026 HI/NEG/[F] 1NC.cmir"));
        assert_eq!(relative_path("/Users/me/Dropbox/Neg files/1NC.docx", &mac).as_deref(), Some("/Neg files/1NC.docx"));
        assert_eq!(relative_path("/Users/me/Documents/a.docx", &mac), None);
        let win = CloudEnv { windows: true, home: "C:\\Users\\me".into(), ..Default::default() };
        assert_eq!(relative_path("C:\\Users\\me\\Dropbox\\Neg\\1NC.docx", &win).as_deref(), Some("/Neg/1NC.docx"));
    }
}
