//! Round Mode: the record a debater can keep of a tournament round
//! (`src/editor/round-mode/`). While a round is on, some AI features are
//! blocked and a chained log notes what other people put into this device's
//! documents. The log's format, its check and the exported report are the
//! Electron app's, so a report reads the same whichever edition made it.

use crate::doc_diff::{diff_lines, para_text, LineType};
use crate::model::{Doc, Kind, Para};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const PAST_MAX: usize = 1000;
pub const EXCERPT_MAX: usize = 200;
/// The key a participant's declaration has in a session's `meta` map.
pub const WHO_PREFIX: &str = "who:";

pub const AI_MESSAGE: &str = "Round Mode is on, so this AI feature is blocked. Turn Round Mode off to use it.";
pub const AI_LINE: &str = "These AI features are blocked: Ask AI, Repair Text, AI translation, generating alt text or a table from an image, and drafting flashcards.";

pub type Sha<'a> = &'a dyn Fn(&str) -> String;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    pub started_at: i64,
    pub ended_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Active {
    pub id: String,
    pub started_at: i64,
    /// Records written so far.
    pub count: u64,
    /// The chain's latest value.
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub v: u32,
    pub active: Option<Active>,
    /// Finished rounds, oldest first: start and end times only.
    pub past: Vec<Past>,
}

impl Default for State {
    fn default() -> Self {
        State { v: 1, active: None, past: Vec::new() }
    }
}

impl State {
    /// Whatever can be read of a saved state; a part that can't is left out.
    pub fn parse(text: &str) -> State {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        State {
            v: 1,
            active: serde_json::from_value(v["active"].clone()).ok(),
            past: v["past"].as_array().map(|a| a.iter().filter_map(|p| serde_json::from_value(p.clone()).ok()).collect()).unwrap_or_default(),
        }
    }
}

/// The build that wrote a record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppInfo {
    pub version: String,
    pub edition: String,
    pub platform: String,
}

impl AppInfo {
    fn entry(&self, kind: &str) -> Map<String, Value> {
        entry(json!({ "k": kind, "version": self.version, "edition": self.edition, "platform": self.platform }))
    }
}

pub fn entry(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn genesis_seed(id: &str, started_at: i64) -> String {
    format!("cardmirror-round:{id}:{started_at}")
}

fn chained(sha: Sha, head: &str, line: &str) -> String {
    sha(&format!("{head}\n{line}"))
}

fn line_of(n: u64, at: i64, e: &Map<String, Value>, once: Option<&str>) -> String {
    let mut m = e.clone();
    m.insert("n".into(), n.into());
    m.insert("t".into(), at.into());
    if let Some(o) = once {
        m.insert("once".into(), o.into());
    }
    Value::Object(m).to_string()
}

/// Begin a round: the new state's `active` and the log's first line.
pub fn start(id: String, at: i64, info: &AppInfo, sha: Sha) -> (Active, String) {
    let line = line_of(1, at, &info.entry("start"), None);
    let head = chained(sha, &sha(&genesis_seed(&id, at)), &line);
    (Active { id, started_at: at, count: 1, head }, line)
}

/// Add a record to the chain; returns its line.
pub fn append(a: &mut Active, at: i64, e: &Map<String, Value>, once: Option<&str>, sha: Sha) -> String {
    let line = line_of(a.count + 1, at, e, once);
    a.head = chained(sha, &a.head, &line);
    a.count += 1;
    line
}

pub fn launch_entry(info: &AppInfo) -> Map<String, Value> {
    info.entry("launch")
}

/// End the round: only its times are kept.
pub fn stop(s: &mut State, at: i64) {
    if let Some(a) = s.active.take() {
        s.past.push(Past { started_at: a.started_at, ended_at: at });
        let extra = s.past.len().saturating_sub(PAST_MAX);
        s.past.drain(..extra);
    }
}

/// Records written just before a crash and not yet counted: count them.
pub fn adopt(a: &mut Active, lines: &[&str], sha: Sha) -> bool {
    if lines.len() as u64 <= a.count {
        return false;
    }
    a.head = lines.iter().fold(sha(&genesis_seed(&a.id, a.started_at)), |h, l| chained(sha, &h, l));
    a.count = lines.len() as u64;
    true
}

pub fn split_log(text: &str) -> Vec<&str> {
    text.split('\n').filter(|l| !l.is_empty()).collect()
}

/// The write-once keys already in a log.
pub fn once_keys(lines: &[&str]) -> HashSet<String> {
    lines.iter().filter(|l| l.contains("\"once\"")).filter_map(|l| serde_json::from_str::<Value>(l).ok()?["once"].as_str().map(str::to_string)).collect()
}

/// Whether the records are all there and unaltered; else why not.
pub fn verify(a: &Active, lines: &[&str], sha: Sha) -> Result<(), String> {
    let mut head = sha(&genesis_seed(&a.id, a.started_at));
    for (i, line) in lines.iter().enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Err(format!("Record {} cannot be read.", i + 1)) };
        if v["n"].as_u64() != Some(i as u64 + 1) {
            return Err(format!("Record {} is out of sequence.", i + 1));
        }
        head = chained(sha, &head, line);
    }
    if lines.len() as u64 != a.count {
        return Err(format!("{} of {} records are present; the log is incomplete.", lines.len(), a.count));
    }
    if head != a.head {
        return Err("The records do not match the chain; the log was altered.".into());
    }
    Ok(())
}

