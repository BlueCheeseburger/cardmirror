//! Rebindable keys (`ribbon-commands.ts`, `keybindings-editor.ts`,
//! `keyboard-macros.ts`). Every command shortcut goes through this table, so
//! a rebinding (or an unbinding) takes effect everywhere.
//!
//! Key strings are ProseMirror's (`Mod-Alt-F3`, `Mod-Shift-z`, `` ` ``):
//! `Mod` is Ctrl, or ⌘ on macOS; `Ctrl` is the Control key itself.
//! Overrides follow `ribbonKeyOverrides`: a command's override list replaces
//! its defaults, and an empty list means unbound.

use std::collections::HashMap;

use eframe::egui::{self, Event, Key, Modifiers};
use serde::{Deserialize, Serialize};

pub use crate::keymap_table::COMMANDS as DESKTOP_COMMANDS;

/// Commands this edition has that the desktop lists differently: the
/// desktop's id where one fits, with this edition's longstanding key.
pub const EXTRA_COMMANDS: &[(&str, &str, &str, &[&str])] = &[
    // The desktop's Ctrl+Tab is Switch Window (the pane's doc switcher in the
    // workspace); these two are unbound by default there too.
    ("flipQuoteDirection", "Flip Quote Direction", "Editing utilities", &[]),
    ("adjustFontSizeUp", "Increase Font Size by 1pt", "Inline formatting", &[]),
    ("adjustFontSizeDown", "Decrease Font Size by 1pt", "Inline formatting", &[]),
    ("setNavDepth1", "Navigation Pane: Show Level 1 (Pockets)", "Navigate", &[]),
    ("setNavDepth2", "Navigation Pane: Show Levels 1–2 (Hats)", "Navigate", &[]),
    ("setNavDepth3", "Navigation Pane: Show Levels 1–3 (Blocks)", "Navigate", &[]),
    ("setNavDepth4", "Navigation Pane: Show Levels 1–4 (Tags)", "Navigate", &[]),
    ("wordCountSelection", "Word Count Selection", "View", &[]),
    ("toggleAutosave", "Toggle Autosave", "File", &[]),
    ("toggleParagraphIntegrity", "Toggle Paragraph Integrity", "Condense", &[]),
    ("cycleTheme", "Cycle Theme (Light → Dark → System)", "View", &[]),
    ("openJournalsFolder", "Open Crash-Recovery Journals Folder", "Diagnostics", &[]),
    ("openContainingFolder", "Open Containing Folder", "File", &[]),
    ("alphabetizeSelectedHeadings", "Navigation Pane: Alphabetize Selected Headings", "Navigate", &[]),
    ("openFindByProximity", "Find Without Category Grouping", "Find", &["Alt-f"]),
    ("openHighlightPicker", "Open Highlight Color Picker", "Color pickers & menus", &[]),
    ("openShadingPicker", "Open Background Color Picker", "Color pickers & menus", &[]),
    ("openFontColorPicker", "Open Font Color Picker", "Color pickers & menus", &[]),
    ("openFontSizePicker", "Open Font Size Picker", "Color pickers & menus", &[]),
    ("applyFontColor", "Apply Font Color", "Color pickers & menus", &[]),
    ("insertTable", "Insert Table", "Table", &[]),
    ("openTableMenu", "Edit Table", "Table", &[]),
    ("openCardToolsMenu", "Open Card Tools Menu", "Menus", &[]),
    ("openDocToolsMenu", "Open Doc Tools Menu", "Menus", &[]),
    ("addRowAfter", "Add Row After", "Table", &[]),
    ("addRowBefore", "Add Row Before", "Table", &[]),
    ("deleteTableRow", "Delete Row", "Table", &[]),
    ("addColumnAfter", "Add Column After", "Table", &[]),
    ("addColumnBefore", "Add Column Before", "Table", &[]),
    ("deleteTableColumn", "Delete Column", "Table", &[]),
    ("mergeTableCells", "Merge Cell Right", "Table", &[]),
    ("mergeTableCellsDown", "Merge Cell Down", "Table", &[]),
    ("splitTableCell", "Split Cell", "Table", &[]),
    ("deleteTable", "Delete Table", "Table", &[]),
    ("newSpeechDocument", "New Speech Document", "Speech", &[]),
    ("selectSpeechDoc", "Select Speech Document", "Speech", &[]),
    ("markActiveAsSpeech", "Mark Active Doc as Speech Doc", "Speech", &[]),
    ("openShortcutsReference", "Keyboard Shortcuts", "Help", &[]),
    ("startUiTour", "Take the UI Tour", "Help", &[]),
    ("checkForUpdates", "Check for CardMirror Updates", "Help", &[]),
    ("joinSharedFlow", "Join a Shared Flow…", "Flow", &[]),
    ("openDownfile", "Downfile…", "File", &[]),
    ("toggleRoundMode", "Toggle Round Mode", "Round Mode", &[]),
    ("roundModeHistory", "Round Mode History", "Round Mode", &[]),
    ("exportRoundModeLog", "Export Round Mode Log", "Round Mode", &[]),
    ("addNoteToSelection", "Add Note to Selection", "Notes", &[]),
    ("addCutterContext", "Use Selection as Cutter Context", "Card Cutter", &[]),
    ("openCutterGuidance", "Edit File Cutting Guidance", "Card Cutter", &[]),
    ("showPerformanceStats", "Memory and CPU Use", "Help", &[]),
    ("insertSelfLiveZone", "Insert Live View of This Document", "Editing utilities", &[]),
    ("openArchive", "Open Archive", "Sharing", &[]),
    ("chromeScaleUp", "Chrome Scale Up", "View", &[]),
    ("chromeScaleDown", "Chrome Scale Down", "View", &[]),
    ("chromeScaleReset", "Chrome Scale Reset", "View", &[]),
    ("previewReceived", "Preview Received Card", "Sharing", &[]),
    ("collabInviteStarred", "Invite Starred Partner to Session", "Collaborate", &[]),
    ("convertCardsToReadMode", "Convert Cards to Read Mode", "Edit", &[]),
    ("focusSlot1", "Focus Slot 1", "Multi-pane workspace", &["Mod-1"]),
    ("focusSlot2", "Focus Slot 2", "Multi-pane workspace", &["Mod-2"]),
    ("focusSlot3", "Focus Slot 3", "Multi-pane workspace", &["Mod-3"]),
    ("sendDocToSlot1", "Send Doc to Slot 1", "Multi-pane workspace", &["Mod-Shift-1"]),
    ("sendDocToSlot2", "Send Doc to Slot 2", "Multi-pane workspace", &["Mod-Shift-2"]),
    ("sendDocToSlot3", "Send Doc to Slot 3", "Multi-pane workspace", &["Mod-Shift-3"]),
    ("toggleSlotExpand", "Toggle Slot Expand / Restore", "Multi-pane workspace", &["Mod-Shift-f"]),
    ("hideSlot", "Hide Slot", "Multi-pane workspace", &[]),
    ("revealAllSlots", "Reveal All Slots", "Multi-pane workspace", &[]),
    ("cycleDocNext", "Next Document in Slot", "Multi-pane workspace", &[]),
    ("cycleDocPrev", "Previous Document in Slot", "Multi-pane workspace", &[]),
];

