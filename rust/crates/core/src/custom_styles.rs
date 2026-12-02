//! Custom styles (`custom-styles-model.ts`, `custom-styles.ts`): named
//! bundles of direct formatting (bold, italic, strikethrough, super- or
//! subscript, a text colour, a highlight, a font, a size) applied to the
//! selection as ordinary marks, so they round-trip through .docx and .cmir.
//! Running one on text that already has all of it removes it, like Bold.
//! Underline and emphasis aren't offered: those are the named styles.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::model::Marks;

pub const MAX_CUSTOM_STYLES: usize = 24;
pub const COMMAND_PREFIX: &str = "custom-style.";

/// Highlight names offered, in picker order (`HIGHLIGHT_NAME_TO_HEX`).
pub const HIGHLIGHTS: &[&str] = &[
    "yellow", "green", "cyan", "magenta", "blue", "red", "darkBlue", "darkCyan", "darkGreen", "darkMagenta", "darkRed", "darkYellow", "darkGray",
    "lightGray", "black", "white",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strikethrough: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub superscript: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub subscript: bool,
    /// Six hex digits, no `#`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// An OOXML highlight name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Points, half-point steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomStyle {
    pub id: String,
    pub name: String,
    pub format: Format,
}

impl CustomStyle {
    pub fn command_id(&self) -> String {
        format!("{COMMAND_PREFIX}{}", self.id)
    }

    /// Whether the style sets anything at all.
    pub fn is_empty(&self) -> bool {
        let f = &self.format;
        !(f.bold || f.italic || f.strikethrough || f.superscript || f.subscript || f.color.is_some() || f.highlight.is_some() || f.font.is_some() || f.size.is_some())
    }

    /// Every mark of the style is on `m` (`isCustomStyleActive`, per run).
    pub fn is_on(&self, m: &Marks) -> bool {
        let f = &self.format;
        !self.is_empty()
            && (!f.bold || m.bold)
            && (!f.italic || m.italic)
            && (!f.strikethrough || m.strike)
            && (!f.superscript || m.superscript)
            && (f.superscript || !f.subscript || m.subscript)
            && f.color.as_ref().is_none_or(|c| m.color.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(c)))
            && f.highlight.as_ref().is_none_or(|h| m.highlight.as_deref() == Some(h.as_str()))
            && f.font.as_ref().is_none_or(|x| m.font.as_deref() == Some(x.as_str()))
            && f.size.is_none_or(|s| m.size == Some(half_points(s)))
    }

    /// Add the style's marks (`addMark`), or remove them (`removeMark`: an
    /// attribute mark only when it has the style's value).
    pub fn set(&self, m: &mut Marks, on: bool) {
        let f = &self.format;
        if on {
            if f.bold {
                m.bold = true;
                m.bold_off = false;
            }
            m.italic |= f.italic;
            m.strike |= f.strikethrough;
            if f.superscript {
                m.superscript = true;
                m.subscript = false;
            } else if f.subscript {
                m.subscript = true;
                m.superscript = false;
            }
            if let Some(c) = &f.color {
                m.color = Some(c.clone());
            }
            if let Some(h) = &f.highlight {
                m.highlight = Some(h.clone());
            }
            if let Some(x) = &f.font {
                m.font = Some(x.clone());
            }
            if let Some(s) = f.size {
                m.size = Some(half_points(s));
            }
        } else {
            if f.bold {
                m.bold = false;
            }
            if f.italic {
                m.italic = false;
            }
            if f.strikethrough {
                m.strike = false;
            }
            if f.superscript {
                m.superscript = false;
            } else if f.subscript {
                m.subscript = false;
            }
            if f.color.as_ref().is_some_and(|c| m.color.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(c))) {
                m.color = None;
            }
            if f.highlight.is_some() && m.highlight == f.highlight {
                m.highlight = None;
            }
            if f.font.is_some() && m.font == f.font {
                m.font = None;
            }
            if f.size.is_some_and(|s| m.size == Some(half_points(s))) {
                m.size = None;
            }
        }
    }
}