pub fn excerpt(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > EXCERPT_MAX {
        flat.chars().take(EXCERPT_MAX - 1).collect::<String>() + "\u{2026}"
    } else {
        flat
    }
}

/// "2 h 5 min".
pub fn elapsed(ms: i64) -> String {
    let total = (ms / 60000).max(0);
    let (d, h, m) = (total / 1440, total % 1440 / 60, total % 60);
    if d > 0 {
        format!("{d} d {h} h {m} min")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else if total < 1 {
        "less than a minute".into()
    } else {
        format!("{m} min")
    }
}

/// The status bar's "1:05".
pub fn pill_elapsed(ms: i64) -> String {
    let total = (ms / 60000).max(0);
    format!("{}:{:02}", total / 60, total % 60)
}

/// Minutes east of UTC at a time.
pub type Offset<'a> = &'a dyn Fn(i64) -> i32;

/// The local date and time of day.
fn local(ms: i64, offset: Offset) -> (String, String) {
    let s = (ms + offset(ms) as i64 * 60000).div_euclid(1000);
    let (days, sec) = (s.div_euclid(86400), s.rem_euclid(86400));
    // Days to a calendar date (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y}-{m:02}-{d:02}"), format!("{:02}:{:02}:{:02}", sec / 3600, sec % 3600 / 60, sec % 60))
}

/// Local time with its UTC offset, so a report reads the same anywhere.
pub fn format_time(ms: i64, offset: Offset) -> String {
    let (day, clock) = local(ms, offset);
    let o = offset(ms);
    format!("{day} {clock} UTC{}{:02}:{:02}", if o >= 0 { '+' } else { '-' }, o.abs() / 60, o.abs() % 60)
}

pub fn report_file_name(ms: i64, offset: Offset) -> String {
    let (day, clock) = local(ms, offset);
    format!("round-mode-report-{day}-{}.txt", clock[..5].replace(':', ""))
}

/// The value under `who:<session id>`: a machine id and a display name.
pub fn encode_declaration(rid: &str, name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{rid}\n{}", name.chars().take(80).collect::<String>())
}

/// A declaration as (machine id, name).
pub fn decode_declaration(value: &str) -> (String, String) {
    let (rid, name) = value.split_once('\n').unwrap_or(("", value));
    (rid.to_string(), name.to_string())
}

/// What one merge of other people's edits did to a document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub ins: usize,
    pub del: usize,
    pub ins_text: String,
    pub del_text: String,
    pub fmt: Vec<String>,
    pub fmt_text: String,
    /// A paragraph of the new document near the first change.
    pub para: usize,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.ins == 0 && self.del == 0 && self.fmt.is_empty()
    }
}

/// What differs between two texts once their common start and end are gone.
fn trim_common(a: &str, b: &str) -> (String, String) {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let s = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let e = a[s..].iter().rev().zip(b[s..].iter().rev()).take_while(|(x, y)| x == y).count();
    (a[s..a.len() - e].iter().collect(), b[s..b.len() - e].iter().collect())
}

