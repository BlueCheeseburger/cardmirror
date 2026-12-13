//! Is this .xlsx a debate flow (`flow-classify.ts`)? At least two tabs, and
//! one whose top rows head separate columns 1AC, 1NC, 2AC, 1AR, 2NR and 2AR.
//! Reads only the start of each part it needs.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::OnceLock;

use regex::Regex;

/// Flows bigger than this aren't read to classify them.
pub const MAX_BYTES: u64 = 16 << 20;
const SAMPLE_BYTES: u64 = 256 * 1024;
const HEADER_ROWS: u32 = 3;

struct Rules {
    sheet: Regex,
    own: Regex,
    si: Regex,
    t: Regex,
    cell: Regex,
    at: Regex,
    v: Regex,
    shared: Regex,
    speech: Regex,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    let re = |s: &str| Regex::new(s).unwrap();
    R.get_or_init(|| Rules {
        sheet: re(r"<(?:\w+:)?sheet\b"),
        own: re(r#"<(?:\w+:)?sheet\b[^>]*\bname="_cardmirror""#),
        si: re(r"(?s)<(?:\w+:)?si\b[^>]*>(.*?)</(?:\w+:)?si>"),
        t: re(r"<(?:\w+:)?t\b[^>]*>([^<]*)"),
        cell: re(r"(?s)<(?:\w+:)?c\b([^>]*?)(?:/>|>(.*?)</(?:\w+:)?c>)"),
        at: re(r#"\br="([A-Z]+)(\d+)""#),
        v: re(r"<(?:\w+:)?v\b[^>]*>([^<]*)"),
        shared: re(r#"\bt="s""#),
        speech: re(r"(?i)\b(1AC|1NC|2AC|1AR|2NR|2AR)\b"),
    })
}

/// None: not a flow. Some(true): one CardMirror wrote; Some(false): another.
pub fn classify(bytes: &[u8]) -> Option<bool> {
    let r = rules();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut read = |name: &str, cap: u64| -> Option<String> {
        let mut v = Vec::new();
        zip.by_name(name).ok()?.take(cap).read_to_end(&mut v).ok()?;
        Some(String::from_utf8_lossy(&v).into_owned())
    };
    let wb = read("xl/workbook.xml", MAX_BYTES)?;
    let own = r.own.is_match(&wb);
    if r.sheet.find_iter(&wb).count() < 2 + usize::from(own) {
        return None;
    }
    let text = |xml: &str| r.t.captures_iter(xml).map(|c| c[1].to_string()).collect::<String>();
    let shared: Vec<String> = read("xl/sharedStrings.xml", SAMPLE_BYTES).map(|x| r.si.captures_iter(&x).map(|c| text(&c[1])).collect()).unwrap_or_default();
    let names: Vec<String> = zip.file_names().filter(|n| n.strip_prefix("xl/worksheets/sheet").and_then(|n| n.strip_suffix(".xml")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))).map(str::to_string).collect();
    for name in names {
        let mut v = Vec::new();
        let Ok(part) = zip.by_name(&name) else { continue };
        if part.take(SAMPLE_BYTES).read_to_end(&mut v).is_err() {
            continue;
        }
        let xml = String::from_utf8_lossy(&v);
        let mut columns: HashMap<String, String> = HashMap::new();
        for c in r.cell.captures_iter(&xml) {
            let Some(at) = r.at.captures(&c[1]) else { continue };
            if at[2].parse::<u32>().unwrap_or(u32::MAX) > HEADER_ROWS {
                continue;
            }
            let body = c.get(2).map_or("", |m| m.as_str());
            let v = r.v.captures(body).map(|v| v[1].to_string());
            let t = if r.shared.is_match(&c[1]) { v.and_then(|v| v.parse::<usize>().ok()).and_then(|i| shared.get(i).cloned()).unwrap_or_default() } else { v.unwrap_or_else(|| text(body)) };
            if t.encode_utf16().count() <= 40 {
                if let Some(s) = r.speech.captures(&t) {
                    columns.insert(s[1].to_uppercase(), at[1].to_string());
                }
            }
        }
        if columns.len() == 6 && columns.values().collect::<HashSet<_>>().len() == 6 {
            return Some(own);
        }
    }
    None
}