fn half_points(pt: f64) -> u32 {
    (pt * 2.0).round() as u32
}

/// Coerce anything into a well-formed format; unknown or invalid fields drop.
pub fn sanitize_format(raw: &Value) -> Format {
    let r = raw.as_object().cloned().unwrap_or_default();
    let flag = |k: &str| r.get(k) == Some(&Value::Bool(true));
    let mut f = Format { bold: flag("bold"), italic: flag("italic"), strikethrough: flag("strikethrough"), superscript: flag("superscript"), subscript: flag("subscript"), ..Default::default() };
    // They exclude each other; the first wins.
    if f.superscript && f.subscript {
        f.subscript = false;
    }
    if let Some(c) = r.get("color").and_then(Value::as_str) {
        let hex = c.trim().trim_start_matches('#');
        if hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
            f.color = Some(hex.to_uppercase());
        }
    }
    if let Some(h) = r.get("highlight").and_then(Value::as_str) {
        let lower = h.trim().to_lowercase();
        f.highlight = HIGHLIGHTS.iter().find(|n| n.to_lowercase() == lower).map(|n| n.to_string());
    }
    if let Some(x) = r.get("font").and_then(Value::as_str) {
        let x: String = x.trim().chars().take(64).collect();
        if !x.is_empty() {
            f.font = Some(x);
        }
    }
    if let Some(s) = r.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
        let s = (s * 2.0).round() / 2.0;
        if (1.0..=200.0).contains(&s) {
            f.size = Some(s);
        }
    }
    f
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            s.push(c);
            dash = false;
        } else if !dash && !s.is_empty() {
            s.push('-');
            dash = true;
        }
    }
    // Trimmed before the cut, as the desktop does (a cut id may end in "-").
    let s: String = s.trim_end_matches('-').chars().take(30).collect();
    if s.is_empty() {
        "style".into()
    } else {
        s
    }
}

fn valid_id(id: &str) -> bool {
    let mut cs = id.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit()) && id.len() <= 40 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A clean list (`sanitizeCustomStyles`): names trimmed (≤ 40, required),