/// Every rebindable command: (id, label, group, default keys).
pub fn commands() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str, &'static [&'static str])> {
    DESKTOP_COMMANDS.iter().chain(EXTRA_COMMANDS.iter())
}

pub fn label(id: &str) -> &'static str {
    commands().find(|c| c.0 == id).map_or("", |c| c.1)
}

/// A keyboard macro (`KeyboardMacro`): pressing `key` types `text`, or
/// inserts `contentJson` (a slice) when it has one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Macro {
    pub id: String,
    pub key: String,
    pub text: String,
    #[serde(rename = "contentJson", skip_serializing_if = "Option::is_none")]
    pub content_json: Option<serde_json::Value>,
}

/// One key with its modifiers, as the matcher sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Combo {
    pub key: Key,
    /// Mod: Ctrl, or ⌘ on macOS.
    pub cmd: bool,
    /// The Control key itself (only distinct from Mod on macOS).
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

const MAC: bool = cfg!(target_os = "macos");

/// Key names in ProseMirror strings ↔ egui keys.
/// A `KeyboardEvent.code` (`KeyD`, `Digit4`, `F8`, `Space`) as a key.
pub fn key_from_code(code: &str) -> Option<Key> {
    let named = match code {
        "Backquote" => "`",
        "Equal" => "=",
        "Minus" => "-",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Backslash" | "IntlBackslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        c => c.strip_prefix("Key").or_else(|| c.strip_prefix("Digit")).filter(|k| k.len() == 1).unwrap_or(c),
    };
    key_from_name(&named.to_lowercase()).or_else(|| key_from_name(named))
}