/// How the formatting of two paragraphs with the same text differs.
fn format_changes(a: &Para, b: &Para, out: &mut Change) {
    let mut notes = BTreeSet::new();
    if a.kind != b.kind || a.indent != b.indent || a.align != b.align {
        notes.insert("structure".to_string());
    }
    let names = |p: &Para| -> Vec<(usize, Vec<String>)> { p.runs.iter().map(|r| (r.text.chars().count(), mark_names(&r.marks))).collect() };
    let (ra, rb) = (names(a), names(b));
    let (mut i, mut j, mut da, mut db, mut at) = (0, 0, 0, 0, 0);
    let text: Vec<char> = b.text().chars().collect();
    let mut first: Option<String> = None;
    while i < ra.len() && j < rb.len() {
        let n = (ra[i].0 - da).min(rb[j].0 - db);
        let (x, y) = (&ra[i].1, &rb[j].1);
        let before = notes.len();
        notes.extend(y.iter().filter(|m| !x.contains(m)).map(|m| format!("added {m}")));
        notes.extend(x.iter().filter(|m| !y.contains(m)).map(|m| format!("removed {m}")));
        if (x != y || notes.len() != before) && first.is_none() {
            first = Some(text[at.min(text.len())..(at + n).min(text.len())].iter().collect());
        }
        (da, db, at) = (da + n, db + n, at + n);
        if da == ra[i].0 {
            (i, da) = (i + 1, 0);
        }
        if db == rb[j].0 {
            (j, db) = (j + 1, 0);
        }
    }
    if out.fmt_text.is_empty() && !notes.is_empty() {
        out.fmt_text = excerpt(&first.unwrap_or_else(|| b.text()));
    }
    for n in notes {
        if !out.fmt.contains(&n) {
            out.fmt.push(n);
        }
    }
}

/// The names the Electron app's marks have, for a report that reads alike.
fn mark_names(m: &crate::model::Marks) -> Vec<String> {
    use crate::model::Evidence::*;
    let mut v = Vec::new();
    match m.evidence {
        Some(Cite) => v.push("cite"),
        Some(Underline) => v.push("underline"),
        Some(Emphasis) => v.push("emphasis"),
        None => {}
    }
    for (on, name) in [(m.undertag, "undertag"), (m.analytic, "analytic"), (m.underline_direct, "underline"), (m.bold, "bold"), (m.bold_off, "bold_off"), (m.italic, "italic"), (m.strike, "strikethrough"), (m.superscript, "superscript"), (m.subscript, "subscript"), (m.link.is_some(), "link"), (!m.comments.is_empty(), "comment_range")] {
        if on {
            v.push(name);
        }
    }
    let mut v: Vec<String> = v.into_iter().map(str::to_string).collect();
    for (value, name) in [(&m.highlight, "highlight"), (&m.shading, "shading"), (&m.color, "font_color"), (&m.font, "font_family")] {
        if value.is_some() {
            v.push(name.to_string());
        }
    }
    if m.size.is_some() {
        v.push("font_size".into());
    }
    v
}

/// What turning `old` into `new` added, removed and reformatted.
pub fn describe_change(old: &Doc, new: &Doc) -> Change {
    let mut out = Change::default();
    let (a, b) = (&old.paras, &new.paras);
    let s = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let e = a[s..].iter().rev().zip(b[s..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ta, tb): (Vec<String>, Vec<String>) = (a[s..a.len() - e].iter().map(para_text).collect(), b[s..b.len() - e].iter().map(para_text).collect());
    out.para = s.min(b.len().saturating_sub(1));
    let (ra, rb): (Vec<&str>, Vec<&str>) = (ta.iter().map(String::as_str).collect(), tb.iter().map(String::as_str).collect());
    let (mut added, mut removed) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    let mut seen = false;
    // Runs of removed then added lines pair up, so a word typed in a
    // paragraph is that word and not the paragraph twice.
    let (mut gone, mut came): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    let mut settle = |gone: &mut Vec<&str>, came: &mut Vec<&str>, out: &mut Change| {
        let n = gone.len().max(came.len());
        for k in 0..n {
            let (x, y) = trim_common(gone.get(k).unwrap_or(&""), came.get(k).unwrap_or(&""));
            if !x.is_empty() {
                out.del += x.chars().count();
                removed.push(x);
            }
            if !y.is_empty() {
                out.ins += y.chars().count();
                added.push(y);
            }
        }
        gone.clear();
        came.clear();
    };
    for l in diff_lines(&ra, &rb) {
        match l.ty {
            LineType::Equal => {
                settle(&mut gone, &mut came, &mut out);
                if a[s + i] != b[s + j] {
                    format_changes(&a[s + i], &b[s + j], &mut out);
                }
                i += 1;
                j += 1;
            }
            LineType::Remove => {
                gone.push(ra[i]);
                i += 1;
            }
            LineType::Add => {
                came.push(rb[j]);
                j += 1;
            }
        }
        if !seen && (out.ins + out.del > 0 || !out.fmt.is_empty() || !came.is_empty()) {
            seen = true;
            out.para = (s + j.saturating_sub(1)).min(b.len().saturating_sub(1));
        }
    }
    settle(&mut gone, &mut came, &mut out);
    out.ins_text = added.join(" \u{2026} ").chars().take(600).collect();
    out.del_text = removed.join(" \u{2026} ").chars().take(600).collect();
    out
}

/// The nearest heading at or above a paragraph.
pub fn heading_above(doc: &Doc, para: usize) -> String {
    let heading = |k: Kind| matches!(k, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag | Kind::Analytic);
    doc.paras.iter().take(para + 1).rev().filter(|p| heading(p.kind)).map(|p| p.text().trim().to_string()).find(|t| !t.is_empty()).unwrap_or_default()
}

/// Someone who edited, as the log records them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Author {
    pub peer: String,
    pub name: String,
    pub rid: String,
}

