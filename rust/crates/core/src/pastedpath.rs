//! A file path pasted into Search Everything (`pasted-path.ts`): whether the
//! text is a path at all, and which files it could name. Pure: the platform,
//! home folder and Dropbox folders are passed in.

/// Trim, then drop one pair of matching quotes around the whole text.
pub fn unquote(text: &str) -> &str {
    let s = text.trim();
    for (o, c) in [('"', '"'), ('\'', '\''), ('\u{201C}', '\u{201D}'), ('\u{2018}', '\u{2019}')] {
        if let Some(inner) = s.strip_prefix(o).and_then(|r| r.strip_suffix(c)) {
            return inner.trim();
        }
    }
    s
}

fn openable(s: &str) -> bool {
    let l = s.to_lowercase();
    [".cmir", ".docx", ".cmir-journal"].iter().any(|e| l.ends_with(e))
}

/// The bar's text with a leading file-search prefix (`f `) dropped.
pub fn bar_text(text: &str) -> &str {
    let t = text.trim_start();
    match t.strip_prefix(['f', 'F']) {
        Some(r) if r.starts_with(char::is_whitespace) => r.trim_start(),
        _ => text,
    }
}

/// A folder separator and a .cmir / .docx / .cmir-journal ending, after any
/// quotes. An ordinary search never matches.
pub fn looks_like_path(text: &str) -> bool {
    let s = unquote(text);
    s.len() <= 4096 && s.contains(['/', '\\']) && openable(s) && !s.contains(['\r', '\n'])
}

/// The file name at the end of a path, either slash.
pub fn file_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

pub struct Env<'a> {
    pub os: Os,
    pub home: &'a str,
    pub dropbox_roots: &'a [String],
}