/// The other way round: a key as its code.
pub fn code_of(key: Key) -> String {
    let n = key_name(key);
    let c = match n.as_str() {
        "`" => "Backquote",
        "=" => "Equal",
        "-" => "Minus",
        "," => "Comma",
        "." => "Period",
        "/" => "Slash",
        "\\" => "Backslash",
        ";" => "Semicolon",
        "'" => "Quote",
        "[" => "BracketLeft",
        "]" => "BracketRight",
        k @ ("Up" | "Down" | "Left" | "Right") => return format!("Arrow{k}"),
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => return format!("Digit{k}"),
        k if k.len() == 1 => return format!("Key{}", k.to_uppercase()),
        k => k,
    };
    c.to_string()
}

pub fn key_from_name(name: &str) -> Option<Key> {
    Some(match name {
        "`" => Key::Backtick,
        "=" | "+" => Key::Equals,
        "-" => Key::Minus,
        "," => Key::Comma,
        "." => Key::Period,
        "/" => Key::Slash,
        "\\" => Key::Backslash,
        ";" => Key::Semicolon,
        "'" => Key::Quote,
        "[" => Key::OpenBracket,
        "]" => Key::CloseBracket,
        "Space" | " " => Key::Space,
        "ArrowUp" | "Up" => Key::ArrowUp,
        "ArrowDown" | "Down" => Key::ArrowDown,
        "ArrowLeft" | "Left" => Key::ArrowLeft,
        "ArrowRight" | "Right" => Key::ArrowRight,
        "Enter" => Key::Enter,
        "Tab" => Key::Tab,
        "Escape" | "Esc" => Key::Escape,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Insert" => Key::Insert,
        n if n.chars().count() == 1 => {
            let c = n.chars().next()?.to_ascii_uppercase();
            Key::from_name(&c.to_string())?
        }
        n => Key::from_name(n)?, // F1..F35
    })
}

fn key_name(k: Key) -> String {
    match k {
        Key::Backtick => "`".into(),
        Key::Equals | Key::Plus => "=".into(),
        Key::Minus => "-".into(),
        Key::Comma => ",".into(),
        Key::Period => ".".into(),
        Key::Slash => "/".into(),
        Key::Backslash => "\\".into(),
        Key::Semicolon => ";".into(),
        Key::Quote => "'".into(),
        Key::OpenBracket => "[".into(),
        Key::CloseBracket => "]".into(),
        Key::Space => "Space".into(),
        k => {
            let n = k.name();
            if n.len() == 1 {
                n.to_lowercase()
            } else {
                n.to_string()
            }
        }
    }
}