/// ids unique, at most 24; formatting under `format` or flat on the item.
pub fn sanitize(raw: &Value) -> Vec<CustomStyle> {
    let mut out = Vec::new();
    let mut used = std::collections::HashSet::new();
    for item in raw.as_array().into_iter().flatten() {
        if out.len() >= MAX_CUSTOM_STYLES {
            break;
        }
        let Some(o) = item.as_object() else { continue };
        let name: String = o.get("name").and_then(Value::as_str).map(|s| s.trim().chars().take(40).collect()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let mut id = o.get("id").and_then(Value::as_str).filter(|i| valid_id(i)).map(str::to_string).unwrap_or_else(|| slug(&name));
        if used.contains(&id) {
            let base: String = id.chars().take(36).collect();
            let mut n = 2;
            while used.contains(&format!("{base}-{n}")) {
                n += 1;
            }
            id = format!("{base}-{n}");
        }
        used.insert(id.clone());
        let fmt = match o.get("format") {
            Some(f) if f.is_object() => sanitize_format(f),
            _ => sanitize_format(&Value::Object(o.clone())),
        };
        out.push(CustomStyle { id, name, format: fmt });
    }
    out
}

/// The raw-JSON editor's text: a list, or `{ "styles": [...] }`.
pub fn parse_json(text: &str) -> Result<Vec<CustomStyle>, String> {
    let data: Value = serde_json::from_str(text).map_err(|e| format!("Not valid JSON — {e}"))?;
    let list = if data.is_array() { data } else { data.get("styles").cloned().unwrap_or(Value::Null) };
    let Some(arr) = list.as_array() else {
        return Err("Expected a list of styles: [ { \"name\": \"…\", \"format\": { … } } ]".into());
    };
    let styles = sanitize(&list);
    if !arr.is_empty() && styles.is_empty() {
        return Err("No valid styles found — every style needs a \"name\".".into());
    }
    Ok(styles)
}

/// The list as the JSON editor shows it.
pub fn to_json(styles: &[CustomStyle]) -> String {
    let v: Vec<Value> = styles
        .iter()
        .map(|s| {
            let mut m = Map::new();
            m.insert("id".into(), Value::String(s.id.clone()));
            m.insert("name".into(), Value::String(s.name.clone()));
            m.insert("format".into(), serde_json::to_value(&s.format).unwrap_or(Value::Null));
            Value::Object(m)
        })
        .collect();
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// A fresh id for a new style named `name`.
pub fn unique_id(name: &str, taken: &[CustomStyle]) -> String {
    let base = slug(name);
    if !taken.iter().any(|s| s.id == base) {
        return base;
    }
    let mut n = 2;
    while taken.iter().any(|s| s.id == format!("{base}-{n}")) {
        n += 1;
    }
    format!("{base}-{n}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sanitizing_follows_the_desktop_rules() {
        let raw = json!([
            { "name": "  Card emphasis  ", "format": { "bold": true, "superscript": true, "subscript": true, "color": "#ff0000", "highlight": "DARKBLUE", "size": 13.3, "font": "Calibri", "junk": 1 } },
            { "name": "Card emphasis", "bold": true },
            { "name": "", "bold": true },
            { "id": "Bad Id!", "name": "Second", "format": { "size": 500, "color": "red" } }
        ]);
        let s = sanitize(&raw);
        assert_eq!(s.len(), 3);
        assert_eq!((s[0].id.as_str(), s[0].name.as_str()), ("card-emphasis", "Card emphasis"));
        let f = &s[0].format;
        assert!(f.bold && f.superscript && !f.subscript);
        assert_eq!((f.color.as_deref(), f.highlight.as_deref(), f.size, f.font.as_deref()), (Some("FF0000"), Some("darkBlue"), Some(13.5), Some("Calibri")));
        assert_eq!(s[1].id, "card-emphasis-2", "duplicate ids get a number; flat formatting reads too");
        assert!(s[1].format.bold);
        assert_eq!(s[2].id, "second");
        assert!(s[2].format.size.is_none() && s[2].format.color.is_none());
        // Two more from a run of the desktop's own sanitizer.
        let more = sanitize(&json!([{ "name": "***", "italic": true }, { "name": "A very long name that goes past forty characters for sure", "format": { "size": 0.4 } }]));
        assert_eq!((more[0].id.as_str(), more[0].format.italic), ("style", true));
        assert_eq!((more[1].id.as_str(), more[1].name.as_str()), ("a-very-long-name-that-goes-pas", "A very long name that goes past forty ch"));
        assert!(more[1].format.size.is_none());
        // The JSON editor round-trips, and refuses junk.
        assert_eq!(parse_json(&to_json(&s)).unwrap(), s);
        assert!(parse_json("{").is_err());
        assert!(parse_json("[{\"bold\":true}]").unwrap_err().contains("needs a \"name\""));
        assert_eq!(parse_json("{\"styles\":[{\"name\":\"X\"}]}").unwrap().len(), 1);
        let many: Vec<Value> = (0..30).map(|i| json!({ "name": format!("S{i}") })).collect();
        assert_eq!(sanitize(&Value::Array(many)).len(), MAX_CUSTOM_STYLES);
    }

    #[test]
    fn running_a_style_toggles_it() {
        let st = CustomStyle { id: "x".into(), name: "X".into(), format: Format { bold: true, color: Some("FF0000".into()), size: Some(13.0), ..Default::default() } };
        let mut m = Marks { bold_off: true, color: Some("00FF00".into()), ..Default::default() };
        assert!(!st.is_on(&m));
        st.set(&mut m, true);
        assert!(st.is_on(&m) && m.bold && !m.bold_off && m.size == Some(26));
        st.set(&mut m, false);
        assert!(!m.bold && m.color.is_none() && m.size.is_none());
        // Removing leaves a different colour alone.
        let mut other = Marks { color: Some("0000FF".into()), ..Default::default() };
        st.set(&mut other, false);
        assert_eq!(other.color.as_deref(), Some("0000FF"));
        assert!(!CustomStyle::default().is_on(&Marks::default()), "an empty style is never on");
    }
}
