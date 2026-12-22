//! Flashcards (the desktop's "Learn" store): `learn-store.ts`,
//! `learn-scheduler.ts` and `learn-anchor.ts`.
//!
//! The store is the same JSON blob the desktop keeps in its data folder
//! (`learn-store.json`), so both editions share one library and one review
//! schedule. Parts the Rust edition doesn't use (AI threads, private notes,
//! any newer fields) are carried through untouched.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::model::{Doc, Kind};
use crate::Pos;

// ---------- the store ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardType {
    Qa,
    Cloze,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardDef {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: CardType,
    pub front: String,
    pub back: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardState {
    New,
    Learning,
    Review,
    Suspended,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleEntry {
    pub card_id: String,
    pub state: CardState,
    /// Local day it's next due, `YYYY-MM-DD`.
    pub due_on: String,
    pub interval_days: f64,
    pub reps: f64,
    pub lapses: f64,
    pub last_reviewed: Option<String>,
}

/// Where an annotation sits in a document (`AnchorDescriptor`): the quoted
/// text with some context on each side and a position hint, all in UTF-16
/// units over the document's flattened text, as the desktop counts them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    pub quote: String,
    pub prefix: String,
    pub suffix: String,
    pub approx_pos: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardAnchor {
    pub card_id: String,
    pub doc_id: String,
    pub anchor: Option<Anchor>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewLogEntry {
    pub card_id: String,
    pub at: String,
    pub grade: Grade,
    pub interval_before: f64,
    pub interval_after: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomDeck {
    pub deck_id: String,
    pub name: String,
    pub card_ids: Vec<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocEntry {
    pub doc_id: String,
    /// Newest first.
    pub known_paths: Vec<String>,
    pub last_name: String,
    pub format: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Remembered,
    Forgot,
}

/// A review scope (`Scope`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    File(String),
    Deck(String),
}

/// One row of the review breakdown: a file or deck with cards due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakdownRow {
    pub label: String,
    pub due: usize,
    pub scope: Scope,
}

/// `stripKnownExt`: a name without a trailing `.cmir` / `.docx` (any case).
pub fn strip_known_ext(name: &str) -> String {
    let lower = name.to_lowercase();
    for ext in [".cmir", ".docx"] {
        if lower.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name.to_string()
}

/// A card in an export file (`ExportedCard`): no id (an import always
/// adds), its schedule (or none to start fresh) and its file groundings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedCard {
    #[serde(rename = "type")]
    pub ty: CardType,
    pub front: String,
    pub back: String,
    pub schedule: Option<Value>,
    pub anchors: Vec<Value>,
}

const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnStore {
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub cards: Vec<CardDef>,
    #[serde(default)]
    pub schedules: Vec<ScheduleEntry>,
    #[serde(default)]
    pub anchors: Vec<CardAnchor>,
    /// The desktop's AI threads and private notes: kept as they are.
    #[serde(default)]
    pub ai_threads: Vec<Value>,
    #[serde(default)]
    pub notes: Vec<Value>,
    #[serde(default)]
    pub log: Vec<ReviewLogEntry>,
    #[serde(default)]
    pub decks: Vec<CustomDeck>,
    #[serde(default)]
    pub docs: Vec<DocEntry>,
    /// Anything newer: written back as it was read.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn version() -> u32 {
    VERSION
}

impl LearnStore {
    /// `loadJson`: a blob that doesn't parse reads as empty (the caller
    /// keeps the file aside rather than overwrite it).
    pub fn from_json(json: &str) -> Result<LearnStore, serde_json::Error> {
        let mut s: LearnStore = serde_json::from_str(json)?;
        if s.version == 0 {
            s.version = VERSION;
        }
        Ok(s)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn card(&self, id: &str) -> Option<&CardDef> {
        self.cards.iter().find(|c| c.id == id)
    }

    pub fn schedule(&self, id: &str) -> Option<&ScheduleEntry> {
        self.schedules.iter().find(|s| s.card_id == id)
    }

    fn schedule_mut(&mut self, id: &str) -> Option<&mut ScheduleEntry> {
        self.schedules.iter_mut().find(|s| s.card_id == id)
    }

    pub fn anchors_for_doc<'a>(&'a self, doc_id: &'a str) -> impl Iterator<Item = &'a CardAnchor> + 'a {
        self.anchors.iter().filter(move |a| a.doc_id == doc_id)
    }

    pub fn doc(&self, doc_id: &str) -> Option<&DocEntry> {
        self.docs.iter().find(|d| d.doc_id == doc_id)
    }

    fn card_ids_for(&self, scope: &Scope) -> Vec<String> {
        match scope {
            Scope::All => self.cards.iter().map(|c| c.id.clone()).collect(),
            Scope::File(d) => {
                let mut v: Vec<String> = self.anchors_for_doc(d).map(|a| a.card_id.clone()).collect();
                v.dedup();
                v
            }
            Scope::Deck(d) => self.decks.iter().find(|x| &x.deck_id == d).map(|x| x.card_ids.clone()).unwrap_or_default(),
        }
    }

    fn schedules_for(&self, scope: &Scope) -> Vec<&ScheduleEntry> {
        let ids = self.card_ids_for(scope);
        self.schedules.iter().filter(|s| ids.contains(&s.card_id)).collect()
    }

    /// Distinct cards due in a scope.
    pub fn due_count(&self, scope: &Scope, today: &str) -> usize {
        let mut ids: Vec<&str> = self.schedules_for(scope).into_iter().filter(|s| is_due(s, today)).map(|s| s.card_id.as_str()).collect();
        ids.sort();
        ids.dedup();
        ids.len()
    }

    /// The review breakdown (`renderLearn`): every file and every custom deck
    /// with something due today, the most due first (ties keep files before
    /// decks, each in the store's order). Scopes with nothing due are left out
    /// to keep the list short and actionable.
    pub fn review_breakdown(&self, today: &str) -> Vec<BreakdownRow> {
        let mut rows = Vec::new();
        for d in &self.docs {
            let scope = Scope::File(d.doc_id.clone());
            let due = self.due_count(&scope, today);
            if due > 0 {
                rows.push(BreakdownRow { label: d.last_name.clone(), due, scope });
            }
        }
        for d in &self.decks {
            let scope = Scope::Deck(d.deck_id.clone());
            let due = self.due_count(&scope, today);
            if due > 0 {
                rows.push(BreakdownRow { label: d.name.clone(), due, scope });
            }
        }
        rows.sort_by(|a, b| b.due.cmp(&a.due));
        rows
    }

    pub fn total_count(&self, scope: &Scope) -> usize {
        let mut ids = self.card_ids_for(scope);
        ids.sort();
        ids.dedup();
        ids.len()
    }

    /// The review queue for a scope (`buildQueue`): due cards, new and
    /// learning before reviews, then by due date.
    pub fn queue(&self, scope: &Scope, today: &str) -> Vec<String> {
        let mut due: Vec<&ScheduleEntry> = Vec::new();
        for s in self.schedules_for(scope) {
            if !is_due(s, today) {
                continue;
            }
            match due.iter_mut().find(|d| d.card_id == s.card_id) {
                Some(d) if s.due_on < d.due_on => *d = s,
                Some(_) => {}
                None => due.push(s),
            }
        }
        let rank = |s: CardState| if matches!(s, CardState::New | CardState::Learning) { 0 } else { 1 };
        due.sort_by(|a, b| rank(a.state).cmp(&rank(b.state)).then_with(|| a.due_on.cmp(&b.due_on)));
        due.into_iter().map(|s| s.card_id.clone()).collect()
    }

    /// Create or replace a card's content; a new card is due today.
    pub fn upsert_card(&mut self, card: CardDef, today: &str) {
        let id = card.id.clone();
        match self.cards.iter_mut().find(|c| c.id == id) {
            Some(c) => *c = card,
            None => self.cards.push(card),
        }
        if self.schedule(&id).is_none() {
            self.schedules.push(new_schedule(&id, today));
        }
    }

    /// Set or replace a card's grounding in a file.
    pub fn set_anchor(&mut self, card_id: &str, doc_id: &str, anchor: Option<Anchor>) {
        match self.anchors.iter_mut().find(|a| a.card_id == card_id && a.doc_id == doc_id) {
            Some(a) => a.anchor = anchor,
            None => self.anchors.push(CardAnchor { card_id: card_id.into(), doc_id: doc_id.into(), anchor }),
        }
    }

    /// `registerDoc`: remember a file's name, format and paths (newest
    /// first, eight at most).
    pub fn register_doc(&mut self, doc_id: &str, path: Option<&str>, name: &str, format: Option<&str>) {
        let i = match self.docs.iter().position(|d| d.doc_id == doc_id) {
            Some(i) => i,
            None => {
                self.docs.push(DocEntry { doc_id: doc_id.into(), known_paths: Vec::new(), last_name: name.into(), format: format.map(Into::into) });
                self.docs.len() - 1
            }
        };
        let d = &mut self.docs[i];
        d.last_name = name.into();
        d.format = format.map(Into::into);
        if let Some(p) = path {
            d.known_paths.retain(|x| x != p);
            d.known_paths.insert(0, p.into());
            d.known_paths.truncate(8);
        }
    }

    /// Grade a card, logging it. True = show it again this session.
    pub fn grade(&mut self, card_id: &str, g: Grade, today: &str, now: &str, rng: f64) -> bool {
        let Some(cur) = self.schedule(card_id).cloned() else { return false };
        let (next, retry) = grade_card(&cur, g, today, now, rng);
        self.log.push(ReviewLogEntry { card_id: card_id.into(), at: now.into(), grade: g, interval_before: cur.interval_days, interval_after: next.interval_days });
        if let Some(s) = self.schedule_mut(card_id) {
            *s = next;
        }
        retry
    }

    /// Suspend, or resume (to review if it has reps, else new; the due date
    /// stays).
    pub fn set_suspended(&mut self, card_id: &str, suspended: bool) {
        let Some(s) = self.schedule_mut(card_id) else { return };
        if suspended {
            s.state = CardState::Suspended;
        } else if s.state == CardState::Suspended {
            s.state = if s.reps > 0.0 { CardState::Review } else { CardState::New };
        }
    }

    /// Delete a card with its schedule, groundings, deck places and log.
    pub fn delete_card(&mut self, card_id: &str) {
        self.cards.retain(|c| c.id != card_id);
        self.schedules.retain(|s| s.card_id != card_id);
        self.anchors.retain(|a| a.card_id != card_id);
        for d in &mut self.decks {
            d.card_ids.retain(|c| c != card_id);
        }
        self.log.retain(|l| l.card_id != card_id);
    }

    pub fn create_deck(&mut self, name: &str, deck_id: &str, now: &str) {
        self.decks.push(CustomDeck { deck_id: deck_id.into(), name: name.into(), card_ids: Vec::new(), created_at: now.into() });
    }

    pub fn rename_deck(&mut self, deck_id: &str, name: &str) {
        if let Some(d) = self.decks.iter_mut().find(|d| d.deck_id == deck_id) {
            d.name = name.into();
        }
    }

    pub fn delete_deck(&mut self, deck_id: &str) {
        self.decks.retain(|d| d.deck_id != deck_id);
    }

    pub fn set_deck_membership(&mut self, deck_id: &str, card_id: &str, member: bool) {
        if let Some(d) = self.decks.iter_mut().find(|d| d.deck_id == deck_id) {
            let has = d.card_ids.iter().any(|c| c == card_id);
            if member && !has {
                d.card_ids.push(card_id.into());
            } else if !member {
                d.card_ids.retain(|c| c != card_id);
            }
        }
    }

    /// Every card for an export file (`exportCards`).
    pub fn export_cards(&self) -> Vec<ExportedCard> {
        self.cards
            .iter()
            .map(|c| ExportedCard {
                ty: c.ty.clone(),
                front: c.front.clone(),
                back: c.back.clone(),
                schedule: self.schedule(&c.id).map(|s| {
                    let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
                    if let Some(o) = v.as_object_mut() {
                        o.remove("cardId");
                    }
                    v
                }),
                anchors: self
                    .anchors
                    .iter()
                    .filter(|a| a.card_id == c.id)
                    .map(|a| serde_json::json!({ "docId": a.doc_id, "anchor": a.anchor }))
                    .collect(),
            })
            .collect()
    }

    /// Add cards from an export (`importCards` with `parseImportedCard`'s
    /// checks): each gets a fresh id, so importing never overwrites.
    /// Returns how many were added.
    pub fn import_json(&mut self, json: &str, today: &str, new_id: &mut dyn FnMut() -> String) -> Result<usize, &'static str> {
        let v: Value = serde_json::from_str(json).map_err(|_| "not JSON")?;
        let raw = v.as_array().or_else(|| v.get("cards").and_then(Value::as_array)).ok_or("not a flashcard export")?;
        let mut added = 0;
        for r in raw {
            let ty = match r.get("type").and_then(Value::as_str) {
                Some("qa") => CardType::Qa,
                Some("cloze") => CardType::Cloze,
                _ => continue,
            };
            let front = r.get("front").and_then(Value::as_str).unwrap_or("");
            if front.is_empty() {
                continue;
            }
            let back = r.get("back").and_then(Value::as_str).unwrap_or("");
            let id = new_id();
            self.cards.push(CardDef { id: id.clone(), ty, front: front.into(), back: back.into() });
            let sched = r.get("schedule").and_then(|s| {
                let state: CardState = serde_json::from_value(s.get("state")?.clone()).ok()?;
                let due_on = s.get("dueOn")?.as_str()?.to_string();
                let num = |k: &str| s.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                Some(ScheduleEntry {
                    card_id: id.clone(),
                    state,
                    due_on,
                    interval_days: num("intervalDays"),
                    reps: num("reps"),
                    lapses: num("lapses"),
                    last_reviewed: s.get("lastReviewed").and_then(Value::as_str).map(Into::into),
                })
            });
            self.schedules.push(sched.unwrap_or_else(|| new_schedule(&id, today)));
            for a in r.get("anchors").and_then(Value::as_array).into_iter().flatten() {
                let Some(doc_id) = a.get("docId").and_then(Value::as_str) else { continue };
                let anchor = a.get("anchor").and_then(|o| {
                    Some(Anchor {
                        quote: o.get("quote")?.as_str()?.into(),
                        prefix: o.get("prefix").and_then(Value::as_str).unwrap_or("").into(),
                        suffix: o.get("suffix").and_then(Value::as_str).unwrap_or("").into(),
                        approx_pos: o.get("approxPos").and_then(Value::as_f64).unwrap_or(0.0),
                    })
                });
                self.anchors.push(CardAnchor { card_id: id.clone(), doc_id: doc_id.into(), anchor });
            }
            added += 1;
        }
        Ok(added)
    }
}

// ---------- the scheduler (`learn-scheduler.ts`) ----------

pub const FIRST_INTERVAL: f64 = 1.0;
pub const GROWTH: f64 = 2.3;
pub const MAX_INTERVAL: f64 = 365.0;
pub const RELEARN_INTERVAL: f64 = 1.0;
const FUZZ: f64 = 0.1;

pub fn new_schedule(card_id: &str, today: &str) -> ScheduleEntry {
    ScheduleEntry { card_id: card_id.into(), state: CardState::New, due_on: today.into(), interval_days: 0.0, reps: 0.0, lapses: 0.0, last_reviewed: None }
}

pub fn is_due(s: &ScheduleEntry, today: &str) -> bool {
    s.state != CardState::Suspended && s.due_on.as_str() <= today
}

/// JS `Math.round` (halves round up).
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn fuzz(interval: f64, rng: f64) -> f64 {
    if interval <= 1.0 {
        return interval;
    }
    (js_round(interval * (1.0 + (rng * 2.0 - 1.0) * FUZZ))).max(1.0)
}

/// `gradeCard`: the next schedule, and whether to retry this session.
/// `rng` in 0..1 spreads due dates (0.5 = no spread).
pub fn grade_card(e: &ScheduleEntry, g: Grade, today: &str, now: &str, rng: f64) -> (ScheduleEntry, bool) {
    match g {
        Grade::Remembered => {
            let relearning = e.state == CardState::Learning && e.lapses > 0.0;
            let interval = if matches!(e.state, CardState::New | CardState::Learning) {
                if relearning { RELEARN_INTERVAL } else { FIRST_INTERVAL }
            } else {
                js_round(e.interval_days * GROWTH).min(MAX_INTERVAL)
            };
            let next = ScheduleEntry {
                state: CardState::Review,
                interval_days: interval,
                reps: e.reps + 1.0,
                due_on: add_days(today, fuzz(interval, rng) as i64),
                last_reviewed: Some(now.into()),
                ..e.clone()
            };
            (next, false)
        }
        Grade::Forgot => (
            ScheduleEntry {
                state: CardState::Learning,
                interval_days: 0.0,
                reps: 0.0,
                lapses: e.lapses + 1.0,
                due_on: add_days(today, 1),
                last_reviewed: Some(now.into()),
                ..e.clone()
            },
            true,
        ),
    }
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `addDays` on a `YYYY-MM-DD` date.
pub fn add_days(date: &str, n: i64) -> String {
    let p: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 {
        return date.into();
    }
    let (y, m, d) = civil_from_days(days_from_civil(p[0], p[1], p[2]) + n);
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------- anchors (`learn-anchor.ts`) ----------

pub const CONTEXT: usize = 60;
const MIN_CONTEXT_FRACTION: f64 = 1.0 / 3.0;
const OBJ: char = '\u{FFFC}';

/// The document as the desktop flattens it: the text of every text node in
/// order (nothing between paragraphs), an object character plus a content
/// fingerprint for each picture, in UTF-16 units, each mapped to the
/// position before it.
pub struct Flat {
    pub text: Vec<u16>,
    pub pos: Vec<Pos>,
}

/// `imageFingerprint`: FNV-1a over the base64 data's length and ends.
fn image_fingerprint(b64: &str, content_type: &str) -> String {
    let u: Vec<u16> = b64.encode_utf16().collect();
    let n = u.len();
    let head = String::from_utf16_lossy(&u[..n.min(200)]);
    let tail = String::from_utf16_lossy(&u[n.saturating_sub(200)..]);
    let sample = format!("{n}|{head}|{tail}|{content_type}");
    let mut h: u32 = 0x811c9dc5;
    for c in sample.encode_utf16() {
        h ^= c as u32;
        h = h.wrapping_mul(0x01000193);
    }
    let mut s = String::new();
    let mut x = h as u64;
    loop {
        s.insert(0, std::char::from_digit((x % 36) as u32, 36).unwrap());
        x /= 36;
        if x == 0 {
            break;
        }
    }
    s
}

pub fn flatten(doc: &Doc) -> Flat {
    use base64::Engine;
    let mut text = Vec::new();
    let mut pos = Vec::new();
    for (i, p) in doc.paras.iter().enumerate() {
        let mut at = 0;
        p.each_run(|r| {
            // Anywhere in a table is the table's own position.
            let here = |k: usize| if p.kind == Kind::Raw { Pos::new(i, 0) } else { Pos::new(i, at + k) };
            if let Some(img) = &r.image {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&img.data);
                let s = format!("{OBJ}{}", image_fingerprint(&b64, &img.content_type));
                for u in s.encode_utf16() {
                    text.push(u);
                    pos.push(here(0));
                }
            } else if r.note.is_none() {
                for (k, c) in r.text.chars().enumerate() {
                    let mut b = [0u16; 2];
                    // A line break is `\n` in the other edition's text.
                    for u in (if c == '\u{2028}' { '\n' } else { c }).encode_utf16(&mut b) {
                        text.push(*u);
                        pos.push(here(k));
                    }
                }
            }
            at += r.text.chars().count();
        });
    }
    Flat { text, pos }
}

/// An anchor's text to match in [`flatten`]'s (one made by an older version may hold
/// the editor's own line break).
fn units(s: &str) -> Vec<u16> {
    s.replace('\u{2028}', "\n").encode_utf16().collect()
}

fn end_pos(flat: &Flat, idx: usize) -> Pos {
    if idx < flat.pos.len() {
        return flat.pos[idx];
    }
    flat.pos.last().map_or(Pos::new(0, 0), |p| Pos::new(p.para, p.offset + 1))
}

/// `buildDescriptor` for `[from, to)`.
pub fn build_anchor(flat: &Flat, from: Pos, to: Pos) -> Anchor {
    let n = flat.text.len();
    let start = flat.pos.iter().position(|p| *p >= from).unwrap_or(n);
    let end = flat.pos.iter().position(|p| *p >= to).unwrap_or(n).max(start);
    let s = |a: usize, b: usize| String::from_utf16_lossy(&flat.text[a..b]);
    Anchor { quote: s(start, end), prefix: s(start.saturating_sub(CONTEXT), start), suffix: s(end, (end + CONTEXT).min(n)), approx_pos: start as f64 }
}

fn find_all(hay: &[u16], needle: &[u16]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    (0..=hay.len() - needle.len()).filter(|&i| hay[i..i + needle.len()] == *needle).collect()
}

fn back_match(a: &[u16], b: &[u16]) -> usize {
    a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count()
}

fn front_match(a: &[u16], b: &[u16]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

/// `resolveDescriptorIn`: the anchored range now, or None when the quote is
/// gone or its surroundings no longer match. The bool = ambiguous.
pub fn resolve(flat: &Flat, d: &Anchor) -> Option<(Pos, Pos, bool)> {
    let q: Vec<u16> = units(&d.quote);
    let hits = find_all(&flat.text, &q);
    if hits.is_empty() {
        return None;
    }
    let prefix: Vec<u16> = units(&d.prefix);
    let suffix: Vec<u16> = units(&d.suffix);
    let n = flat.text.len();
    let mut scored: Vec<(usize, usize, f64)> = hits
        .iter()
        .map(|&i| {
            let before = &flat.text[i.saturating_sub(CONTEXT)..i];
            let after = &flat.text[i + q.len()..(i + q.len() + CONTEXT).min(n)];
            (i, back_match(before, &prefix) + front_match(after, &suffix), (i as f64 - d.approx_pos).abs())
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)));
    let best = scored[0];
    let avail = prefix.len().min(CONTEXT) + suffix.len().min(CONTEXT);
    let need = (avail as f64 * MIN_CONTEXT_FRACTION).ceil() as usize;
    if best.1 < need {
        return None;
    }
    let ambiguous = scored.iter().any(|s| s.0 != best.0 && s.1 == best.1 && s.2 == best.2);
    Some((flat.pos[best.0], end_pos(flat, best.0 + q.len()), ambiguous))
}

/// One turn of a private note (`LocalComment`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalComment {
    pub author: String,
    pub text: String,
    pub at: String,
    /// An AI turn (the card cutter's refinements of the file guidance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<bool>,
}

/// A private note: a comment thread in the local annotation layer, never
/// written into the document (`Note`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub note_id: String,
    pub doc_id: String,
    pub comments: Vec<LocalComment>,
    pub anchor: Option<Anchor>,
    pub created_at: String,
    /// "cutter-section" or "cutter-guidance"; absent for a plain note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl Note {
    pub fn is_guidance(&self) -> bool {
        self.kind.as_deref() == Some("cutter-guidance")
    }
    pub fn is_section(&self) -> bool {
        self.kind.as_deref() == Some("cutter-section")
    }
}

impl LearnStore {
    fn note_value_mut(&mut self, id: &str) -> Option<&mut Value> {
        self.notes.iter_mut().find(|n| n.get("noteId").and_then(Value::as_str) == Some(id))
    }

    pub fn notes_for_doc(&self, doc_id: &str) -> Vec<Note> {
        self.notes.iter().filter_map(|v| serde_json::from_value::<Note>(v.clone()).ok()).filter(|n| n.doc_id == doc_id).collect()
    }

    pub fn note(&self, id: &str) -> Option<Note> {
        self.notes.iter().filter_map(|v| serde_json::from_value::<Note>(v.clone()).ok()).find(|n| n.note_id == id)
    }

    /// The anchored notes whose text ships as context with every cut.
    pub fn cutter_sections(&self, doc_id: &str) -> Vec<Note> {
        self.notes_for_doc(doc_id).into_iter().filter(Note::is_section).collect()
    }

    /// The file's single anchorless guidance note, if made.
    pub fn cutter_guidance(&self, doc_id: &str) -> Option<Note> {
        self.notes_for_doc(doc_id).into_iter().find(Note::is_guidance)
    }

    pub fn add_note(&mut self, n: &Note) {
        if let Ok(v) = serde_json::to_value(n) {
            self.notes.push(v);
        }
    }

    pub fn append_note_comment(&mut self, id: &str, c: &LocalComment) {
        let Ok(cv) = serde_json::to_value(c) else { return };
        if let Some(arr) = self.note_value_mut(id).and_then(|n| n.get_mut("comments")).and_then(Value::as_array_mut) {
            arr.push(cv);
        }
    }

    pub fn edit_note_comment(&mut self, id: &str, index: usize, text: &str) {
        if let Some(c) = self.note_value_mut(id).and_then(|n| n.get_mut("comments")).and_then(Value::as_array_mut).and_then(|a| a.get_mut(index)) {
            c["text"] = Value::String(text.into());
        }
    }

    pub fn remove_note_comment(&mut self, id: &str, index: usize) {
        if let Some(a) = self.note_value_mut(id).and_then(|n| n.get_mut("comments")).and_then(Value::as_array_mut) {
            if index < a.len() {
                a.remove(index);
            }
        }
    }

    pub fn remove_note(&mut self, id: &str) {
        self.notes.retain(|n| n.get("noteId").and_then(Value::as_str) != Some(id));
    }
}

/// An AI explainer thread: a local thread of questions and AI answers
/// anchored to a selection, never written into the document (`AiThread`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiThread {
    pub thread_id: String,
    pub doc_id: String,
    pub comments: Vec<LocalComment>,
    pub anchor: Option<Anchor>,
    pub created_at: String,
}

