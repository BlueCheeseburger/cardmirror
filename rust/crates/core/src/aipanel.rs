//! What the AI panels send and read back (`card-analysis.ts`, `crossex.ts`,
//! `credibility.ts`, `card-deep-dive.ts`, `ai-panel-store.ts`): per-card facts,
//! the Cross-Ex prompts and parsers, Card Credibility's batching and scoring,
//! and the deeper-analysis conversation. No network: the app makes the calls.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::edit::Pos;
use crate::llm::{parse_json_list, parse_json_loose, Message};
use crate::model::{Doc, Kind};

// ------------------------------------------------------------------ cards

#[derive(Clone, Debug, PartialEq)]
pub struct CardInfo {
    /// The tag's paragraph.
    pub para: usize,
    /// The tag's heading id (scroll target), if it has one.
    pub id: Option<String>,
    pub tag: String,
    /// The cite paragraphs, else the first ~80 words of the body.
    pub cite: String,
    pub body_words: usize,
    pub highlighted_words: usize,
    /// What is read aloud: separate highlighted stretches joined with " … ".
    pub highlight_text: String,
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Every card (a tag and what follows it), in order. Analytics aren't cards.
pub fn collect_card_info(doc: &Doc) -> Vec<CardInfo> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        if p.kind != Kind::Tag {
            i += 1;
            continue;
        }
        let range = doc.card_range(i);
        let mut cite_parts: Vec<String> = Vec::new();
        let (mut body_words, mut hl_words) = (0, 0);
        let mut hl_parts: Vec<String> = Vec::new();
        let mut first_body: Option<String> = None;
        for q in &doc.paras[range.start + 1..range.end] {
            if q.kind != Kind::Normal {
                continue;
            }
            if q.has_cite() {
                cite_parts.push(q.text().trim().to_string());
                continue;
            }
            first_body.get_or_insert_with(|| q.text().trim().to_string());
            // Consecutive highlighted runs are one stretch; an unhighlighted gap ends it.
            let mut hl = String::new();
            let mut flush = |hl: &mut String| {
                if !hl.trim().is_empty() {
                    hl_words += words(hl);
                    hl_parts.push(hl.trim().to_string());
                }
                hl.clear();
            };
            for r in &q.runs {
                if r.is_atom() {
                    continue;
                }
                if r.marks.is_highlighted() {
                    hl.push_str(&r.text);
                } else {
                    flush(&mut hl);
                }
            }
            flush(&mut hl);
            body_words += words(&q.text());
        }
        let mut cite = cite_parts.join(" ").trim().to_string();
        if cite.is_empty() {
            if let Some(b) = first_body {
                cite = b.split_whitespace().take(80).collect::<Vec<_>>().join(" ");
            }
        }
        out.push(CardInfo { para: i, id: p.id.clone().filter(|s| !s.is_empty()), tag: p.text().trim().to_string(), cite, body_words, highlighted_words: hl_words, highlight_text: hl_parts.join(" \u{2026} ") });
        i = range.end;
    }
    out
}

/// How a card is named in an AI scope: its heading id, else its tag text.
pub fn card_scope_key(c: &CardInfo) -> String {
    c.id.clone().unwrap_or_else(|| format!("tag:{}", c.tag))
}

/// Cheap stable fingerprint of the card tags and count (djb2).
pub fn card_fingerprint(cards: &[CardInfo]) -> String {
    let mut h: i32 = 5381;
    for c in cards {
        for u in c.tag.encode_utf16().chain(std::iter::once(1u16)) {
            h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(u as i32);
        }
    }
    format!("{}:{}", cards.len(), radix36(h as u32))
}