/// Parse a ProseMirror key string (`Mod-Alt-F3`, `Shift-F3`, `` Alt-` ``).
pub fn parse(spec: &str) -> Option<Combo> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    // The key is everything after the last "-" (a "-" key itself is "Mod--").
    let (mods, key) = match spec.strip_suffix('-') {
        Some(rest) if rest.ends_with('-') || rest.is_empty() => (rest.trim_end_matches('-'), "-"),
        _ => match spec.rfind('-') {
            Some(i) => (&spec[..i], &spec[i + 1..]),
            None => ("", spec),
        },
    };
    let mut c = Combo { key: key_from_name(key)?, cmd: false, ctrl: false, alt: false, shift: false };
    for m in mods.split('-').filter(|m| !m.is_empty()) {
        match m {
            "Mod" | "Cmd" | "Meta" | "m" => c.cmd = true,
            "Ctrl" | "Control" | "c" => {
                if MAC {
                    c.ctrl = true;
                } else {
                    c.cmd = true;
                }
            }
            "Alt" | "Option" | "a" => c.alt = true,
            "Shift" | "s" => c.shift = true,
            _ => return None,
        }
    }
    Some(c)
}

/// The canonical string (`Mod-Alt-F3`) for storing a captured key.
pub fn spec(c: &Combo) -> String {
    let mut s = String::new();
    if c.ctrl {
        s.push_str("Ctrl-");
    }
    if c.cmd {
        s.push_str("Mod-");
    }
    if c.alt {
        s.push_str("Alt-");
    }
    if c.shift {
        s.push_str("Shift-");
    }
    s.push_str(&key_name(c.key));
    s
}

/// For showing: "Ctrl+Alt+F3", or "⌃⌥⌘F3" style on macOS.
pub fn display(spec_str: &str) -> String {
    let Some(c) = parse(spec_str) else { return spec_str.to_string() };
    let key = match key_name(c.key).as_str() {
        "Space" => "Space".to_string(),
        k if k.len() == 1 => k.to_uppercase(),
        k => k.replace("Arrow", ""),
    };
    if MAC {
        let mut s = String::new();
        if c.ctrl {
            s.push('⌃');
        }
        if c.alt {
            s.push('⌥');
        }
        if c.shift {
            s.push('⇧');
        }
        if c.cmd {
            s.push('⌘');
        }
        s + &key
    } else {
        let mut parts = Vec::new();
        if c.cmd {
            parts.push("Ctrl");
        }
        if c.alt {
            parts.push("Alt");
        }
        if c.shift {
            parts.push("Shift");
        }
        parts.push(&key);
        parts.join("+")
    }
}

/// A key event as a combo. `+` arrives as its own key with Shift held on
/// most layouts; it is the `=` key.
pub fn combo_of(key: Key, m: Modifiers) -> Combo {
    let (key, shift) = if key == Key::Plus { (Key::Equals, true) } else { (key, m.shift) };
    if MAC {
        Combo { key, cmd: m.mac_cmd || m.command, ctrl: m.ctrl, alt: m.alt, shift }
    } else {
        Combo { key, cmd: m.ctrl || m.command, ctrl: false, alt: m.alt, shift }
    }
}

/// A command's keys now: its override, else its defaults.
pub fn keys_for(id: &str, overrides: &HashMap<String, Vec<String>>) -> Vec<String> {
    match overrides.get(id) {
        Some(v) => v.iter().filter(|s| !s.is_empty()).cloned().collect(),
        None => commands().find(|c| c.0 == id).map(|c| c.3.iter().map(|s| s.to_string()).collect()).unwrap_or_default(),
    }
}

/// What a key does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Command(&'static str),
    /// A custom style ("custom-style.<id>" command).
    Style(String),
    Macro(usize),
    /// A plugin's command (`<pluginId>.<name>`).
    Plugin(String),
}

/// Custom-style command ids with keys (they have no defaults).
fn style_ids(overrides: &HashMap<String, Vec<String>>) -> Vec<String> {
    overrides.keys().filter(|k| k.starts_with(cardmirror_core::custom_styles::COMMAND_PREFIX)).cloned().collect()
}