impl LearnStore {
    fn ai_value_mut(&mut self, id: &str) -> Option<&mut Value> {
        self.ai_threads.iter_mut().find(|n| n.get("threadId").and_then(Value::as_str) == Some(id))
    }

    pub fn ai_threads_for_doc(&self, doc_id: &str) -> Vec<AiThread> {
        self.ai_threads.iter().filter_map(|v| serde_json::from_value::<AiThread>(v.clone()).ok()).filter(|n| n.doc_id == doc_id).collect()
    }

    pub fn ai_thread(&self, id: &str) -> Option<AiThread> {
        self.ai_threads.iter().filter_map(|v| serde_json::from_value::<AiThread>(v.clone()).ok()).find(|n| n.thread_id == id)
    }

    pub fn add_ai_thread(&mut self, t: &AiThread) {
        if let Ok(v) = serde_json::to_value(t) {
            self.ai_threads.push(v);
        }
    }

    pub fn append_ai_comment(&mut self, id: &str, c: &LocalComment) {
        let Ok(cv) = serde_json::to_value(c) else { return };
        if let Some(arr) = self.ai_value_mut(id).and_then(|n| n.get_mut("comments")).and_then(Value::as_array_mut) {
            arr.push(cv);
        }
    }

    pub fn remove_ai_thread(&mut self, id: &str) {
        self.ai_threads.retain(|n| n.get("threadId").and_then(Value::as_str) != Some(id));
    }
}

