//! Speech-doc filename templating (`speech-filename.ts`): `{speech}` and
//! `{date:FMT}` fields, readable date tokens, and a path-safe result.

pub const DEFAULT_TEMPLATE: &str = "Speech {speech} {date:M-D h-mmA}";

/// A moment, as calendar fields (the caller supplies local time).
#[derive(Clone, Copy, Debug)]
pub struct Parts {
    pub year: i32,
    /// 1 to 12
    pub month: u32,
    pub day: u32,
    /// 0 = Sunday
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Tokens, longest first (`YYYY` before `YY`); `[..]` is a literal.
const TOKENS: [&str; 20] = ["YYYY", "MMMM", "dddd", "YY", "MMM", "ddd", "MM", "DD", "HH", "hh", "mm", "ss", "M", "D", "H", "h", "m", "s", "A", "a"];

pub fn format_date(fmt: &str, d: &Parts) -> String {
    let h12 = if d.hour % 12 == 0 { 12 } else { d.hour % 12 };
    let tok = |t: &str| -> String {
        match t {
            "YYYY" => d.year.to_string(),
            "YY" => format!("{:02}", d.year.rem_euclid(100)),
            "MMMM" => MONTHS[(d.month as usize + 11) % 12].into(),
            "MMM" => MONTHS[(d.month as usize + 11) % 12][..3].into(),
            "MM" => format!("{:02}", d.month),
            "M" => d.month.to_string(),
            "dddd" => DAYS[d.weekday as usize % 7].into(),
            "ddd" => DAYS[d.weekday as usize % 7][..3].into(),
            "DD" => format!("{:02}", d.day),
            "D" => d.day.to_string(),
            "HH" => format!("{:02}", d.hour),
            "H" => d.hour.to_string(),
            "hh" => format!("{:02}", h12),
            "h" => h12.to_string(),
            "mm" => format!("{:02}", d.minute),
            "m" => d.minute.to_string(),
            "ss" => format!("{:02}", d.second),
            "s" => d.second.to_string(),
            "A" => if d.hour < 12 { "AM" } else { "PM" }.into(),
            _ => if d.hour < 12 { "am" } else { "pm" }.into(),
        }
    };
    let mut out = String::new();
    let mut rest = fmt;
    'outer: while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            if let Some(end) = r.find(']') {
                out.push_str(&r[..end]);
                rest = &r[end + 1..];
                continue;
            }
        }
        for t in TOKENS {
            if let Some(r) = rest.strip_prefix(t) {
                out.push_str(&tok(t));
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Fill `{speech}` and `{date:FMT}`; an unknown field stays literal.
pub fn render_name(template: &str, speech: &str, now: &Parts) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if &after[..j] == "speech" => {
                out.push_str(speech);
                rest = &after[j + 1..];
            }
            Some(j) if after[..j].starts_with("date:") => {
                out.push_str(&format_date(&after[5..j], now));
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A rendered name made safe as one path segment (a speech named
/// `1NC/../../evil` must not write outside the folder).
pub fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':') { '-' } else { c })
        .filter(|c| !matches!(c, '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '.');
    let s: String = s.chars().take(200).collect();
    let s = s.trim_end_matches(|c: char| c.is_whitespace() || c == '.').to_string();
    let l = s.to_ascii_lowercase();
    let dos = matches!(l.as_str(), "con" | "prn" | "aux" | "nul")
        || ((l.starts_with("com") || l.starts_with("lpt")) && l.len() == 4 && l.as_bytes()[3].is_ascii_digit() && l.as_bytes()[3] != b'0');
    if dos {
        return format!("_{s}");
    }
    if s.is_empty() { "Speech".into() } else { s }
}

pub fn filename(template: &str, speech: &str, ext: &str, now: &Parts) -> String {
    format!("{}.{ext}", sanitize(&render_name(template, speech, now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Parts = Parts { year: 2026, month: 12, day: 3, weekday: 4, hour: 13, minute: 5, second: 9 };

    #[test]
    fn the_default_template_renders_like_the_desktop() {
        assert_eq!(filename(DEFAULT_TEMPLATE, "1NC", "docx", &T), "Speech 1NC 12-3 1-05PM.docx");
    }

    #[test]
    fn tokens_literals_and_unknown_fields() {
        assert_eq!(format_date("YYYY-MM-DD [on] ddd MMM D", &T), "2026-12-03 on Thu Dec 3");
        assert_eq!(render_name("{speech} {oops} {date:hh:mm a}", "x", &T), "x {oops} 01:05 pm");
    }

    #[test]
    fn a_hostile_name_stays_one_path_segment() {
        assert_eq!(sanitize("1NC/../../evil"), "1NC-..-..-evil");
        assert_eq!(sanitize("Con"), "_Con");
        assert_eq!(sanitize("  ..  "), "Speech");
    }
}