const BURST_IDLE_MS: i64 = 3000;
const BURST_MAX_MS: i64 = 15000;

struct Burst {
    key: String,
    by: Vec<Author>,
    place: String,
    change: Change,
    started: i64,
    last: i64,
}

/// One co-editing session's part of the log: a burst of edits by the same
/// people in the same place is one record.
#[derive(Default)]
pub struct SessionLog {
    declared: HashMap<String, String>,
    burst: Option<Burst>,
    /// Said to be open in this round's log.
    pub open: bool,
}

/// What a session's records are labelled with.
pub struct Label<'a> {
    pub session: &'a str,
    pub title: &'a str,
    pub file: &'a str,
    pub role: &'a str,
}

impl SessionLog {
    fn declare(l: &Label, peer: &str, value: &str, was: Option<&str>) -> Map<String, Value> {
        let (rid, name) = decode_declaration(value);
        let mut e = entry(json!({ "k": "declare", "session": l.session, "title": l.title, "peer": peer, "rid": rid, "name": name }));
        if let Some(w) = was {
            let (rid, name) = decode_declaration(w);
            e.insert("was".into(), json!({ "rid": rid, "name": name }));
        }
        e
    }

    /// The session's participants said who they are (`own` is this device).
    pub fn declarations(&mut self, l: &Label, own: &str, all: &[(String, String)]) -> Vec<Map<String, Value>> {
        let mut out = Vec::new();
        for (peer, value) in all.iter().filter(|(p, _)| p != own) {
            let was = self.declared.insert(peer.clone(), value.clone());
            if was.as_ref() != Some(value) && self.open {
                out.push(Self::declare(l, peer, value, was.as_deref()));
            }
        }
        out
    }

    /// The session is open during a round: say so, and who is in it.
    pub fn opened(&mut self, l: &Label) -> Vec<Map<String, Value>> {
        self.open = true;
        let mut out = vec![entry(json!({ "k": "session-open", "session": l.session, "title": l.title, "file": l.file, "role": l.role }))];
        let mut who: Vec<_> = self.declared.iter().collect();
        who.sort();
        out.extend(who.into_iter().map(|(p, v)| Self::declare(l, p, v, None)));
        out
    }

    pub fn closed(&mut self, l: &Label) -> Vec<Map<String, Value>> {
        let mut out: Vec<_> = self.flush(l).into_iter().collect();
        if std::mem::take(&mut self.open) {
            out.push(entry(json!({ "k": "session-close", "session": l.session, "title": l.title })));
        }
        out
    }

    /// The round ended: nothing waiting is written.
    pub fn round_over(&mut self) {
        self.burst = None;
        self.open = false;
    }

    /// Other people (`peers`, with the names they show) changed the document.
    pub fn edited(&mut self, l: &Label, peers: &[(String, String)], change: Change, place: String, now: i64) -> Option<Map<String, Value>> {
        if peers.is_empty() || change.is_empty() {
            return None;
        }
        let mut ids: Vec<&str> = peers.iter().map(|p| p.0.as_str()).collect();
        ids.sort_unstable();
        let key = format!("{}|{place}", ids.join(","));
        let done = self.burst.as_ref().is_some_and(|b| b.key != key || now - b.started > BURST_MAX_MS);
        let out = if done { self.flush(l) } else { None };
        let by = |(peer, shown): &(String, String)| {
            let (rid, name) = self.declared.get(peer).map(|v| decode_declaration(v)).unwrap_or_default();
            Author { peer: peer.clone(), name: if name.is_empty() { shown.clone() } else { name }, rid }
        };
        match &mut self.burst {
            Some(b) => {
                let c = &mut b.change;
                c.ins += change.ins;
                c.del += change.del;
                // Typing arrives a few characters at a time: joined as typed.
                if c.ins_text.chars().count() < 400 {
                    c.ins_text += &change.ins_text;
                }
                if !change.del_text.is_empty() && c.del_text.chars().count() < 400 {
                    if !c.del_text.is_empty() {
                        c.del_text += " \u{2026} ";
                    }
                    c.del_text += &change.del_text;
                }
                for f in change.fmt {
                    if !c.fmt.contains(&f) {
                        c.fmt.push(f);
                    }
                }
                if c.fmt_text.is_empty() {
                    c.fmt_text = change.fmt_text;
                }
                b.last = now;
            }
            None => self.burst = Some(Burst { key, by: peers.iter().map(by).collect(), place, change, started: now, last: now }),
        }
        out
    }