#[cfg(test)]
mod note_tests {
    use super::*;

    fn note(id: &str, kind: Option<&str>) -> Note {
        Note { note_id: id.into(), doc_id: "d".into(), comments: vec![], anchor: None, created_at: "t".into(), kind: kind.map(Into::into) }
    }

    #[test]
    fn notes_keep_what_the_desktop_wrote_and_edit_in_place() {
        let json = r#"{"version":1,"notes":[{"noteId":"a","docId":"d","comments":[{"author":"Me","text":"hi","at":"t"}],"anchor":null,"createdAt":"t","future":7}]}"#;
        let mut s = LearnStore::from_json(json).unwrap();
        assert_eq!(s.notes_for_doc("d").len(), 1);
        assert!(s.notes_for_doc("other").is_empty());
        s.append_note_comment("a", &LocalComment { author: "Me".into(), text: "again".into(), at: "t2".into(), ai: None });
        s.edit_note_comment("a", 0, "hello");
        s.add_note(&note("g", Some("cutter-guidance")));
        s.add_note(&note("c", Some("cutter-section")));
        assert_eq!(s.note("a").unwrap().comments.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["hello", "again"]);
        assert_eq!(s.cutter_guidance("d").unwrap().note_id, "g");
        assert_eq!(s.cutter_sections("d").len(), 1);
        s.remove_note_comment("a", 1);
        s.remove_note("c");
        assert!(s.cutter_sections("d").is_empty());
        // Fields this version doesn't know survive a save.
        assert!(s.to_json().contains("\"future\":7"));
    }