/// Key → action. A macro beats a command on the same key; between
/// commands, the later one in the table keeps a doubly-bound key (the
/// editor never lets that happen, but a hand-edited settings file can).
pub fn bindings(overrides: &HashMap<String, Vec<String>>, macros: &[Macro]) -> HashMap<Combo, Action> {
    let mut out = HashMap::new();
    for c in commands() {
        for k in keys_for(c.0, overrides) {
            if let Some(combo) = parse(&k) {
                out.insert(combo, Action::Command(c.0));
            }
        }
    }
    for id in style_ids(overrides) {
        for k in keys_for(&id, overrides) {
            if let Some(combo) = parse(&k) {
                out.insert(combo, Action::Style(id.clone()));
            }
        }
    }
    for (i, m) in macros.iter().enumerate() {
        if m.text.is_empty() && m.content_json.is_none() {
            continue;
        }
        if let Some(combo) = parse(&m.key) {
            out.insert(combo, Action::Macro(i));
        }
    }
    out
}

/// Take the first key press this frame that is bound, removing it from the
/// input so nothing else handles it.
pub fn take(ctx: &egui::Context, map: &HashMap<Combo, Action>) -> Option<Action> {
    ctx.input_mut(|i| {
        let pos = i.events.iter().position(|e| matches!(e, Event::Key { key, pressed: true, modifiers, .. } if map.contains_key(&combo_of(*key, *modifiers))))?;
        let Event::Key { key, modifiers, .. } = i.events.remove(pos) else { return None };
        // The text the same press produced (Alt+Q's "q", the backtick) goes
        // too, as a handled key's keypress does in the desktop app: the
        // first text event after it, before the next key press.
        if let Some(t) = i.events[pos..].iter().take_while(|e| !matches!(e, Event::Key { pressed: true, .. })).position(|e| matches!(e, Event::Text(_))) {
            i.events.remove(pos + t);
        }
        map.get(&combo_of(key, modifiers)).cloned()
    })
}

/// Whether a captured key may be bound (`keybindings-editor.ts`): not a
/// bare modifier, and not a letter, digit or symbol without Ctrl / ⌘ / Alt
/// (that would take over ordinary typing). Function keys, arrows and the
/// like may go bare.
pub fn bindable(c: &Combo) -> bool {
    if c.cmd || c.ctrl || c.alt {
        return true;
    }
    let n = key_name(c.key);
    !(n.chars().count() == 1 || c.key == Key::Space || c.key == Key::Enter || c.key == Key::Tab || c.key == Key::Backspace)
}

/// Bind `spec_str` to `id`, taking it from any other command that has it
/// (whose defaults become an override without that key). Returns the
/// commands it was taken from.
pub fn assign(overrides: &mut HashMap<String, Vec<String>>, macros: &mut [Macro], id: &str, spec_str: &str) -> Vec<String> {
    let Some(want) = parse(spec_str) else { return Vec::new() };
    let mut taken = Vec::new();
    for sid in style_ids(overrides) {
        if sid == id {
            continue;
        }
        let keys = keys_for(&sid, overrides);
        if keys.iter().any(|k| parse(k) == Some(want)) {
            let rest: Vec<String> = keys.into_iter().filter(|k| parse(k) != Some(want)).collect();
            overrides.insert(sid.clone(), if rest.is_empty() { vec![String::new()] } else { rest });
            taken.push(sid);
        }
    }
    for c in commands() {
        if c.0 == id {
            continue;
        }
        let keys = keys_for(c.0, overrides);
        if keys.iter().any(|k| parse(k) == Some(want)) {
            let rest: Vec<String> = keys.into_iter().filter(|k| parse(k) != Some(want)).collect();
            overrides.insert(c.0.to_string(), if rest.is_empty() { vec![String::new()] } else { rest });
            taken.push(c.0.to_string());
        }
    }
    for m in macros.iter_mut() {
        if parse(&m.key) == Some(want) {
            m.key.clear();
        }
    }
    let mut mine = keys_for(id, overrides);
    if !mine.iter().any(|k| parse(k) == Some(want)) {
        mine.push(spec(&want));
    }
    overrides.insert(id.to_string(), mine);
    taken
}