    /// Whether a burst is waiting to be written.
    pub fn waiting(&self) -> bool {
        self.burst.is_some()
    }

    /// Write a burst that has gone quiet.
    pub fn tick(&mut self, l: &Label, now: i64) -> Option<Map<String, Value>> {
        self.burst.as_ref().is_some_and(|b| now - b.last >= BURST_IDLE_MS).then(|| self.flush(l)).flatten()
    }

    pub fn flush(&mut self, l: &Label) -> Option<Map<String, Value>> {
        let b = self.burst.take()?;
        let c = b.change;
        let mut e = entry(json!({
            "k": "edit", "session": l.session, "title": l.title, "file": l.file, "by": b.by, "where": b.place,
            "ins": c.ins, "del": c.del, "insText": excerpt(&c.ins_text), "delText": excerpt(&c.del_text),
        }));
        if !c.fmt.is_empty() {
            e.insert("fmt".into(), json!(c.fmt));
            e.insert("fmtText".into(), json!(c.fmt_text));
        }
        Some(e)
    }
}

/// A contact on this device: name, personal code, and the machine id it hashes to.
#[derive(Clone, Debug)]
pub struct Contact {
    pub name: String,
    pub code: String,
    pub rid: String,
}

pub struct Report<'a> {
    pub active: &'a Active,
    pub lines: &'a [&'a str],
    pub verdict: Result<(), String>,
    pub past: &'a [Past],
    pub now: i64,
    pub app: &'a AppInfo,
    pub contacts: &'a [Contact],
    pub offset: Offset<'a>,
}

fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