/// Where the text could point, most likely first (`pastedPathCandidates`):
/// a full path, a Dropbox path, or a looser form (backslashes on a Mac, no
/// leading slash or drive, from inside the home or the Dropbox folder).
pub fn candidates(text: &str, env: &Env) -> Vec<String> {
    let raw = unquote(text);
    if !looks_like_path(text) {
        return Vec::new();
    }
    let win = env.os == Os::Windows;
    let sep = if win { "\\" } else { "/" };
    let parts = |s: &str| -> Vec<String> { s.split(['/', '\\']).filter(|p| !p.is_empty()).map(str::to_string).collect() };
    // Joined and tidied: one separator, `.` dropped, `..` applied.
    let join = |base: &str, rest: &[String]| -> String {
        let lead = if base.starts_with("\\\\") { "\\\\" } else if base.starts_with('/') { "/" } else { "" };
        let mut v: Vec<String> = Vec::new();
        for p in parts(base).into_iter().chain(rest.iter().cloned()) {
            match p.as_str() {
                "." => {}
                ".." => drop(v.pop()),
                _ => v.push(p),
            }
        }
        format!("{lead}{}", v.join(sep))
    };
    let mut out: Vec<String> = Vec::new();
    let mut add = |p: String| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    let b = raw.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    let unc = raw.starts_with("\\\\") && !raw[2..].starts_with('\\');
    if drive || unc {
        if win {
            add(join(raw, &[]));
        }
        return out;
    }
    if raw.starts_with("~/") || raw.starts_with("~\\") {
        add(join(env.home, &parts(&raw[2..])));
        return out;
    }
    let leading = raw.starts_with(['/', '\\']);
    let rel = parts(raw);
    if rel.len() < 2 {
        return out;
    }
    let same = |a: &str, b: &str| if env.os == Os::Linux { a == b } else { a.to_lowercase() == b.to_lowercase() };
    let home = parts(env.home);
    let root = if win { home.first().cloned().unwrap_or_else(|| "C:".into()) } else { "/".to_string() };
    if leading && !win {
        add(join("/", &rel));
    }
    let absolute = home.get(usize::from(win)).is_some_and(|h| same(&rel[0], h));
    if absolute && (!leading || win) {
        add(join(&root, &rel));
    }
    let home_parent = if win { home[..home.len().saturating_sub(1)].join(sep) } else { format!("/{}", home[..home.len().saturating_sub(1)].join(sep)) };
    let under_home = |add: &mut dyn FnMut(String)| {
        if home.last().is_some_and(|h| same(&rel[0], h)) {
            add(join(&home_parent, &rel));
        } else if !absolute {
            add(join(env.home, &rel));
        }
    };
    let under_dropbox = |add: &mut dyn FnMut(String)| {
        let first = rel[0].to_lowercase();
        if first.strip_prefix("dropbox").is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_')) {
            env.dropbox_roots.iter().for_each(|r| add(join(r, &rel[1..])));
        }
        env.dropbox_roots.iter().for_each(|r| add(join(r, &rel)));
    };
    // "/Neg/1NC.docx" is how a Dropbox path is copied; "Downloads/1AC.docx"
    // is more likely the home folder's.
    if leading {
        under_dropbox(&mut add);
        under_home(&mut add);
    } else {
        under_home(&mut add);
        under_dropbox(&mut add);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(t: &str) -> Vec<String> {
        let roots = ["/Users/me/Dropbox".to_string(), "/Users/me/Library/CloudStorage/Dropbox".to_string()];
        candidates(t, &Env { os: Os::Mac, home: "/Users/me", dropbox_roots: &roots })
    }
    fn win(t: &str) -> Vec<String> {
        let roots = ["C:\\Users\\me\\Dropbox".to_string(), "D:\\Dropbox (Team)".to_string()];
        candidates(t, &Env { os: Os::Windows, home: "C:\\Users\\me", dropbox_roots: &roots })
    }

    #[test]
    fn knows_a_path_from_a_search() {
        assert!(looks_like_path("\"/a/b.docx\""));
        assert!(!looks_like_path("1NC.docx"));
        assert!(!looks_like_path("nuclear war"));
        assert_eq!(bar_text("f /a/b.docx"), "/a/b.docx");
        assert_eq!(bar_text("files/b.docx"), "files/b.docx");
        assert_eq!(unquote("\"/a/b.docx"), "\"/a/b.docx");
        assert_eq!(unquote(" \u{201C}/a/b.docx\u{201D} "), "/a/b.docx");
    }

    #[test]
    fn mac_paths() {
        assert_eq!(mac("/Neg files/1NC.docx"), ["/Neg files/1NC.docx", "/Users/me/Dropbox/Neg files/1NC.docx", "/Users/me/Library/CloudStorage/Dropbox/Neg files/1NC.docx", "/Users/me/Neg files/1NC.docx"]);
        assert_eq!(mac("Neg files\\1NC.cmir"), ["/Users/me/Neg files/1NC.cmir", "/Users/me/Dropbox/Neg files/1NC.cmir", "/Users/me/Library/CloudStorage/Dropbox/Neg files/1NC.cmir"]);
        assert_eq!(mac("~/Dropbox/1NC.docx"), ["/Users/me/Dropbox/1NC.docx"]);
        for t in ["/Users/me/Downloads/1AC.docx", "\\Users\\me\\Downloads\\1AC.docx", "Users/me/Downloads/1AC.docx", "Downloads/1AC.docx", "/Downloads/1AC.docx", "me/Downloads/1AC.docx", "\"Downloads/1AC.docx\""] {
            assert!(mac(t).contains(&"/Users/me/Downloads/1AC.docx".to_string()), "{t}: {:?}", mac(t));
        }
        assert!(mac("Dropbox (Personal)/Neg/1NC.docx").contains(&"/Users/me/Dropbox/Neg/1NC.docx".to_string()));
        for t in ["1NC.docx", "/Neg/notes.txt", "C:\\a\\1NC.docx"] {
            assert!(mac(t).is_empty(), "{t}");
        }
    }

    #[test]
    fn windows_paths() {
        assert_eq!(win("'C:\\Users\\me\\Dropbox\\1NC.docx'"), ["C:\\Users\\me\\Dropbox\\1NC.docx"]);
        assert_eq!(win("\\\\server\\share\\1NC.docx"), ["\\\\server\\share\\1NC.docx"]);
        assert_eq!(win("/Neg/1NC.docx")[..2], ["C:\\Users\\me\\Dropbox\\Neg\\1NC.docx", "D:\\Dropbox (Team)\\Neg\\1NC.docx"]);
        for t in ["C:/Users/me/Downloads/1AC.docx", "Users\\me\\Downloads\\1AC.docx", "\\Users\\me\\Downloads\\1AC.docx", "Downloads\\1AC.docx"] {
            assert!(win(t).contains(&"C:\\Users\\me\\Downloads\\1AC.docx".to_string()), "{t}: {:?}", win(t));
        }
    }
}