/// Remove one key from a command.
pub fn unbind(overrides: &mut HashMap<String, Vec<String>>, id: &str, spec_str: &str) {
    let want = parse(spec_str);
    let rest: Vec<String> = keys_for(id, overrides).into_iter().filter(|k| parse(k) != want).collect();
    overrides.insert(id.to_string(), if rest.is_empty() { vec![String::new()] } else { rest });
}

/// macOS's own keys (`macOSReservedKeyWarningForEvent`): binding one works
/// only if it is remapped in System Settings.
pub fn mac_reserved_warning(c: &Combo) -> Option<&'static str> {
    if !MAC || !c.cmd || c.ctrl {
        return None;
    }
    match (c.key, c.alt, c.shift) {
        (Key::Q, false, false) => Some("⌘Q quits apps on macOS."),
        (Key::H, false, false) => Some("⌘H hides the app on macOS."),
        (Key::H, true, false) => Some("⌥⌘H hides other apps on macOS."),
        (Key::Q, false, true) => Some("⇧⌘Q logs you out on macOS."),
        (Key::Num3 | Key::Num4 | Key::Num5, false, true) => Some("macOS uses this for screenshots."),
        _ => None,
    }
}

/// A formatted macro's content from what was typed in its editor
/// (`macroContentFromDoc`): None when empty. A trailing empty paragraph is
/// dropped; a single plain paragraph is saved as an inline slice (open on
/// both sides) so the key types into the line you're on; anything else is
/// saved as blocks and goes in like a paste. Returns (slice JSON, plain text).
pub fn macro_content(paras: &[cardmirror_core::Para]) -> Option<(serde_json::Value, String)> {
    let mut ps = paras.to_vec();
    if ps.len() > 1 && ps.last().is_some_and(|p| p.is_empty() && p.kind != cardmirror_core::Kind::Raw) {
        ps.pop();
    }
    let text = ps.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
    if ps.is_empty() || (text.trim().is_empty() && ps.len() <= 1) {
        return None;
    }
    let mut json = cardmirror_core::native::slice_json(&ps);
    if ps.len() == 1 && ps[0].kind == cardmirror_core::Kind::Normal {
        json["openStart"] = 1.into();
        json["openEnd"] = 1.into();
    }
    Some((json, text))
}

/// The paragraphs to edit for a macro (`docForMacro`): its content, else
/// its plain text.
pub fn macro_paras(m: &Macro) -> Vec<cardmirror_core::Para> {
    if let Some(p) = m.content_json.as_ref().map(cardmirror_core::native::paras_from_slice_json).filter(|p| !p.is_empty()) {
        return p;
    }
    m.text.split('\n').map(|l| cardmirror_core::Para::text_para(cardmirror_core::Kind::Normal, l)).collect()
}