    #[test]
    fn ai_threads_keep_unknown_fields_and_take_turns() {
        let json = r#"{"version":1,"aiThreads":[{"threadId":"t","docId":"d","comments":[],"anchor":null,"createdAt":"x","future":1}]}"#;
        let mut s = LearnStore::from_json(json).unwrap();
        assert_eq!(s.ai_threads_for_doc("d").len(), 1);
        s.append_ai_comment("t", &LocalComment { author: "Me".into(), text: "why?".into(), at: "a".into(), ai: Some(false) });
        s.append_ai_comment("t", &LocalComment { author: "AI".into(), text: "because".into(), at: "b".into(), ai: Some(true) });
        assert_eq!(s.ai_thread("t").unwrap().comments.len(), 2);
        s.add_ai_thread(&AiThread { thread_id: "u".into(), doc_id: "e".into(), comments: vec![], anchor: None, created_at: "x".into() });
        s.remove_ai_thread("t");
        assert!(s.ai_threads_for_doc("d").is_empty() && s.ai_thread("u").is_some());
        s.append_ai_comment("u", &LocalComment { author: "Me".into(), text: "q".into(), at: "a".into(), ai: Some(false) });
        assert!(s.to_json().contains("\"threadId\":\"u\""));
    }

    #[test]
    fn baking_notes_makes_comment_threads_on_the_copy() {
        let mut d = Doc::new(vec![crate::model::Para::text_para(Kind::Normal, "alpha beta gamma delta")]);
        let flat = flatten(&d);
        let anchor = build_anchor(&flat, Pos::new(0, 6), Pos::new(0, 10));
        let mut n = note("n", None);
        n.anchor = Some(anchor);
        n.comments = vec![
            LocalComment { author: "Pat Lee".into(), text: "why".into(), at: "2026-01-01T00:00:00.000Z".into(), ai: None },
            LocalComment { author: "Pat Lee".into(), text: "because".into(), at: "2026-01-02T00:00:00.000Z".into(), ai: None },
        ];
        let gone = Note { note_id: "x".into(), anchor: Some(Anchor { quote: "zzz".into(), prefix: String::new(), suffix: String::new(), approx_pos: 0.0 }), ..n.clone() };
        let bare = note("b", None); // no anchor, no comments
        assert_eq!(bake_threads(&mut d, [&n, &gone, &bare].map(|n| (&n.anchor, &n.comments[..]))), 1);
        assert_eq!(d.threads.len(), 1);
        let t = &d.threads[0];
        assert_eq!((t.comments.len(), t.comments[0].initials.as_str(), t.comments[1].parent_id.as_deref()), (2, "PL", Some(t.id.as_str())));
        assert!(d.paras[0].runs.iter().any(|r| r.text == "beta" && r.marks.comments == vec![t.id.clone()]));

        // An AI thread over the same words: its own thread, its answers marked AI.
        let first = t.id.clone();
        let ai = AiThread {
            thread_id: "a".into(),
            doc_id: "d".into(),
            comments: vec![
                LocalComment { author: "Pat".into(), text: "what is beta?".into(), at: "2026-01-03T00:00:00.000Z".into(), ai: None },
                LocalComment { author: "Claude".into(), text: "the second letter".into(), at: "2026-01-03T00:00:01.000Z".into(), ai: Some(true) },
            ],
            anchor: n.anchor.clone(),
            created_at: "x".into(),
        };
        assert_eq!(bake_threads(&mut d, [(&ai.anchor, &ai.comments[..])]), 1);
        let t = &d.threads[1];
        assert_ne!(t.id, first);
        assert_eq!(t.comments.iter().map(|c| (c.kind.as_str(), c.initials.as_str())).collect::<Vec<_>>(), [("human", "PA"), ("ai", "CL")]);
        let ids: std::collections::BTreeSet<_> = d.threads.iter().flat_map(|t| t.comments.iter().map(|c| c.id.clone())).collect();
        assert_eq!(ids.len(), 4, "no two comments share an id");
    }
}

