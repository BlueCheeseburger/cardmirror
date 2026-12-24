//! The keys held to pick a card up off the page (`pickup-chord.ts`,
//! `editorPickupChord`): `mod` (Ctrl or Cmd), or the explicit `ctrl` / `meta`,
//! then `shift`, then `alt`, joined with `+`; a custom chord may end with one
//! more key, `key:<code>` (`key:KeyD`).

pub const DEFAULT: &str = "mod+shift+alt";
/// The chords offered by name; anything else is a custom one.
pub const PRESETS: [&str; 3] = [DEFAULT, "mod+alt", "mod+shift"];

const ORDER: [&str; 5] = ["mod", "ctrl", "meta", "shift", "alt"];

pub fn tokens(chord: &str) -> Vec<&'static str> {
    let low = chord.to_lowercase();
    let parts: Vec<&str> = low.split('+').map(str::trim).collect();
    let mut t: Vec<&str> = ORDER.into_iter().filter(|k| parts.contains(k)).collect();
    // `mod` already means "Ctrl or Cmd".
    if t.contains(&"mod") {
        t.retain(|k| *k != "ctrl" && *k != "meta");
    }
    t
}

/// The extra key's code, or None for a chord of modifiers only.
pub fn key(chord: &str) -> Option<&str> {
    chord.split('+').filter_map(|p| p.trim().strip_prefix("key:")).find(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric()) && !["Control", "Shift", "Alt", "Meta", "OS"].iter().any(|m| matches!(k.strip_prefix(m), Some("" | "Left" | "Right"))))
}

/// The stored form; the default when it names no modifier (a key alone would
/// take that key away from typing).
pub fn normalize(chord: &str) -> String {
    let t = tokens(chord);
    if t.is_empty() {
        return DEFAULT.into();
    }
    let mut s = t.join("+");
    if let Some(k) = key(chord) {
        s.push_str("+key:");
        s.push_str(k);
    }
    s
}

pub fn is_custom(chord: &str) -> bool {
    !PRESETS.contains(&chord)
}

/// `mod` spelled as this computer's key: where a custom chord starts from.
pub fn explicit(chord: &str, mac: bool) -> String {
    let mut parts: Vec<String> = tokens(chord).into_iter().map(|t| if t == "mod" { if mac { "meta" } else { "ctrl" } } else { t }.to_string()).collect();
    parts.extend(key(chord).map(|k| format!("key:{k}")));
    normalize(&parts.join("+"))
}

/// Exactly the chord's modifiers are down. Exact, so a two-key chord stays
/// quiet while a three-key shortcut is being pressed.
pub fn modifiers_held(chord: &str, ctrl: bool, meta: bool, shift: bool, alt: bool) -> bool {
    let t = tokens(chord);
    if alt != t.contains(&"alt") || shift != t.contains(&"shift") {
        return false;
    }
    if t.contains(&"mod") { ctrl || meta } else { ctrl == t.contains(&"ctrl") && meta == t.contains(&"meta") }
}

pub fn token_label(t: &str, mac: bool) -> &'static str {
    match (t, mac) {
        ("mod", true) | ("meta", true) => "Cmd",
        ("mod", false) | ("ctrl", false) => "Ctrl",
        ("ctrl", true) => "Control",
        ("meta", false) => "Win",
        ("alt", true) => "Option",
        ("alt", false) => "Alt",
        _ => "Shift",
    }
}

/// `KeyD` is D, `Digit4` is 4, else the code.
pub fn key_label(code: &str) -> &str {
    code.strip_prefix("Key").or_else(|| code.strip_prefix("Digit")).filter(|k| k.len() == 1).unwrap_or(code)
}

pub fn label(chord: &str, mac: bool) -> String {
    tokens(chord).into_iter().map(|t| token_label(t, mac)).chain(key(chord).map(key_label)).collect::<Vec<_>>().join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_read_normalize_and_match_exactly() {
        assert_eq!(normalize("Alt+Mod+ctrl"), "mod+alt");
        assert_eq!(normalize("key:KeyD"), DEFAULT);
        assert_eq!(normalize("ctrl+key:KeyD"), "ctrl+key:KeyD");
        assert_eq!(key("ctrl+key:ShiftLeft"), None);
        assert_eq!(explicit("mod+shift", true), "meta+shift");
        assert_eq!(label("ctrl+alt+key:Digit4", false), "Ctrl+Alt+4");
        assert_eq!(label(DEFAULT, true), "Cmd+Shift+Option");
        assert!(is_custom("meta+shift") && !is_custom("mod+shift"));
        assert!(modifiers_held("mod+alt", true, false, false, true));
        assert!(!modifiers_held("mod+alt", true, false, true, true), "a three-key shortcut is not a two-key chord");
        assert!(!modifiers_held("ctrl+alt", false, true, false, true));
    }
}