impl Report<'_> {
    fn by_rid(&self, rid: &str) -> Option<&Contact> {
        self.contacts.iter().rev().find(|c| !rid.is_empty() && c.rid == rid)
    }

    fn who(&self, a: &Author) -> String {
        let name = if a.name.is_empty() { "No name given" } else { &a.name };
        if a.rid.is_empty() {
            return format!("\"{name}\" \u{2014} declared no machine id (session id {})", a.peer);
        }
        match self.by_rid(&a.rid) {
            Some(c) => format!("\"{name}\" \u{2014} your contact \"{}\", personal code {} (machine id {})", c.name, c.code, a.rid),
            None => format!("\"{name}\" \u{2014} machine id {} (not in this device's contacts)", a.rid),
        }
    }

    fn short(&self, a: &Author) -> String {
        match self.by_rid(&a.rid) {
            Some(c) => format!("{} ({})", if a.name.is_empty() { &c.name } else { &a.name }, c.name),
            None if a.name.is_empty() => format!("session id {}", a.peer),
            None => a.name.clone(),
        }
    }

    fn sender(&self, name: &str, code: &str) -> String {
        let contact = self.contacts.iter().rev().find(|c| !code.is_empty() && c.code == code);
        let given = if name.is_empty() { "No name given" } else { name };
        match contact {
            Some(c) => format!("\"{}\" \u{2014} your contact \"{}\", personal code {code}", if name.is_empty() { &c.name } else { name }, c.name),
            None if code.is_empty() => format!("\"{given}\" \u{2014} gave no personal code"),
            None => format!("\"{given}\" \u{2014} personal code {code} (not in this device's contacts)"),
        }
    }

    pub fn render(&self) -> String {
        let recs: Vec<Value> = self.lines.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|r| r["k"].is_string()).collect();
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let or = |a: String, b: &str| if a.is_empty() { b.to_string() } else { a };
        let authors = |v: &Value| -> Vec<Author> { v.as_array().map(|a| a.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect()).unwrap_or_default() };
        let when = |ms: i64| format_time(ms, self.offset);
        let clock = |ms: i64| local(ms, self.offset).1;

        // People and files, from the edit records, in the order first seen.
        let mut people: Vec<(String, Author, usize, Vec<String>)> = Vec::new();
        let mut files: Vec<(String, usize, Vec<String>)> = Vec::new();
        for r in recs.iter().filter(|r| r["k"] == "edit") {
            let file = or(or(s(&r["file"]), &s(&r["title"])), "Untitled session");
            let fi = files.iter().position(|f| f.0 == file).unwrap_or_else(|| {
                files.push((file.clone(), 0, Vec::new()));
                files.len() - 1
            });
            files[fi].1 += 1;
            for a in authors(&r["by"]) {
                let key = if a.rid.is_empty() { format!("peer:{}", a.peer) } else { a.rid.clone() };
                let short = self.short(&a);
                let pi = people.iter().position(|p| p.0 == key).unwrap_or_else(|| {
                    people.push((key, a, 0, Vec::new()));
                    people.len() - 1
                });
                people[pi].2 += 1;
                if !people[pi].3.contains(&file) {
                    people[pi].3.push(file.clone());
                }
                if !files[fi].2.contains(&short) {
                    files[fi].2.push(short);
                }
            }
        }
        let count = |k: &str| recs.iter().filter(|r| r["k"] == k).count();
        let launches: Vec<i64> = recs.iter().filter(|r| r["k"] == "launch").map(|r| r["t"].as_i64().unwrap_or(0)).collect();

        let mut out: Vec<String> = Vec::new();
        macro_rules! p { ($($t:tt)*) => { out.push(format!($($t)*)) } }
        fn rule(out: &mut Vec<String>, title: &str) {
            out.extend([String::new(), title.to_string(), "-".repeat(title.len())]);
        }
        let (a, app) = (self.active, self.app);
        p!("CardMirror Round Mode report");
        p!("============================");
        p!("Exported:       {}", when(self.now));
        p!("Round Mode on:  {}  ({} before this export)", when(a.started_at), elapsed(self.now - a.started_at));
        p!("This device:    CardMirror {}, {}, {}", app.version, app.edition, app.platform);
        for l in [
            "",
            "While Round Mode is on, this copy of CardMirror blocks these AI features:",
            "Ask AI, Repair Text, AI translation, generating alt text or a table from an",
            "image, and drafting flashcards. It also records the outside contributions",
            "listed below. The log stays on this",
            "device; this file exists because its owner chose to export it.",
            "",
            "What this report cannot show: anything done outside this copy of CardMirror,",
            "and whether names and machine ids are truthful. Each person supplies their",
            "own. A machine id is matched to a personal code only when that person is in",
            "this device's contacts.",
        ] {
            p!("{l}");
        }

        rule(&mut out, "People who edited sessions open on this device");
        if people.is_empty() {
            p!("Nobody else edited a session open on this device.");
        }
        for (_, who, n, fs) in &people {
            p!("- {}", self.who(who));
            p!("    {n} {} in: {}", plural(*n, "entry", "entries"), fs.join("; "));
        }

        rule(&mut out, "Files that received those edits");
        if files.is_empty() {
            p!("None.");
        }
        for (f, n, who) in &files {
            p!("- {f}");
            p!("    {n} {} by: {}", plural(*n, "entry", "entries"), or(who.join(", "), "unknown"));
        }

        rule(&mut out, "Cards sent and received");
        p!("Received: {}. Sent: {}.", count("card-in"), count("card-out"));
        p!("Names and personal codes on cards are supplied by the sender.");

        rule(&mut out, "Launches");
        if launches.is_empty() {
            p!("CardMirror was not restarted during the round.");
        } else {
            let at: Vec<String> = launches.iter().map(|t| clock(*t)).collect();
            p!("CardMirror was started {} more {} during the round: {}.", at.len(), plural(at.len(), "time", "times"), at.join(", "));
        }
        p!("Time between launches when the app was closed is not recorded.");

        rule(&mut out, "Timeline");
        let mut day = String::new();
        for r in &recs {
            let (this_day, time) = local(r["t"].as_i64().unwrap_or(0), self.offset);
            if this_day != day {
                p!("[{this_day}]");
                day = this_day;
            }
            let at = format!("  {time}  #{}  ", r["n"]);
            let pad = " ".repeat(at.len());
            let title = or(s(&r["title"]), "Untitled session");
            let kind = or(s(&r["type"]), "an item");
            match r["k"].as_str().unwrap_or("") {
                "start" => p!("{at}Round Mode turned on. CardMirror {}, {}, {}.", s(&r["version"]), s(&r["edition"]), s(&r["platform"])),
                "launch" => p!("{at}CardMirror started ({}, {}).", s(&r["version"]), s(&r["edition"])),
                "session-open" => {
                    let file = s(&r["file"]);
                    let saved = if file.is_empty() { ", not saved to a file".to_string() } else { format!(", saved as {file}") };
                    p!("{at}Session open: \"{title}\"{saved} ({}).", or(s(&r["role"]), "participant"));
                }
                "session-close" => p!("{at}Session closed on this device: \"{title}\"."),
                "declare" => {
                    let who = Author { peer: s(&r["peer"]), name: s(&r["name"]), rid: s(&r["rid"]) };
                    p!("{at}In \"{title}\", session id {} is {}.", who.peer, self.who(&who));
                    if r["was"].is_object() {
                        p!("{pad}CHANGED: it was previously declared as \"{}\", machine id {}.", s(&r["was"]["name"]), or(s(&r["was"]["rid"]), "none"));
                    }
                }
                "edit" => {
                    let by: Vec<String> = authors(&r["by"]).iter().map(|x| self.short(x)).collect();
                    let mut parts = Vec::new();
                    for (verb, key) in [("added", "ins"), ("removed", "del")] {
                        let n = r[key].as_u64().unwrap_or(0) as usize;
                        if n > 0 {
                            parts.push(format!("{verb} {n} {}", plural(n, "character", "characters")));
                        }
                    }
                    let fmt: Vec<&str> = r["fmt"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                    if !fmt.is_empty() {
                        parts.push(format!("changed formatting ({})", fmt.join(", ")));
                    }
                    let place = s(&r["where"]);
                    let place = if place.is_empty() { place } else { format!(", under \u{201c}{place}\u{201d}") };
                    p!("{at}{} {} in \"{title}\"{place}.", or(by.join(" and "), "someone not identified"), or(parts.join(", "), "changed the document"));
                    for (label, key) in [("Added:  ", "insText"), ("Removed:", "delText"), ("On:     ", "fmtText")] {
                        let t = s(&r[key]);
                        if !t.is_empty() {
                            p!("{pad}{label} {t}");
                        }
                    }
                }
                "card-in" => p!("{at}Received {kind} \"{}\" from {}.", s(&r["label"]), self.sender(&s(&r["name"]), &s(&r["code"]))),
                "card-out" => {
                    let to: Vec<String> = r["to"].as_array().map(|t| t.iter().map(|x| self.sender(&s(&x["name"]), &s(&x["code"]))).collect()).unwrap_or_default();
                    p!("{at}Sent {kind} \"{}\" to {}.", s(&r["label"]), or(to.join("; "), "nobody"));
                }
                k => p!("{at}{k}"),
            }
        }

        rule(&mut out, "Verification");
        match &self.verdict {
            Ok(()) => p!("Log check: PASSED. Every record is present and in sequence."),
            Err(e) => p!("Log check: FAILED. {e}"),
        }
        p!("Records: {} present, {} written. Latest chain value: {}", self.lines.len(), a.count, a.head);
        for l in [
            "",
            "To check by hand: start from the SHA-256 (hex) of the seed line below. For",
            "each record in order, take the SHA-256 of the previous value, a newline, and",
            "the record exactly as printed. The last value must equal the latest chain",
            "value above. A passing check shows the records were not cut or edited after",
            "they were written; it cannot rule out a modified copy of the app.",
        ] {
            p!("{l}");
        }
        p!("Seed: {}", genesis_seed(&a.id, a.started_at));
        p!("Records:");
        out.extend(self.lines.iter().map(|l| l.to_string()));

        rule(&mut out, "Past rounds on this device");
        if self.past.is_empty() {
            p!("None recorded.");
        }
        for r in self.past.iter().rev() {
            p!("- {}  to  {}  ({})", when(r.started_at), when(r.ended_at), elapsed(r.ended_at - r.started_at));
        }
        out.push(String::new());
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not SHA-256 (core has none): any chained hash shows the logic.
    fn sha(s: &str) -> String {
        format!("{:016x}", s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)))
    }

    fn info() -> AppInfo {
        AppInfo { version: "1.22.0".into(), edition: "CardMirror Native".into(), platform: "macOS".into() }
    }

    #[test]
    fn a_round_starts_logs_and_ends() {
        let (mut a, first) = start("r1".into(), 1000, &info(), &sha);
        let second = append(&mut a, 2000, &entry(json!({"k": "card-in"})), Some("in:1"), &sha);
        let lines = [first.as_str(), second.as_str()];
        assert_eq!(verify(&a, &lines, &sha), Ok(()));
        assert!(once_keys(&lines).contains("in:1"));
        assert!(verify(&a, &lines[..1], &sha).unwrap_err().contains("1 of 2"));
        let altered = second.replace("card-in", "card-out");
        assert!(verify(&a, &[&first, &altered], &sha).unwrap_err().contains("altered"));
        assert!(verify(&a, &[&second, &first], &sha).unwrap_err().contains("out of sequence"));
        let mut s = State { active: Some(a), ..Default::default() };
        stop(&mut s, 5000);
        assert_eq!((s.active.is_none(), s.past.clone()), (true, vec![Past { started_at: 1000, ended_at: 5000 }]));
        assert_eq!(State::parse(&serde_json::to_string(&s).unwrap()), s);
        assert_eq!(State::parse("nonsense"), State::default());
    }

    #[test]
    fn records_written_before_a_crash_are_counted() {
        let (mut a, first) = start("r1".into(), 1000, &info(), &sha);
        let saved = a.clone();
        let second = append(&mut a, 2000, &entry(json!({"k": "x"})), None, &sha);
        let mut back = saved;
        assert!(adopt(&mut back, &[&first, &second], &sha));
        assert_eq!(back, a);
        assert!(!adopt(&mut back, &[&first, &second], &sha));
    }

    fn doc(paras: &[(Kind, &str)]) -> Doc {
        Doc { paras: paras.iter().map(|(k, t)| Para::new(*k, vec![crate::model::Run::plain(*t)])).collect(), ..Default::default() }
    }

    #[test]
    fn a_change_shows_only_what_differs() {
        let a = doc(&[(Kind::Tag, "Growth is good"), (Kind::Normal, "It lifts people out."), (Kind::Normal, "End.")]);
        let b = doc(&[(Kind::Tag, "Growth is good"), (Kind::Normal, "It lifts many people out."), (Kind::Normal, "End.")]);
        let c = describe_change(&a, &b);
        assert_eq!((c.ins, c.del, c.para), (5, 0, 1));
        assert_eq!(c.ins_text.trim(), "many");
        assert_eq!(heading_above(&b, c.para), "Growth is good");
        assert!(describe_change(&a, &a).is_empty());
        let mut d = a.clone();
        d.paras[1].runs[0].marks.bold = true;
        let c = describe_change(&a, &d);
        assert_eq!((c.ins, c.del, c.fmt, c.fmt_text), (0, 0, vec!["added bold".to_string()], "It lifts people out.".to_string()));
    }

    #[test]
    fn a_burst_is_one_record() {
        let l = Label { session: "abcd", title: "1AC", file: "1AC.cmir", role: "host" };
        let mut s = SessionLog::default();
        assert!(s.declarations(&l, "9", &[("7".into(), encode_declaration("rid", " Ann  B ")), ("9".into(), "me".into())]).is_empty());
        assert_eq!(s.opened(&l).len(), 2);
        let who = [("7".to_string(), "shown".to_string())];
        let typed = |t: &str| Change { ins: t.len(), ins_text: t.into(), ..Default::default() };
        assert!(s.edited(&l, &who, typed("he"), "Tag".into(), 0).is_none());
        assert!(s.edited(&l, &who, typed("llo"), "Tag".into(), 500).is_none());
        assert!(s.tick(&l, 2000).is_none());
        let e = s.tick(&l, 3600).unwrap();
        assert_eq!((e["insText"].as_str(), e["ins"].as_u64(), e["by"][0]["name"].as_str()), (Some("hello"), Some(5), Some("Ann B")));
        // Another place ends the burst before it.
        s.edited(&l, &who, typed("a"), "Tag".into(), 5000);
        assert!(s.edited(&l, &who, typed("b"), "Other".into(), 5001).is_some());
        assert_eq!(s.closed(&l).len(), 2);
        // A changed declaration is said as one.
        s.open = true;
        let e = s.declarations(&l, "9", &[("7".into(), "rid2\nCy".into())]);
        assert_eq!(e[0]["was"]["name"], "Ann B");
    }

    /// The report the Electron app writes from the same log
    /// (`tests/round_report.txt`, made with its `renderRoundReport`).
    #[test]
    fn the_report_matches_the_electron_apps() {
        let log = include_str!("../tests/round_log.jsonl");
        let want = include_str!("../tests/round_report.txt");
        let lines = split_log(log);
        let active = Active { id: "abc".into(), started_at: 1_790_000_000_000, count: lines.len() as u64, head: "beef".into() };
        let past = [Past { started_at: 1_780_000_000_000, ended_at: 1_780_007_500_000 }, Past { started_at: 1_781_000_000_000, ended_at: 1_781_000_030_000 }];
        let contacts = [Contact { name: "Ann".into(), code: "cmk1.ann".into(), rid: "RID1".into() }];
        let got = Report { active: &active, lines: &lines, verdict: Err("Record 3 cannot be read.".into()), past: &past, now: 1_790_100_000_000, app: &info(), contacts: &contacts, offset: &|_| 0 }.render();
        for (g, w) in got.lines().zip(want.lines()) {
            assert_eq!(g, w);
        }
        assert_eq!(got, want);
    }

    #[test]
    fn times_read_as_in_the_electron_app() {
        assert_eq!(format_time(1_790_000_000_000, &|_| -420), "2026-09-21 07:13:20 UTC-07:00");
        assert_eq!(report_file_name(0, &|_| 0), "round-mode-report-1970-01-01-0000.txt");
        assert_eq!((elapsed(59_000).as_str(), elapsed(3_900_000).as_str(), pill_elapsed(3_900_000).as_str()), ("less than a minute", "1 h 5 min", "1:05"));
    }
}