fn radix36(mut n: u32) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut d = Vec::new();
    while n > 0 {
        d.push(std::char::from_digit(n % 36, 36).unwrap());
        n /= 36;
    }
    d.iter().rev().collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum CrossExItem {
    Heading(&'static str, String),
    Analytic(String),
    Text(String),
    Card(CardInfo),
}

/// Everything a question could be about, in document order. With `only`
/// (a scope), just those cards.
pub fn collect_crossex_items(doc: &Doc, only: Option<&BTreeSet<String>>) -> Vec<CrossExItem> {
    let cards: HashMap<usize, CardInfo> = collect_card_info(doc).into_iter().map(|c| (c.para, c)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        match p.kind {
            Kind::Tag => {
                let r = doc.card_range(i);
                if let Some(c) = cards.get(&i) {
                    if only.map_or(true, |s| s.contains(&card_scope_key(c))) {
                        out.push(CrossExItem::Card(c.clone()));
                    }
                }
                i = r.end;
                continue;
            }
            _ if only.is_some() => {}
            Kind::Pocket | Kind::Hat | Kind::Block => {
                let t = p.text().trim().to_string();
                if !t.is_empty() {
                    let label = match p.kind {
                        Kind::Pocket => "POCKET",
                        Kind::Hat => "HAT",
                        _ => "BLOCK",
                    };
                    out.push(CrossExItem::Heading(label, t));
                }
            }
            Kind::Analytic => {
                let r = doc.card_range(i);
                let lines: Vec<String> = doc.paras[r.clone()].iter().filter(|q| q.kind != Kind::Raw).map(|q| q.text().trim().to_string()).filter(|t| !t.is_empty()).collect();
                if !lines.is_empty() {
                    out.push(CrossExItem::Analytic(lines.join("\n")));
                }
                i = r.end;
                continue;
            }
            Kind::Normal | Kind::Undertag => {
                let t = p.text().trim().to_string();
                if !t.is_empty() {
                    out.push(CrossExItem::Text(t));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The card as plain text, highlighted (read-aloud) runs in [[double brackets]].
pub fn card_text(doc: &Doc, tag_para: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for q in &doc.paras[doc.card_range(tag_para)] {
        match q.kind {
            Kind::Tag => lines.push(format!("TAG: {}", q.text().trim())),
            Kind::Undertag => lines.push(format!("UNDERTAG: {}", q.text().trim())),
            Kind::Normal if q.has_cite() => lines.push(format!("CITE: {}", q.text().trim())),
            Kind::Normal => {
                let (mut out, mut open) = (String::new(), false);
                for r in q.runs.iter().filter(|r| !r.is_atom()) {
                    let hl = r.marks.is_highlighted();
                    if hl && !open {
                        out.push_str("[[");
                    }
                    if !hl && open {
                        out.push_str("]]");
                    }
                    open = hl;
                    out.push_str(&r.text);
                }
                if open {
                    out.push_str("]]");
                }
                if !out.trim().is_empty() {
                    lines.push(out.trim().to_string());
                }
            }
            _ => {}
        }
    }
    let text = lines.join("\n");
    if text.chars().count() > CARD_TEXT_CAP {
        format!("{}\n[card text cut off]", text.chars().take(CARD_TEXT_CAP).collect::<String>())
    } else {
        text
    }
}

/// The tag paragraph's position for a card named by `key`.
pub fn find_card(doc: &Doc, key: &str) -> Option<Pos> {
    collect_card_info(doc).into_iter().find(|c| card_scope_key(c) == key || c.tag == key).map(|c| Pos::new(c.para, 0))
}

// --------------------------------------------------------------- cross-ex

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Aff,
    Neg,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CrossExQuestion {
    pub id: String,
    pub side: Option<Side>,
    pub question: String,
    pub card: Option<usize>,
    pub card_tag: Option<String>,
    pub card_label: Option<String>,
    pub answer: String,
    pub press: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TrapQuestion {
    pub setup: String,
    pub wrong_answer: String,
    pub gotcha: String,
    pub ideal: String,
    pub lesson: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapVerdict {
    Avoided,
    Fell,
    Partial,
}

pub const HIGHLIGHT_CAP: usize = 40_000;
pub const CITE_CAP: usize = 1_000;
pub const SHORT_DOC_WORDS: usize = 400;
pub const PRESS_CAP: usize = 300;
pub const CARD_TEXT_CAP: usize = 12_000;

pub const EMPHASIS_RULE: &str = "Formatting: you may use **bold** and *italic* inside the text strings for emphasis, sparingly. No other formatting: no headings, lists, links, code or other Markdown.";

pub fn crossex_system_prompt() -> String {
    format!(
        "You are a cross-examination coach for competitive debate. You write the questions an \
OPPONENT would ask the debater about the cards in their file, and the answer that opponent \
would likely get.\n\n\
Rules:\n\
- The file is given in order. POCKET, HAT and BLOCK lines are its headings: they show which \
argument everything under them belongs to. [Analytic] and [Text] entries are arguments the \
debater wrote or will say themselves (analytics, overviews, framing). Each [Card] has its tag, \
its full cite and, when present, its HIGHLIGHTED text, which is what is read aloud. You are not \
given the unhighlighted card text.\n\
- Questions can target any of it: headings, tags, analytics, written arguments and highlighted \
card text. Set \"card\" only when a question is about a specific [Card].\n\
- Each question is 1-3 sentences, direct and pointed. No \"can you explain...\" filler.\n\
- Expose missing warrants, weak internal links, unqualified authors, in-card contradictions, \
non-unique impacts and overclaims.\n\
- When a question targets a card, name it by author and year (e.g. \"Your Brady 25 evidence...\") \
and set \"card\" to that card's number.\n\
- \"answer\": what the debater would likely say, written in their voice, 2-3 sentences, no coaching.\n\
- \"press\": ONE sentence addressed to the questioner, starting with a verb (\"Push on...\", \
\"Make them defend...\"), naming the best follow-up after that answer. At most {PRESS_CAP} \
characters. Omit it if there is genuinely no good follow-up.\n\
- {EMPHASIS_RULE}\n\n\
Decide whether the file is Aff, Neg or both from speech labels (1AC/2AC/1AR/2AR are Aff; \
1NC/2NC/1NR/2NR are Neg), argument type (plan, advantages and solvency are Aff; DAs, CPs, Ks, \
T and AT:/A2: blocks are Neg) and tag, pocket and file names. If it is one-sided or unclear, \
use side \"none\" for every question.\n\n\
Write 3 to 6 questions in total, split across the sides you find in proportion to how much \
highlighted content each side has (a thin side gets fewer questions, possibly none).\n\n\
Reply with JSON only, no prose:\n\
{{\"questions\":[{{\"side\":\"aff\"|\"neg\"|\"none\",\"card\":<number or null>,\"question\":\"...\",\
\"answer\":\"...\",\"press\":\"...\"}}]}}"
    )
}

pub fn more_like_this_system_prompt() -> String {
    let full = crossex_system_prompt();
    let head = full.split("Decide whether").next().unwrap_or("");
    format!(
        "{head}You are given one seed question. Write exactly THREE new questions on the same line of \
attack with fresh angles. Never repeat or paraphrase the seed.\n\n\
Reply with JSON only, no prose:\n\
{{\"questions\":[{{\"card\":<number or null>,\"question\":\"...\",\"answer\":\"...\",\"press\":\"...\"}}]}}"
    )
}

pub fn trap_system_prompt() -> String {
    format!(
        "You are a cross-examination coach. Write EXACTLY THREE trap questions an opponent could ask \
about the debater's cards. A trap is a setup question that looks innocent, where a careless \
answer walks the debater into a devastating follow-up.\n\n\
Traps may probe logic, warrants and internal links. They must NOT ask the debater to quote or \
recall card wording: the debater cannot see the card during the drill.\n\
Good: \"Does your card say X is already happening or just that it might happen?\"\n\
Bad: \"What specific evidence in that card supports that claim?\"\n\n\
{EMPHASIS_RULE}\n\n\
Reply with JSON only:\n\
{{\"traps\":[{{\"setup\":\"the setup question\",\"wrongAnswer\":\"the tempting wrong answer\",\
\"gotcha\":\"the devastating follow-up\",\"ideal\":\"the ideal answer\",\"lesson\":\"one-sentence lesson\"}}]}}"
    )
}

pub fn grade_system_prompt() -> String {
    format!(
        "You grade a debater's answer to a cross-examination trap. Verdicts: \"avoided\" (they sidestepped \
the trap; name exactly how), \"fell\" (they walked into it; spring the gotcha, say what went \
wrong and give the fix), \"partial\" (mostly safe but left an opening). Give the verdict and 2-3 \
sentences of feedback. {EMPHASIS_RULE}\n\
Reply with JSON only: {{\"verdict\":\"avoided\"|\"fell\"|\"partial\",\"feedback\":\"...\"}}"
    )
}

pub struct CrossExInput {
    pub text: String,
    /// Cards in the prompt, as the model numbers them ([Card n]).
    pub cards: Vec<CardInfo>,
    pub chars: usize,
    pub total_words: usize,
    pub over_cap: bool,
}

/// The model input from the whole document (or a scope), in order. Unhighlighted
/// card text is never sent. `trim` cuts the text to the cap.
pub fn build_crossex_input(doc: &Doc, trim: bool, only: Option<&BTreeSet<String>>) -> CrossExInput {
    let mut lines: Vec<String> = Vec::new();
    let mut kept: Vec<CardInfo> = Vec::new();
    let mut total_words = 0;
    for it in collect_crossex_items(doc, only) {
        match it {
            CrossExItem::Heading(label, t) => {
                total_words += words(&t);
                lines.push(format!("{label}: {t}"));
            }
            CrossExItem::Analytic(t) => {
                total_words += words(&t);
                lines.push(format!("[Analytic]\n{t}\n"));
            }
            CrossExItem::Text(t) => {
                total_words += words(&t);
                lines.push(format!("[Text]\n{t}\n"));
            }
            CrossExItem::Card(c) => {
                let n = kept.len();
                total_words += words(&c.tag) + c.body_words;
                let cite: String = c.cite.chars().take(CITE_CAP).collect();
                let hl = if c.highlight_text.trim().is_empty() { String::new() } else { format!("HIGHLIGHTED: {}\n", c.highlight_text) };
                lines.push(format!("[Card {n}]\nTAG: {}\nCITE: {cite}\n{hl}", c.tag));
                kept.push(c);
            }
        }
    }
    let mut text = lines.join("\n");
    let chars = text.chars().count();
    let over_cap = chars > HIGHLIGHT_CAP;
    if trim && over_cap {
        text = text.chars().take(HIGHLIGHT_CAP).collect();
    }
    CrossExInput { text, cards: kept, chars, total_words, over_cap }
}

/// The amber notice for a document too short to give good questions.
pub fn short_doc_notice(input: &CrossExInput, scoped: bool) -> Option<String> {
    if input.total_words >= SHORT_DOC_WORDS {
        return None;
    }
    let pages = ((input.total_words as f64 / 500.0).round() as usize).max(1);
    Some(if scoped {
        format!("This selection is short (about {} words): expect few or shallow questions.", input.total_words)
    } else {
        format!("This document is short (about {} words, roughly {pages} page{}): expect few or shallow questions.", input.total_words, if pages == 1 { "" } else { "s" })
    })
}

fn s(v: &Value) -> String {
    v.as_str().map(|x| x.trim().to_string()).unwrap_or_default()
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("q{}{}", radix36((ms & 0xFFFF_FFFF) as u32), radix36(SEQ.fetch_add(1, Ordering::Relaxed) as u32))
}

/// `forced`: Some(side) pins every question's side (a "3 more like this"
/// keeps the seed's); None reads it from the reply.
pub fn parse_questions(text: &str, card_count: usize, forced: Option<Option<Side>>) -> Vec<CrossExQuestion> {
    let mut out = Vec::new();
    for raw in parse_json_list(text, "questions") {
        let Some(r) = raw.as_object() else { continue };
        let question = r.get("question").map(s).unwrap_or_default();
        if question.is_empty() {
            continue;
        }
        let side = match forced {
            Some(f) => f,
            None => match r.get("side").map(s).unwrap_or_default().to_lowercase().as_str() {
                "aff" => Some(Side::Aff),
                "neg" => Some(Side::Neg),
                _ => None,
            },
        };
        let card = r.get("card").and_then(|c| c.as_f64()).map(|n| n.trunc() as i64).filter(|&n| n >= 0 && (n as usize) < card_count).map(|n| n as usize);
        let mut press = r.get("press").map(s).unwrap_or_default();
        if press.chars().count() > PRESS_CAP {
            press = press.chars().take(PRESS_CAP - 1).collect::<String>().trim_end().to_string() + "\u{2026}";
        }
        out.push(CrossExQuestion { id: new_id(), side, question, card, answer: r.get("answer").map(s).unwrap_or_default(), press: (!press.is_empty()).then_some(press), ..Default::default() });
    }
    out
}

/// Aff/Neg headers only when the questions really split both ways.
pub fn has_side_split(qs: &[CrossExQuestion]) -> bool {
    qs.iter().any(|q| q.side == Some(Side::Aff)) && qs.iter().any(|q| q.side == Some(Side::Neg))
}

pub fn parse_traps(text: &str) -> Vec<TrapQuestion> {
    let mut out = Vec::new();
    for raw in parse_json_list(text, "traps") {
        let Some(r) = raw.as_object() else { continue };
        let g = |k: &str| r.get(k).map(s).unwrap_or_default();
        let t = TrapQuestion { setup: g("setup"), wrong_answer: g("wrongAnswer"), gotcha: g("gotcha"), ideal: g("ideal"), lesson: g("lesson") };
        if !t.setup.is_empty() && !t.ideal.is_empty() {
            out.push(t);
        }
    }
    out.truncate(3);
    out
}

pub fn parse_grade(text: &str) -> Option<(TrapVerdict, String)> {
    let j = parse_json_loose(text)?;
    let o = j.as_object()?;
    let v = o.get("verdict").map(s).unwrap_or_default().to_lowercase();
    let verdict = match v.as_str() {
        "avoided" => TrapVerdict::Avoided,
        "fell" => TrapVerdict::Fell,
        x if x.starts_with("partial") => TrapVerdict::Partial,
        _ => return None,
    };
    let feedback = o.get("feedback").map(s).unwrap_or_default();
    (!feedback.is_empty()).then_some((verdict, feedback))
}

/// Fill each question's card tag and label from the card number the model gave.
pub fn attach_cards(mut qs: Vec<CrossExQuestion>, cards: &[CardInfo]) -> Vec<CrossExQuestion> {
    for q in &mut qs {
        if let Some(c) = q.card.and_then(|i| cards.get(i)) {
            q.card_tag = Some(c.tag.clone());
            let label = if c.cite.is_empty() { &c.tag } else { &c.cite };
            q.card_label = Some(label.chars().take(48).collect::<String>().trim().to_string());
        }
    }
    qs
}

pub fn more_like_this_message(input: &CrossExInput, seed: &CrossExQuestion) -> String {
    format!("{}\n\nSEED QUESTION: {}\n(Seed answer: {})", input.text, seed.question, seed.answer)
}

pub fn traps_message(input: &CrossExInput, questions: &[CrossExQuestion]) -> String {
    let asked: Vec<String> = questions.iter().map(|q| format!("- {}", q.question)).collect();
    format!("{}\n\nQUESTIONS ALREADY GENERATED (build the traps around the same cards):\n{}", input.text, asked.join("\n"))
}

pub fn grade_message(trap: &TrapQuestion, answer: &str) -> String {
    format!("SETUP QUESTION: {}\nTEMPTING WRONG ANSWER: {}\nGOTCHA FOLLOW-UP: {}\nIDEAL ANSWER: {}\n\nDEBATER'S ANSWER: {answer}", trap.setup, trap.wrong_answer, trap.gotcha, trap.ideal)
}

// ------------------------------------------------------------ credibility

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Strong,
    Solid,
    Shaky,
    Weak,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Strong => "Strong",
            Verdict::Solid => "Solid",
            Verdict::Shaky => "Shaky",
            Verdict::Weak => "Weak",
        }
    }
}

pub fn verdict_for(score: u32) -> Verdict {
    match score {
        8.. => Verdict::Strong,
        6..=7 => Verdict::Solid,
        4..=5 => Verdict::Shaky,
        _ => Verdict::Weak,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CredScore {
    pub tag: String,
    pub overall: u32,
    pub author: u32,
    pub recency: u32,
    pub source: u32,
    pub tag_fit: u32,
    pub reason: String,
    pub press: String,
    pub batch: Option<usize>,
    pub index: Option<usize>,
}

impl CredScore {
    pub fn verdict(&self) -> Verdict {
        verdict_for(self.overall)
    }
}

/// One scoring call as it went to and came back from the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct ScoreBatch {
    pub prompt: String,
    pub reply: String,
}

pub const BATCH_SIZE: usize = 40;
pub const TAG_CAP: usize = 300;
pub const CRED_CITE_CAP: usize = 600;
pub const PRESS_BELOW: u32 = 6;

/// Cards with cite text under the tag.
pub fn scorable_cards(cards: &[CardInfo]) -> Vec<CardInfo> {
    cards.iter().filter(|c| !c.tag.trim().is_empty() && !c.cite.trim().is_empty()).cloned().collect()
}

pub fn credibility_system_prompt((y, m, d): (i32, u32, u32)) -> String {
    let date = format!("{y:04}-{m:02}-{d:02}");
    format!(
        "You score the credibility of debate evidence from ONLY the tag (the claim) and the cite. \
You never see the card body. Today's date is {date}; judge recency against the current year. \
Judge only what the cite actually says. Never invent credentials, dates or sources.\n\n\
For each card give four sub-scores (0-10) and an overall score (0-10):\n\
- author: expertise relative to THIS claim. 10 = PhD/senior practitioner in the exact field; \
6 = tangentially related credentialed expert; 4 = journalist or expert outside their specialty; \
2 = generalist; 0 = anonymous/no credentials. If only an organization is listed use its \
reputation: RAND, CBO, CRS, GAO, IPCC 8-9; Brookings, CSIS, CFR 6-7; Heritage, CATO, CAP, AEI 4-5; \
media outlets 3-4.\n\
- recency: age only matters when something relevant has changed since the piece was written. \
Lower the score only for the factors that have plausibly changed since then (new laws or \
policies, new data, an economy, conflict, technology or political situation that has moved on). \
An old card making a theoretical or philosophical argument that still holds is fine and scores \
high. But an old theoretical argument built on conditions that no longer hold is not recent \
(theory about the economy that rests on the 1990s economy scores low). Fast-moving topics \
(geopolitics, military, the economy, polling, legislation in progress) date quickly; theory, \
history and settled social science barely date at all. No date in the cite = 0.\n\
- source: peer-reviewed 9-10; government reports 8-9; established think tanks 7-8; partisan \
think tanks and major newspapers 5-6; op-eds 3-4; blogs/unknown 1-2; no source in the cite 0.\n\
- tagFit: does the cite plausibly support what the tag claims? 10 directly proves it; 7 related \
but slightly overextended; 4 tag claims more than the source likely supports; 1 obvious mismatch. \
Judge from how bold the tag is against what the cite says about the source's scope.\n\
- reason: 20 words or fewer, the most important credibility factors, good or bad.\n\
- press: only when overall is below {PRESS_BELOW} (Shaky or Weak): 15 words or fewer, the \
sharpest cross-ex attack on this card's credibility. For overall {PRESS_BELOW} or higher, \
use an empty string.\n\n\
{EMPHASIS_RULE} Reply with JSON only, one entry per card you can score, using the card's \
number as \"i\":\n\
{{\"cards\":[{{\"i\":0,\"overall\":5,\"author\":6,\"recency\":4,\"source\":6,\"tagFit\":5,\
\"reason\":\"...\",\"press\":\"...\"}}]}}"
    )
}

pub fn build_batch_prompt(batch: &[CardInfo]) -> String {
    batch
        .iter()
        .enumerate()
        .map(|(i, c)| format!("[{i}] TAG: {}\n    CITE: {}", c.tag.chars().take(TAG_CAP).collect::<String>(), c.cite.chars().take(CRED_CITE_CAP).collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn clamp10(v: Option<&Value>) -> Option<u32> {
    v.and_then(|x| x.as_f64()).filter(|n| n.is_finite()).map(|n| n.round().clamp(0.0, 10.0) as u32)
}

pub fn parse_batch(text: &str, batch: &[CardInfo], batch_no: Option<usize>) -> Vec<CredScore> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in parse_json_list(text, "cards") {
        let Some(r) = raw.as_object() else { continue };
        let i = r.get("i").and_then(|v| v.as_f64()).map(|n| n.trunc() as i64).unwrap_or(-1);
        let Some(card) = usize::try_from(i).ok().and_then(|i| batch.get(i)) else { continue };
        if !seen.insert(i) {
            continue;
        }
        let (Some(author), Some(recency), Some(source), Some(tag_fit)) = (clamp10(r.get("author")), clamp10(r.get("recency")), clamp10(r.get("source")), clamp10(r.get("tagFit").or_else(|| r.get("claimFit")))) else {
            seen.remove(&i);
            continue;
        };
        let overall = clamp10(r.get("overall")).unwrap_or_else(|| ((author + recency + source + tag_fit) as f64 / 4.0).round() as u32);
        let press = if overall < PRESS_BELOW { r.get("press").map(s).unwrap_or_default() } else { String::new() };
        out.push(CredScore { tag: card.tag.clone(), overall, author, recency, source, tag_fit, reason: r.get("reason").map(s).unwrap_or_default(), press, batch: batch_no, index: batch_no.map(|_| i as usize) });
    }
    out
}

pub fn average_score(scores: &[CredScore]) -> Option<f64> {
    (!scores.is_empty()).then(|| scores.iter().map(|s| s.overall as f64).sum::<f64>() / scores.len() as f64)
}

// -------------------------------------------------------------- deep dive

/// The policy debate reference the follow-up reasons with.
pub const POLICY_DEBATE_SKILL: &str = include_str!("ai_policy_debate_basics.md");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub assistant: bool,
    pub content: String,
    /// Shown instead of `content` (the opening question carries the card text).
    pub display: Option<String>,
}

pub fn deep_dive_system_prompt(today: (i32, u32, u32)) -> String {
    format!(
        "{}\n\n## Follow-up conversation\n\
The scoring above is finished. You are now talking directly with the debater who owns \
these cards, about how you scored one of them. For the rest of this conversation, ignore the \
JSON-only and plain-text rules above: reply in Markdown. Organise the answer with short \
`###` headings and bullet lists, use **bold** for the key judgments and *emphasis* where it \
helps, and keep paragraphs short. Explain each sub-score (author, recency, source, tag fit) \
and what would raise or lower it, say how an opponent would attack the card in cross-ex or in \
a speech, and how the debater should defend or replace it. If the full card text changes your \
view, say so plainly and give the score you would give now. Never invent credentials, dates \
or sources.\n\n\
Use this policy debate reference to reason the way a debater, coach or judge would:\n\n{}",
        credibility_system_prompt(today),
        POLICY_DEBATE_SKILL
    )
}

/// The first question, asked on the user's behalf.
pub fn opening_question(index: usize, tag: &str, card_text: Option<&str>) -> String {
    let mut q = format!("Why did you score card [{index}] (\"{tag}\") that way? Provide a deeper analysis, and be organized in your response to the user.");
    if let Some(t) = card_text {
        q.push_str(&format!("\n\nFor this analysis you can now see the whole card. Text in [[double brackets]] is highlighted, which is what the debater reads aloud; the rest is unread context.\n\n{t}"));
    }
    q
}

/// The scoring exchange this card came from, or a one-card stand-in for a
/// score saved before exchanges were recorded.
pub fn scoring_exchange(score: &CredScore, batches: &[ScoreBatch], cite: &str) -> (ScoreBatch, usize) {
    if let (Some(b), Some(i)) = (score.batch.and_then(|n| batches.get(n)), score.index) {
        return (b.clone(), i);
    }
    let one = CardInfo { para: 0, id: None, tag: score.tag.clone(), cite: cite.to_string(), body_words: 0, highlighted_words: 0, highlight_text: String::new() };
    let reply = serde_json::json!({"cards": [{"i": 0, "overall": score.overall, "author": score.author, "recency": score.recency, "source": score.source, "tagFit": score.tag_fit, "reason": score.reason, "press": score.press}]});
    (ScoreBatch { prompt: build_batch_prompt(&[one]), reply: reply.to_string() }, 0)
}

/// Messages for the model: the scoring exchange, then the conversation.
pub fn deep_dive_messages(exchange: &ScoreBatch, turns: &[ChatTurn]) -> Vec<Message> {
    let mut m = vec![Message::user(exchange.prompt.clone()), Message::assistant(exchange.reply.clone())];
    for t in turns {
        m.push(if t.assistant { Message::assistant(t.content.clone()) } else { Message::user(t.content.clone()) });
    }
    m
}

// ------------------------------------------------------------------ store

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CrossExState {
    pub questions: Vec<CrossExQuestion>,
    pub traps: Option<Vec<TrapQuestion>>,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CredState {
    pub fingerprint: String,
    pub scores: Vec<CredScore>,
    pub total: usize,
    pub at: u64,
    pub batches: Vec<ScoreBatch>,
}

/// Per-document memory for the panels (`ai-panel-store`), keyed by the
/// document's id (and a scope's hash).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelStore {
    pub crossex: HashMap<String, CrossExState>,
    pub cred: HashMap<String, CredState>,
    pub chat: HashMap<String, Vec<ChatTurn>>,
}

/// Short stable hash of a card's tag, for the conversation key.
pub fn tag_key(tag: &str) -> String {
    let mut h: i32 = 5381;
    for u in tag.encode_utf16() {
        h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(u as i32);
    }
    radix36(h as u32)
}

/// A scope's storage key under its document's (a one-card run never replaces
/// the whole-document questions or scores).
pub fn scoped_key(base: &str, scope_keys: &[String]) -> String {
    if scope_keys.is_empty() {
        return base.to_string();
    }
    let mut h: i32 = 5381;
    for k in scope_keys {
        for u in k.encode_utf16() {
            h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(u as i32);
        }
        h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(1);
    }
    format!("{base}#{}.{}", scope_keys.len(), radix36(h as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    fn card_doc() -> Doc {
        let hl = Marks { highlight: Some("yellow".into()), ..Default::default() };
        let mut body = Para::new(Kind::Normal, vec![Run::new("The ", Marks::default()), Run::new("quick brown", hl.clone()), Run::new(" fox ", Marks::default()), Run::new("jumps", hl)]);
        body.touch();
        Doc::new(vec![
            Para::text_para(Kind::Pocket, "Aff"),
            Para::text_para(Kind::Tag, "Tag one"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(crate::model::Evidence::Cite), ..Default::default() }), Run::new(" (Prof, State U)", Marks::default())]),
            body,
            Para::text_para(Kind::Analytic, "An analytic"),
            Para::text_para(Kind::Normal, "analytic line"),
            Para::text_para(Kind::Tag, "Tag two"),
            Para::text_para(Kind::Normal, "just some body words here"),
        ])
    }

    #[test]
    fn card_facts_read_cite_and_highlight() {
        let cards = collect_card_info(&card_doc());
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].tag, "Tag one");
        assert_eq!(cards[0].cite, "Smith 24 (Prof, State U)");
        assert_eq!(cards[0].highlight_text, "quick brown \u{2026} jumps");
        assert_eq!(cards[0].highlighted_words, 3);
        // No cite paragraph: the body's start stands in.
        assert_eq!(cards[1].cite, "just some body words here");
    }

    #[test]
    fn the_crossex_input_walks_the_file_in_order() {
        let input = build_crossex_input(&card_doc(), true, None);
        assert!(input.text.starts_with("POCKET: Aff\n[Card 0]\nTAG: Tag one\nCITE: Smith 24 (Prof, State U)\nHIGHLIGHTED: quick brown \u{2026} jumps\n"));
        assert!(input.text.contains("[Analytic]\nAn analytic\nanalytic line\n"));
        assert_eq!(input.cards.len(), 2);
        // A scope: just that card, nothing else.
        let d = card_doc();
        let only: BTreeSet<String> = [card_scope_key(&collect_card_info(&d)[1])].into();
        let scoped = build_crossex_input(&d, true, Some(&only));
        assert!(scoped.text.starts_with("[Card 0]\nTAG: Tag two"));
        assert!(!scoped.text.contains("POCKET"));
    }

    #[test]
    fn questions_parse_with_cards_and_side() {
        let reply = r#"```json
{"questions":[{"side":"aff","card":1,"question":"Why?","answer":"Because.","press":"Push on X."},{"side":"neg","card":9,"question":"Really?","answer":"Yes."},{"question":""}]}
```"#;
        let qs = parse_questions(reply, 2, None);
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[0].side, Some(Side::Aff));
        assert_eq!(qs[0].card, Some(1));
        assert_eq!(qs[1].card, None);
        assert_eq!(qs[0].press.as_deref(), Some("Push on X."));
        assert!(has_side_split(&qs));
        // "3 more" keeps the seed's side.
        assert!(parse_questions(reply, 2, Some(Some(Side::Neg))).iter().all(|q| q.side == Some(Side::Neg)));
        let cards = collect_card_info(&card_doc());
        let q = attach_cards(qs, &cards);
        assert_eq!(q[0].card_tag.as_deref(), Some("Tag two"));
        // A reply cut off mid-list still yields the complete items.
        let cut = r#"{"questions":[{"question":"One?","answer":"a"},{"question":"Two?","ans"#;
        assert_eq!(parse_questions(cut, 0, None).len(), 1);
    }

    #[test]
    fn traps_and_grades_parse() {
        let t = parse_traps(r#"{"traps":[{"setup":"S","wrongAnswer":"W","gotcha":"G","ideal":"I","lesson":"L"},{"setup":"no ideal"}]}"#);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].wrong_answer, "W");
        assert_eq!(parse_grade(r#"{"verdict":"Partially safe","feedback":"ok"}"#), Some((TrapVerdict::Partial, "ok".into())));
        assert_eq!(parse_grade(r#"{"verdict":"maybe","feedback":"ok"}"#), None);
    }

    #[test]
    fn scores_parse_clamp_and_skip() {
        let cards = scorable_cards(&collect_card_info(&card_doc()));
        let reply = r#"{"cards":[{"i":0,"overall":4,"author":12,"recency":3,"source":5,"tagFit":5,"reason":"r","press":"p"},{"i":1,"overall":9,"author":9,"recency":9,"source":9,"tagFit":9,"press":"dropped"},{"i":5,"overall":1,"author":1,"recency":1,"source":1,"tagFit":1},{"i":0,"overall":1,"author":1,"recency":1,"source":1,"tagFit":1}]}"#;
        let s = parse_batch(reply, &cards, Some(0));
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].author, s[0].verdict()), (10, Verdict::Shaky));
        assert_eq!(s[0].press, "p");
        // A Strong card carries no press.
        assert_eq!((s[1].overall, s[1].press.as_str(), s[1].verdict()), (9, "", Verdict::Strong));
        assert_eq!(average_score(&s), Some(6.5));
        assert!(build_batch_prompt(&cards).starts_with("[0] TAG: Tag one\n    CITE: Smith 24"));
    }

    #[test]
    fn the_fingerprint_follows_the_tags() {
        let a = collect_card_info(&card_doc());
        let fp = card_fingerprint(&a);
        assert!(fp.starts_with("2:"));
        let mut b = a.clone();
        b[0].tag = "Different".into();
        assert_ne!(card_fingerprint(&b), fp);
        assert_eq!(card_fingerprint(&a), fp);
        assert_eq!(scoped_key("doc", &[]), "doc");
        assert!(scoped_key("doc", &["a".into()]).starts_with("doc#1."));
    }

    #[test]
    fn deep_dive_replays_the_scoring_exchange() {
        let sc = CredScore { tag: "Tag one".into(), overall: 5, author: 5, recency: 5, source: 5, tag_fit: 5, ..Default::default() };
        let (ex, idx) = scoring_exchange(&sc, &[], "Smith 24");
        assert_eq!(idx, 0);
        assert!(ex.prompt.contains("CITE: Smith 24"));
        assert!(ex.reply.contains("\"overall\":5"));
        let turns = vec![ChatTurn { assistant: false, content: "why?".into(), display: None }];
        let m = deep_dive_messages(&ex, &turns);
        assert_eq!(m.len(), 3);
        assert!(!m[0].assistant && m[1].assistant && !m[2].assistant);
        let text = card_text(&card_doc(), 1);
        assert!(text.contains("The [[quick brown]] fox [[jumps]]"));
        assert!(deep_dive_system_prompt((2026, 12, 3)).contains("2026-12-03"));
    }
}