/// Whether the macro carries formatting (`isFormattedMacro`).
pub fn is_formatted(m: &Macro) -> bool {
    m.content_json.as_ref().is_some_and(|c| cardmirror_core::native::paras_from_slice_json(c).iter().any(|p| !p.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_their_codes_agree() {
        for c in ["KeyD", "Digit4", "Space", "Semicolon", "F8", "Backquote", "ArrowUp", "Slash"] {
            assert_eq!(code_of(key_from_code(c).unwrap_or_else(|| panic!("{c}"))), c);
        }
    }

    #[test]
    fn parses_and_prints_desktop_key_strings() {
        for s in ["F4", "Mod-F7", "Mod-Alt-F3", "Mod-Alt-Shift-F3", "Shift-F3", "Mod-Shift-z", "Alt-`", "`", "Mod-`", "Mod--", "Mod-=", "Mod-Shift-=", "Mod-Shift-Space", "Mod-Alt-ArrowUp", "Mod-,"] {
            let c = parse(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(parse(&spec(&c)), Some(c), "{s}");
        }
        assert_eq!(parse("Mod--").unwrap().key, Key::Minus);
        assert_eq!(parse("Mod-Shift-z"), Some(Combo { key: Key::Z, cmd: true, ctrl: false, alt: false, shift: true }));
        assert_eq!(parse("Mod-Bogus-x"), None);
        if !MAC {
            assert_eq!(display("Mod-Alt-F3"), "Ctrl+Alt+F3");
            assert_eq!(display("Mod-Shift-z"), "Ctrl+Shift+Z");
            assert_eq!(parse("Ctrl-Tab"), parse("Mod-Tab"));
        }
        // "+" with Shift is the "=" key.
        assert_eq!(combo_of(Key::Plus, Modifiers::COMMAND), parse("Mod-Shift-=").unwrap());
    }

    #[test]
    fn every_default_parses_and_no_two_commands_share_a_key() {
        let map = bindings(&HashMap::new(), &[]);
        let mut seen = HashMap::new();
        for c in commands() {
            for k in c.3 {
                let combo = parse(k).unwrap_or_else(|| panic!("{} {k}", c.0));
                assert!(seen.insert(combo, c.0).is_none(), "{k} is bound twice");
                assert_eq!(map.get(&combo), Some(&Action::Command(c.0)));
            }
        }
    }

    #[test]
    fn overrides_replace_defaults_and_assign_takes_keys() {
        let mut o = HashMap::new();
        let mut macros = vec![Macro { id: "m".into(), key: "Mod-Shift-q".into(), text: "hi".into(), content_json: None }];
        // Give F4 (Pocket) to Hat: Pocket loses it, Hat keeps F5 too.
        let taken = assign(&mut o, &mut macros, "setHat", "F4");
        assert_eq!(taken, vec!["setPocket".to_string()]);
        assert_eq!(keys_for("setPocket", &o), Vec::<String>::new());
        assert_eq!(keys_for("setHat", &o), ["F5", "F4"]);
        let map = bindings(&o, &macros);
        assert_eq!(map.get(&parse("F4").unwrap()), Some(&Action::Command("setHat")));
        assert_eq!(map.get(&parse("Mod-Shift-q").unwrap()), Some(&Action::Macro(0)));
        // A macro key beats a command; binding a command to it clears the macro's key.
        assign(&mut o, &mut macros, "setTag", "Mod-Shift-q");
        assert!(macros[0].key.is_empty());
        unbind(&mut o, "redo", "Mod-y");
        assert_eq!(keys_for("redo", &o), ["Mod-Shift-z"]);
        // Plain letters can't be bound bare; function keys can.
        assert!(!bindable(&parse("q").unwrap()));
        assert!(bindable(&parse("F3").unwrap()));
        assert!(bindable(&parse("Alt-q").unwrap()));
    }

    #[test]
    fn macro_content_rules() {
        use cardmirror_core::{Evidence, Kind, Marks, Para, Run};
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        // One plain paragraph: inline, and it reads back the same.
        let one = vec![Para::new(Kind::Normal, vec![Run::plain("they "), Run::new("conceded", ul.clone())]), Para::text_para(Kind::Normal, "")];
        let (json, text) = macro_content(&one).unwrap();
        assert_eq!((json["openStart"].as_u64(), json["openEnd"].as_u64()), (Some(1), Some(1)));
        assert_eq!(text, "they conceded");
        let m = Macro { id: "m".into(), key: "Alt-q".into(), text, content_json: Some(json) };
        assert!(is_formatted(&m));
        assert_eq!(macro_paras(&m)[0].runs, one[0].runs);
        // A tag and a body: blocks.
        let shell = vec![Para::text_para(Kind::Tag, "Tag here"), Para::text_para(Kind::Normal, "body")];
        let (json, text) = macro_content(&shell).unwrap();
        assert_eq!(json["openStart"].as_u64(), Some(0));
        assert_eq!(text, "Tag here\nbody");
        // Nothing typed: no content.
        assert!(macro_content(&[Para::text_para(Kind::Normal, "  ")]).is_none());
        // A plain macro edits as its text, one paragraph per line.
        let plain = Macro { text: "a\nb".into(), ..Default::default() };
        assert!(!is_formatted(&plain));
        assert_eq!(macro_paras(&plain).len(), 2);
    }
}