/// The text an anchor covers now, or the quote it was made with when edits
/// have broken the anchor (stale context beats none).
pub fn anchored_text(flat: &Flat, d: &Anchor) -> String {
    let n = flat.text.len();
    let live = resolve(flat, d).map(|(from, to, _)| {
        let start = flat.pos.iter().position(|p| *p >= from);
        let end = flat.pos.iter().position(|p| *p >= to).unwrap_or(n);
        start.map(|s| String::from_utf16_lossy(&flat.text[s..end.max(s)])).unwrap_or_default()
    });
    match live {
        Some(t) if !t.is_empty() => t,
        _ => d.quote.clone(),
    }
}

/// `initialsForName`: first and last name's letters, or a single name's
/// first two.
fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts[..] {
        [] => String::new(),
        [one] => one.chars().take(2).collect::<String>().to_uppercase(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect::<String>().to_uppercase(),
    }
}

/// Opt-in on a Custom Save: each anchored private thread (a note, or an AI
/// thread) becomes a real comment thread on a copy of the document
/// (`bakePrivateThreadsIntoDoc`). One whose text isn't in the copy any more is
/// left out. Returns how many were baked.
pub fn bake_threads<'a>(doc: &mut Doc, threads: impl IntoIterator<Item = (&'a Option<Anchor>, &'a [LocalComment])>) -> usize {
    let mut n = 0;
    for (anchor, turns) in threads {
        let Some(anchor) = anchor else { continue };
        if turns.is_empty() {
            continue;
        }
        let flat = flatten(doc);
        let Some((from, to, _)) = resolve(&flat, anchor) else { continue };
        let root = doc.next_comment_id();
        let mut comments = Vec::new();
        for (i, c) in turns.iter().enumerate() {
            let author = if c.author.is_empty() { "You".to_string() } else { c.author.clone() };
            let initials = initials(&c.author);
            comments.push(crate::model::Comment {
                id: (root.parse::<u64>().unwrap_or(1) + i as u64).to_string(),
                author,
                initials,
                date: c.at.clone(),
                text: c.text.clone(),
                kind: if c.ai == Some(true) { "ai".into() } else { "human".into() },
                parent_id: if i == 0 { None } else { Some(root.clone()) },
                resolved: false,
            });
        }
        let tid = root.clone();
        doc.apply_marks(from, to, |m| {
            if !m.comments.contains(&tid) {
                m.comments.push(tid.clone());
                m.comments.sort();
            }
        });
        doc.threads.push(crate::model::Thread { id: root, comments });
        n += 1;
    }
    n
}

/// A cloze sentence as pieces: (text, is a deletion).
pub fn cloze_pieces(s: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find("{{") {
        let Some(b) = rest[a + 2..].find("}}").filter(|&b| b > 0) else { break };
        if a > 0 {
            out.push((rest[..a].to_string(), false));
        }
        out.push((rest[a + 2..a + 2 + b].to_string(), true));
        rest = &rest[a + 2 + b + 2..];
    }
    if !rest.is_empty() {
        out.push((rest.to_string(), false));
    }
    out
}

/// A cloze card needs at least one `{{deletion}}`.
pub fn has_cloze(s: &str) -> bool {
    cloze_pieces(s).iter().any(|(_, d)| *d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Para;

    #[test]
    fn schedule_ladder() {
        let s = new_schedule("c", "2026-12-31");
        let (s, retry) = grade_card(&s, Grade::Remembered, "2026-12-31", "t", 0.5);
        assert!(!retry);
        assert_eq!((s.state, s.interval_days, s.due_on.as_str()), (CardState::Review, 1.0, "2027-01-01"));
        let (s2, _) = grade_card(&s, Grade::Remembered, "2027-01-01", "t", 0.5);
        assert_eq!((s2.interval_days, s2.due_on.as_str()), (2.0, "2027-01-03"));
        let (s3, retry) = grade_card(&s2, Grade::Forgot, "2027-01-03", "t", 0.5);
        assert!(retry);
        assert_eq!((s3.state, s3.lapses, s3.due_on.as_str()), (CardState::Learning, 1.0, "2027-01-04"));
        assert_eq!(add_days("2028-02-28", 1), "2028-02-29");
        assert_eq!(add_days("2026-03-01", -1), "2026-02-28");
    }

    #[test]
    fn queue_and_store_round_trip() {
        let mut st = LearnStore::default();
        st.upsert_card(CardDef { id: "a".into(), ty: CardType::Qa, front: "Q".into(), back: "A".into() }, "2026-12-01");
        st.upsert_card(CardDef { id: "b".into(), ty: CardType::Cloze, front: "x {{y}}".into(), back: String::new() }, "2026-12-02");
        assert_eq!(st.queue(&Scope::All, "2026-12-01"), vec!["a"]);
        st.grade("a", Grade::Remembered, "2026-12-02", "t", 0.5);
        assert_eq!(st.queue(&Scope::All, "2026-12-02"), vec!["b"]);
        assert_eq!(st.queue(&Scope::All, "2026-12-03"), vec!["b", "a"], "new before review");
        // Unknown parts survive.
        let json = r#"{"version":1,"cards":[],"schedules":[],"anchors":[],"aiThreads":[{"threadId":"t"}],"notes":[{"noteId":"n"}],"log":[],"decks":[],"docs":[],"future":3}"#;
        let s = LearnStore::from_json(json).unwrap();
        let back: Value = serde_json::from_str(&s.to_json()).unwrap();
        assert_eq!(back["aiThreads"][0]["threadId"], "t");
        assert_eq!(back["future"], 3);
        assert_eq!(cloze_pieces("a {{b}} c"), vec![("a ".into(), false), ("b".into(), true), (" c".into(), false)]);
    }

    #[test]
    fn anchors_resolve_after_edits() {
        let mut doc = Doc::new(vec![Para::text_para(Kind::Tag, "Warming is bad"), Para::text_para(Kind::Normal, "Emissions cause warming and warming causes war.")]);
        let f = flatten(&doc);
        let a = build_anchor(&f, Pos::new(1, 28), Pos::new(1, 35));
        assert_eq!(a.quote, "warming");
        assert_eq!(resolve(&f, &a).map(|r| (r.0, r.1)), Some((Pos::new(1, 28), Pos::new(1, 35))));
        // Text inserted before: still found by context.
        doc.paras.insert(0, Para::text_para(Kind::Block, "New block"));
        let f = flatten(&doc);
        assert_eq!(resolve(&f, &a).map(|r| (r.0, r.1)), Some((Pos::new(2, 28), Pos::new(2, 35))));
        // Its surroundings gone: unanchored rather than grounded elsewhere.
        let other = Doc::new(vec![Para::text_para(Kind::Normal, "Something entirely different about warming policy in general terms here.")]);
        assert!(resolve(&flatten(&other), &a).is_none());
    }

    #[test]
    fn decks_are_scopes_with_their_own_counts_and_survive_the_store() {
        let mut st = LearnStore::default();
        for (id, front) in [("a", "A"), ("b", "B"), ("c", "C")] {
            st.upsert_card(CardDef { id: id.into(), ty: CardType::Qa, front: front.into(), back: String::new() }, "2026-12-01");
        }
        st.create_deck("Impacts", "d1", "2026-12-01");
        st.set_deck_membership("d1", "a", true);
        st.set_deck_membership("d1", "b", true);
        // Adding twice, and to a deck that isn't there, changes nothing.
        st.set_deck_membership("d1", "a", true);
        st.set_deck_membership("nope", "c", true);
        assert_eq!(st.total_count(&Scope::Deck("d1".into())), 2);
        assert_eq!(st.total_count(&Scope::Deck("nope".into())), 0);
        assert_eq!(st.due_count(&Scope::Deck("d1".into()), "2026-12-01"), 2);
        assert_eq!(st.queue(&Scope::Deck("d1".into()), "2026-12-01").len(), 2);
        st.set_deck_membership("d1", "b", false);
        assert_eq!(st.total_count(&Scope::Deck("d1".into())), 1);
        st.rename_deck("d1", "Impact cards");
        // A deleted card leaves its decks; a deleted deck leaves the cards.
        st.set_deck_membership("d1", "b", true);
        st.delete_card("b");
        assert_eq!(st.total_count(&Scope::Deck("d1".into())), 1);
        let back = LearnStore::from_json(&st.to_json()).unwrap();
        assert_eq!(back.decks.len(), 1);
        assert_eq!((back.decks[0].name.as_str(), back.decks[0].card_ids.as_slice()), ("Impact cards", ["a".to_string()].as_slice()));
        st.delete_deck("d1");
        assert!(st.decks.is_empty());
        assert_eq!(st.total_count(&Scope::All), 2);
    }

    #[test]
    fn the_breakdown_lists_files_and_decks_with_something_due_most_first() {
        let mut st = LearnStore::default();
        for id in ["a", "b", "c", "d", "e"] {
            st.upsert_card(CardDef { id: id.into(), ty: CardType::Qa, front: id.into(), back: String::new() }, "2026-12-01");
        }
        st.register_doc("doc-1", Some("/x/Case.docx"), "Case.docx", Some("docx"));
        st.register_doc("doc-2", Some("/x/Neg.cmir"), "Neg.cmir", Some("cmir"));
        st.register_doc("doc-3", Some("/x/Empty.docx"), "Empty.docx", Some("docx"));
        let anchor = || Some(Anchor { quote: "q".into(), prefix: String::new(), suffix: String::new(), approx_pos: 0.0 });
        st.set_anchor("a", "doc-1", anchor());
        st.set_anchor("b", "doc-2", anchor());
        st.set_anchor("c", "doc-2", anchor());
        st.set_anchor("d", "doc-3", anchor());
        st.create_deck("Fast", "dk", "2026-12-01");
        for id in ["a", "b", "c"] {
            st.set_deck_membership("dk", id, true);
        }
        st.create_deck("Later", "dl", "2026-12-01");
        st.set_deck_membership("dl", "e", true);
        // Everything is new, so due today: doc-3's lone card too.
        let today = "2026-12-01";
        let rows = st.review_breakdown(today);
        let got: Vec<(&str, usize)> = rows.iter().map(|r| (r.label.as_str(), r.due)).collect();
        // Most due first; ties keep files before decks in store order.
        assert_eq!(got, vec![("Fast", 3), ("Neg.cmir", 2), ("Case.docx", 1), ("Empty.docx", 1), ("Later", 1)]);
        assert_eq!(rows[0].scope, Scope::Deck("dk".into()));
        assert_eq!(rows[1].scope, Scope::File("doc-2".into()));
        // A scope with nothing due is left out: grade the doc-3 card away.
        st.grade("d", Grade::Remembered, today, "t", 0.5);
        assert!(!st.review_breakdown(today).iter().any(|r| r.label == "Empty.docx"));
        assert!(LearnStore::default().review_breakdown(today).is_empty());
    }

    #[test]
    fn names_lose_a_known_extension_only() {
        assert_eq!(strip_known_ext("Case.docx"), "Case");
        assert_eq!(strip_known_ext("Neg.CMIR"), "Neg");
        assert_eq!(strip_known_ext("notes.txt"), "notes.txt");
        assert_eq!(strip_known_ext("a.docx.bak"), "a.docx.bak");
        assert_eq!(strip_known_ext("Untitled"), "Untitled");
        assert_eq!(strip_known_ext(".docx"), "");
    }
}
