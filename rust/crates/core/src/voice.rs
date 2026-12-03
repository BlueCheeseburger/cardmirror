//! Voice control, the part that needs no microphone or model:
//! the command vocabulary and whole-utterance matcher (`vocabulary.ts`),
//! dictation punctuation (`dictation-text.ts`, `landing.ts`), and the
//! recognition service (`apps/desktop/src/voice/service.ts`) behind an
//! [`Engine`] trait, so it runs the same on sherpa-onnx or a test double.

use regex::Regex;

pub const VOICE_COMMANDS: [&str; 14] = ["line", "box", "glow", "bare", "shrink", "tag", "cite", "card", "condense", "chunk", "ship", "return", "undo", "delete"];

/// What each word does (pill, manual, calibration).
pub fn command_label(verb: &str) -> &'static str {
    match verb {
        "line" => "underline",
        "box" => "emphasis",
        "glow" => "highlight",
        "bare" => "clear marks",
        "shrink" => "shrink",
        "tag" => "tag",
        "cite" => "cite",
        "card" => "new card",
        "condense" => "condense",
        "chunk" => "select heading",
        "ship" => "send to speech",
        "return" => "new paragraph",
        "undo" => "undo",
        "delete" => "delete",
        _ => "",
    }
}

pub const SLEEP_PHRASES: [&str; 2] = ["sleep", "go to sleep"];
pub const WAKE_PHRASES: [&str; 2] = ["wake", "wake up"];

fn aliases(verb: &str) -> &'static [&'static str] {
    match verb {
        "line" => &["lyne", "lion"],
        "box" => &["bocks", "bax"],
        "glow" => &["low", "glo", "glowe", "glue"],
        "bare" => &["bear", "bar", "bair", "bere"],
        "shrink" => &["shrank", "shrunk", "shrinks"],
        "tag" => &["tagg", "tack"],
        "cite" => &["site", "sight", "sites", "cited", "psych"],
        "card" => &["cart", "kard", "cod", "cards"],
        "condense" => &["condensed", "condens", "condenser"],
        "chunk" => &["chunks", "chuck", "junk", "trunk", "chunky"],
        "ship" => &["ships", "shipped", "chip", "sip", "shep"],
        "return" => &["returns", "returned", "retain", "we turn", "return key"],
        "undo" => &["undue", "and do", "un do", "ondo"],
        "delete" => &["deleted", "the lead", "delet", "dilate"],
        _ => &[],
    }
}

const FILLERS: [&str; 8] = ["um", "uh", "hmm", "mm", "ah", "er", "eh", "oh"];

/// `normalizeTranscript`: lowercase, letters / apostrophes / spaces only
/// (apostrophes then dropped), fillers trimmed from both ends.
pub fn normalize(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let cleaned: String = lower.chars().map(|c| if c.is_ascii_lowercase() || c == '\'' || c == ' ' { c } else { ' ' }).filter(|&c| c != '\'').collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    while words.first().is_some_and(|w| FILLERS.contains(w)) {
        words.remove(0);
    }
    while words.last().is_some_and(|w| FILLERS.contains(w)) {
        words.pop();
    }
    words.join(" ")
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d: Vec<Vec<usize>> = (0..=a.len()).map(|i| (0..=b.len()).map(|j| if i == 0 { j } else if j == 0 { i } else { 0 }).collect()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
    }
    d[a.len()][b.len()]
}

/// A user's learned spellings (calibration), by verb.
pub type Profile = std::collections::BTreeMap<String, Vec<String>>;

/// `matchCommand`: the verb a whole utterance fires, or None.
pub fn match_command(raw: &str, profile: Option<&Profile>) -> Option<&'static str> {
    let t = normalize(raw);
    if t.is_empty() {
        return None;
    }
    for verb in VOICE_COMMANDS {
        if t == verb || aliases(verb).contains(&t.as_str()) || profile.and_then(|p| p.get(verb)).is_some_and(|m| m.contains(&t)) {
            return Some(verb);
        }
    }
    if !t.contains(' ') {
        return VOICE_COMMANDS.into_iter().find(|v| v.len() >= 6 && edit_distance(&t, v) <= 1);
    }
    None
}

/// `matchPhrase`: one of `phrases`, with a stray word either side and
/// repetition tolerated.
pub fn match_phrase(raw: &str, phrases: &[&'static str]) -> Option<&'static str> {
    let t = normalize(raw);
    if t.is_empty() {
        return None;
    }
    phrases.iter().copied().find(|p| {
        if t == *p {
            return true;
        }
        let p = regex::escape(p);
        Regex::new(&format!("^(?:[a-z0-9_]+ )?{p}(?: {p})*(?: [a-z0-9_]+)?$")).is_ok_and(|re| re.is_match(&t))
    })
}

/// `learnAliases`: spellings a calibration run learned for `verb`, and
/// those that collide with another word.
pub fn learn_aliases(verb: &str, transcripts: &[String], profile: Option<&Profile>) -> (Vec<String>, Vec<(String, &'static str)>) {
    let (mut learned, mut collisions) = (Vec::new(), Vec::new());
    for raw in transcripts {
        let t = normalize(raw);
        if t.is_empty() || t == verb || learned.contains(&t) {
            continue;
        }
        match match_command(&t, profile) {
            Some(owner) if owner != verb => collisions.push((t, owner)),
            Some(_) => {}
            None if t.split(' ').count() > 2 => {}
            None => learned.push(t),
        }
    }
    (learned, collisions)
}

// ---------- dictation text ----------

fn dash_glyph(kind: &str) -> &'static str {
    match kind {
        "en" | "n" => "–",
        "hyphen" => "-",
        "double" => "--",
        "triple" => "---",
        _ => "—",
    }
}

/// The dash a bare "dash" becomes (`voiceDashStyle`: `em`, `en-spaced`, …).
fn dash_for(style: &str) -> String {
    let (kind, spaced) = style.split_once('-').map_or((style, false), |(k, s)| (k, !s.is_empty()));
    let g = dash_glyph(kind);
    if spaced { format!(" {g} ") } else { g.to_string() }
}

const PUNCT: [(&str, &str, bool); 15] = [
    ("period", ".", true),
    ("full stop", ".", true),
    ("comma", ",", true),
    ("colon", ":", true),
    ("semicolon", ";", true),
    ("question mark", "?", true),
    ("exclamation point", "!", true),
    ("exclamation mark", "!", true),
    ("close quote", "”", true),
    ("end quote", "”", true),
    ("open quote", "“", false),
    ("close paren", ")", true),
    ("open paren", "(", false),
    ("ellipsis", "…", true),
    ("percent sign", "%", true),
];

/// `transformDictation`: spoken punctuation and dashes to glyphs, sentence
/// starts capitalized, a lone "i" to "I".
pub fn transform_dictation(raw: &str, dash_style: &str) -> String {
    let mut text = format!(" {raw} ");
    let dash = Regex::new(r"(?i)\s*\b(?:(em|m|en|n|double|triple)\s+)?dash(?:\s+(spaced))?\b\s*").unwrap();
    text = dash
        .replace_all(&text, |c: &regex::Captures| {
            let spaced = c.get(2).is_some();
            match c.get(1).map(|m| m.as_str().to_lowercase()) {
                Some(n) => {
                    let g = dash_glyph(match n.as_str() {
                        "m" => "em",
                        "n" => "en",
                        o => o,
                    });
                    if spaced { format!(" {g} ") } else { g.to_string() }
                }
                None => dash_for(dash_style),
            }
        })
        .into_owned();
    let hyphen = Regex::new(r"(?i)\s*\bhyphen(?:\s+(spaced))?\b\s*").unwrap();
    text = hyphen.replace_all(&text, |c: &regex::Captures| if c.get(1).is_some() { " - ".to_string() } else { "-".to_string() }).into_owned();
    for (words, glyph, prev) in PUNCT {
        let re = Regex::new(&format!(r"(?i)\s*\b{}\b\s*", words.replace(' ', r"\s+"))).unwrap();
        let rep = if prev { format!("{glyph} ") } else { format!(" {glyph}") };
        text = re.replace_all(&text, regex::NoExpand(&rep)).into_owned();
    }
    let cap = Regex::new(r"([.?!…]\s*[“(]?\s*)([a-z])").unwrap();
    text = cap.replace_all(&text, |c: &regex::Captures| format!("{}{}", &c[1], c[2].to_uppercase())).into_owned();
    let i = Regex::new(r"\bi\b").unwrap();
    text = i.replace_all(&text, "I").into_owned();
    let spaces = Regex::new(r"\s{2,}").unwrap();
    spaces.replace_all(&text, " ").trim().to_string()
}

/// `capitalizeForContext`: capitalize when it starts a sentence.
pub fn capitalize_for_context(text: &str, before: &str) -> String {
    let ends = Regex::new(r"[.?!…]\s*[”’)]?\s*$").unwrap();
    if !(before.trim().is_empty() || ends.is_match(before)) || text.is_empty() {
        return text.to_string();
    }
    match text.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        Some((i, c)) => format!("{}{}{}", &text[..i], c.to_ascii_uppercase(), &text[i + c.len_utf8()..]),
        None => text.to_string(),
    }
}

/// `splitDictationBreaks`: "new paragraph" / "new line" split the text.
pub fn split_breaks(text: &str) -> Vec<String> {
    let re = Regex::new(r"(?i)\s*(?:\bnew paragraph\b|\bnew line\b|\bnewline\b|\n)\s*").unwrap();
    re.split(text).map(|s| s.trim().to_string()).collect()
}

// ---------- the service ----------

pub const SAMPLE_RATE: usize = 16_000;
pub const VAD_WINDOW: usize = 512;
const LEVEL_EVERY_MS: f64 = 250.0;
const COUNTDOWN_WINDOW_MS: f64 = 10_000.0;
pub const PAD_MS: f64 = 300.0;
pub const MAX_COMMAND_MS: f64 = 3000.0;
const MIN_SEGMENT_MS: f64 = 120.0;
const ROLLING_AFTER_MS: f64 = 1500.0;
const ROLLING_EVERY_MS: f64 = 400.0;
const ROLLING_WINDOW_MS: f64 = 1200.0;
const RING_SECONDS: usize = 6;
const PRE_ROLL_MS: f64 = 250.0;
const POST_ROLL_MS: f64 = 120.0;
pub const DICTATION_PAUSE_MS: f64 = 700.0;
const DICTATION_FLUSH_SECONDS: usize = 20;
const MAX_DICTATION_SECONDS: usize = 120;

/// A voice activity detector (sherpa-onnx's Silero VAD).
pub trait Vad {
    fn accept(&mut self, window: &[f32]);
    fn detected(&self) -> bool;
    /// The next finished speech segment: (start sample, samples).
    fn pop(&mut self) -> Option<(usize, Vec<f32>)>;
    fn flush(&mut self);
    fn reset(&mut self);
}

/// The recognizer.
pub trait Engine {
    fn decode(&mut self, samples: &[f32]) -> String;
    fn create_vad(&mut self) -> Box<dyn Vad>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Command,
    Dictation,
    Asleep,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Command { id: u64, raw: String, verb: &'static str },
    Rejection { id: u64, raw: String, too_long: bool },
    Dictation { id: u64, text: String },
    Mode { from: Mode, to: Mode, trigger: String },
    /// Level reading (every 250 ms): rms 0–32768, speech heard, seconds to
    /// auto-sleep when it's near.
    Level { rms: f64, speech: bool, sleep_in_ms: Option<f64> },
}

struct DictationSession {
    chunks: Vec<Vec<f32>>,
    samples: usize,
    speech_samples: usize,
    started_at: f64,
    last_speech_end_at: Option<f64>,
    auto_end_after_ms: Option<f64>,
    landed: bool,
}

/// `VoiceService`: feed it 16 kHz mono samples; it reports commands,
/// dictation, rejections and mode changes. `now` is milliseconds.
pub struct Service {
    vad: Option<Box<dyn Vad>>,
    pub mode: Mode,
    utterance: u64,
    pub profile: Option<Profile>,
    pub auto_sleep_s: f64,
    pending: Vec<f32>,
    ring: Vec<f32>,
    ring_write: usize,
    ring_filled: usize,
    samples_seen: usize,
    dictation: Option<DictationSession>,
    speech_since: Option<f64>,
    span_fired: bool,
    last_rolling_at: f64,
    last_activity_at: f64,
    last_level_at: f64,
    pub calibrating: bool,
    /// Calibration hears every transcript (`onSegment`).
    pub heard: Vec<String>,
}

fn pad(samples: &[f32]) -> Vec<f32> {
    let n = (PAD_MS / 1000.0 * SAMPLE_RATE as f64).round() as usize;
    let mut out = vec![0.0; n];
    out.extend_from_slice(samples);
    out.extend(std::iter::repeat_n(0.0, n));
    out
}

impl Service {
    pub fn new(profile: Option<Profile>, auto_sleep_s: f64) -> Service {
        Service {
            vad: None,
            mode: Mode::Command,
            utterance: 0,
            profile,
            auto_sleep_s,
            pending: Vec::new(),
            ring: vec![0.0; RING_SECONDS * SAMPLE_RATE],
            ring_write: 0,
            ring_filled: 0,
            samples_seen: 0,
            dictation: None,
            speech_since: None,
            span_fired: false,
            last_rolling_at: 0.0,
            last_activity_at: 0.0,
            last_level_at: 0.0,
            calibrating: false,
            heard: Vec::new(),
        }
    }

    pub fn start(&mut self, engine: &mut dyn Engine, now: f64) {
        self.vad = Some(engine.create_vad());
        self.last_activity_at = now;
    }

    pub fn set_calibrating(&mut self, on: bool, now: f64, out: &mut Vec<Event>) {
        self.calibrating = on;
        if on && self.mode == Mode::Asleep {
            self.set_mode(Mode::Command, "calibrate", now, out);
        }
        if !on {
            self.last_activity_at = now;
        }
    }

    /// Wake or sleep from the pill / a command.
    pub fn set_asleep(&mut self, asleep: bool, now: f64, out: &mut Vec<Event>) {
        let to = if asleep { Mode::Asleep } else { Mode::Command };
        self.set_mode(to, if asleep { "click sleep" } else { "click wake" }, now, out);
    }

    /// Hold-to-dictate: start, or end and land what's left.
    pub fn set_dictation(&mut self, on: bool, auto_end_after_ms: Option<f64>, engine: &mut dyn Engine, now: f64, out: &mut Vec<Event>) {
        if on {
            if self.mode == Mode::Dictation {
                return;
            }
            if let Some(v) = self.vad.as_mut() {
                v.reset();
            }
            self.pending.clear();
            self.speech_since = None;
            self.span_fired = false;
            self.dictation = Some(DictationSession { chunks: Vec::new(), samples: 0, speech_samples: 0, started_at: now, last_speech_end_at: None, auto_end_after_ms: auto_end_after_ms.filter(|m| *m > 0.0), landed: false });
            self.set_mode(Mode::Dictation, "hold", now, out);
        } else {
            self.end_dictation("release", engine, now, out);
        }
    }

    fn end_dictation(&mut self, trigger: &str, engine: &mut dyn Engine, now: f64, out: &mut Vec<Event>) {
        if self.mode != Mode::Dictation || self.dictation.is_none() {
            return;
        }
        if let Some(mut v) = self.vad.take() {
            v.flush();
            while let Some((start, seg)) = v.pop() {
                let ctx = self.with_context(start, &seg);
                self.accumulate(ctx, seg.len(), engine, now, out);
            }
            self.vad = Some(v);
        }
        self.land(now, true, engine, out);
        self.dictation = None;
        if let Some(v) = self.vad.as_mut() {
            v.reset();
        }
        self.pending.clear();
        self.speech_since = None;
        self.span_fired = false;
        self.last_activity_at = now;
        self.set_mode(Mode::Command, trigger, now, out);
    }

    fn accumulate(&mut self, samples: Vec<f32>, speech: usize, engine: &mut dyn Engine, now: f64, out: &mut Vec<Event>) {
        let Some(d) = self.dictation.as_mut() else { return };
        d.samples += samples.len();
        d.chunks.push(samples);
        d.speech_samples += speech;
        d.last_speech_end_at = Some(now);
        if d.samples >= DICTATION_FLUSH_SECONDS * SAMPLE_RATE {
            self.land(now, false, engine, out);
        }
    }

    fn land(&mut self, _now: f64, final_: bool, engine: &mut dyn Engine, out: &mut Vec<Event>) {
        let Some(d) = self.dictation.as_mut() else { return };
        let chunks = std::mem::take(&mut d.chunks);
        let speech = d.speech_samples;
        d.samples = 0;
        d.speech_samples = 0;
        let mut text = String::new();
        if speech as f64 / SAMPLE_RATE as f64 * 1000.0 >= PAD_MS {
            let all: Vec<f32> = chunks.concat();
            text = engine.decode(&pad(&all)).trim().to_string();
        }
        if text.is_empty() {
            if final_ && !d.landed {
                self.utterance += 1;
                out.push(Event::Dictation { id: self.utterance, text: String::new() });
            }
            return;
        }
        d.landed = true;
        self.utterance += 1;
        out.push(Event::Dictation { id: self.utterance, text });
    }

    /// Feed captured samples (16 kHz mono, -1..1).
    pub fn push(&mut self, samples: &[f32], engine: &mut dyn Engine, now: f64, out: &mut Vec<Event>) {
        if self.vad.is_none() {
            return;
        }
        let rms = if samples.is_empty() { 0.0 } else { (samples.iter().map(|s| (*s as f64 * 32768.0).powi(2)).sum::<f64>() / samples.len() as f64).sqrt() };
        for &s in samples {
            self.ring[self.ring_write] = s;
            self.ring_write = (self.ring_write + 1) % self.ring.len();
        }
        self.ring_filled = (self.ring_filled + samples.len()).min(self.ring.len());
        self.samples_seen += samples.len();
        self.pending.extend_from_slice(samples);
        let mut off = 0;
        {
            let v = self.vad.as_mut().unwrap();
            while off + VAD_WINDOW <= self.pending.len() {
                v.accept(&self.pending[off..off + VAD_WINDOW]);
                off += VAD_WINDOW;
            }
        }
        self.pending.drain(..off);
        let detected = self.vad.as_ref().unwrap().detected();
        if detected {
            if self.speech_since.is_none() {
                self.speech_since = Some(now);
            }
            self.last_activity_at = now;
        }
        loop {
            let Some((start, seg)) = self.vad.as_mut().unwrap().pop() else { break };
            let ctx = self.with_context(start, &seg);
            if self.mode == Mode::Dictation && self.dictation.is_some() {
                self.accumulate(ctx, seg.len(), engine, now, out);
            } else {
                self.handle_segment(&ctx, engine, now, out);
            }
            self.speech_since = None;
            self.span_fired = false;
        }
        if !detected {
            self.speech_since = None;
        }
        if self.mode == Mode::Dictation && self.dictation.is_some() {
            let d = self.dictation.as_ref().unwrap();
            if !detected {
                let pause = !d.chunks.is_empty() && d.last_speech_end_at.is_some_and(|t| now - t >= DICTATION_PAUSE_MS);
                let end = d.auto_end_after_ms.is_some_and(|ms| now - d.last_speech_end_at.unwrap_or(d.started_at) >= ms);
                if pause {
                    self.land(now, false, engine, out);
                }
                if end {
                    self.end_dictation("silence", engine, now, out);
                }
            } else if d.samples >= MAX_DICTATION_SECONDS * SAMPLE_RATE {
                self.land(now, false, engine, out);
            }
            self.report(now, rms, detected, None, out);
            return;
        }
        // A long span: decode a rolling window so a command said inside
        // continuous speech still fires (once per span).
        if self.mode == Mode::Command && detected && self.speech_since.is_some_and(|t| now - t >= ROLLING_AFTER_MS) && now - self.last_rolling_at >= ROLLING_EVERY_MS && !self.span_fired {
            self.last_rolling_at = now;
            let window = self.ring_tail((ROLLING_WINDOW_MS / 1000.0 * SAMPLE_RATE as f64).round() as usize);
            if window.len() >= SAMPLE_RATE / 4 {
                let text = engine.decode(&pad(&window)).trim().to_string();
                if let Some(verb) = match_command(&text, self.profile.as_ref()) {
                    self.span_fired = true;
                    self.utterance += 1;
                    out.push(Event::Command { id: self.utterance, raw: text, verb });
                }
            }
        }
        let auto = self.auto_sleep_s * 1000.0;
        let mut sleep_in = None;
        if auto > 0.0 && self.mode == Mode::Command && !self.calibrating {
            let remaining = auto - (now - self.last_activity_at);
            if remaining <= 0.0 {
                self.set_mode(Mode::Asleep, "auto-sleep", now, out);
            } else if remaining <= COUNTDOWN_WINDOW_MS {
                sleep_in = Some(remaining);
            }
        }
        self.report(now, rms, detected, sleep_in, out);
    }

    fn report(&mut self, now: f64, rms: f64, speech: bool, sleep_in_ms: Option<f64>, out: &mut Vec<Event>) {
        if now - self.last_level_at < LEVEL_EVERY_MS {
            return;
        }
        self.last_level_at = now;
        out.push(Event::Level { rms, speech, sleep_in_ms });
    }

    fn handle_segment(&mut self, samples: &[f32], engine: &mut dyn Engine, now: f64, out: &mut Vec<Event>) {
        let ms = samples.len() as f64 / SAMPLE_RATE as f64 * 1000.0;
        if ms < MIN_SEGMENT_MS {
            return;
        }
        if self.mode == Mode::Asleep {
            if ms > 4000.0 {
                return;
            }
            let text = engine.decode(&pad(samples));
            if match_phrase(text.trim(), &WAKE_PHRASES).is_some() {
                self.set_mode(Mode::Command, "voice wake", now, out);
            }
            return;
        }
        if self.mode != Mode::Command || self.span_fired {
            return;
        }
        self.utterance += 1;
        let id = self.utterance;
        if ms > MAX_COMMAND_MS {
            out.push(Event::Rejection { id, raw: String::new(), too_long: true });
            return;
        }
        let text = engine.decode(&pad(samples)).trim().to_string();
        let verb = match_command(&text, self.profile.as_ref());
        if self.calibrating {
            self.heard.push(text.clone());
        }
        if text.is_empty() {
            return;
        }
        if let Some(verb) = verb {
            out.push(Event::Command { id, raw: text, verb });
            return;
        }
        if !self.calibrating && match_phrase(&text, &SLEEP_PHRASES).is_some() {
            self.set_mode(Mode::Asleep, "voice sleep", now, out);
            return;
        }
        out.push(Event::Rejection { id, raw: text, too_long: false });
    }

    fn set_mode(&mut self, to: Mode, trigger: &str, now: f64, out: &mut Vec<Event>) {
        let from = self.mode;
        if from == to {
            return;
        }
        self.mode = to;
        if to != Mode::Dictation {
            self.last_activity_at = now;
        }
        out.push(Event::Mode { from, to, trigger: trigger.into() });
    }

    fn ring_tail(&self, n: usize) -> Vec<f32> {
        let n = n.min(self.ring_filled);
        let len = self.ring.len();
        (0..n).map(|i| self.ring[(self.ring_write + len - n + i) % len]).collect()
    }

    fn with_context(&self, start: usize, samples: &[f32]) -> Vec<f32> {
        let pre = (PRE_ROLL_MS / 1000.0 * SAMPLE_RATE as f64).round() as usize;
        let post = (POST_ROLL_MS / 1000.0 * SAMPLE_RATE as f64).round() as usize;
        let from = start.saturating_sub(pre);
        let to = self.samples_seen.min(start + samples.len() + post);
        let oldest = self.samples_seen - self.ring_filled;
        if from < oldest || to <= from {
            return samples.to_vec();
        }
        let len = self.ring.len();
        (0..to - from).map(|i| self.ring[(from + i) % len]).collect()
    }
}

// ------------------------------------------------------------ cleanup (cleanup.ts)

/// How long a dictation waits for the model before the raw transcript lands.
pub const CLEANUP_TIMEOUT_MS: u64 = 2500;

pub const CLEANUP_SYSTEM: &str = "You clean up a dictated fragment for a competitive-debate document. Return ONLY the cleaned text. Rules: keep every idea and every word the speaker meant; never paraphrase, summarize, or add content. Resolve mid-sentence self-corrections (\"actually make that\", \"no,\", \"I mean\") by keeping the final version. Drop fillers (um, uh, like, you know). Add sentence punctuation and capitalization; keep spoken punctuation words such as \"period\", \"comma\", \"dash\", \"open quote\", \"close quote\" AS WORDS \u{2014} the editor resolves them. Keep debate shorthand as spoken: 1AC, 2NC, aff, neg, DA, CP, K, perm, uniqueness, link, impact, solvency. Spell names to match the provided names when the sound matches. Output plain text, one fragment, no quotes around it.";

/// The user message for one dictated fragment.
pub fn cleanup_user(raw: &str, before: &str, names: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    if !names.is_empty() {
        lines.push(format!("Names in play: {}", names.iter().take(40).cloned().collect::<Vec<_>>().join(", ")));
    }
    if !before.trim().is_empty() {
        let tail: Vec<char> = before.chars().collect();
        let tail: String = tail[tail.len().saturating_sub(120)..].iter().collect();
        lines.push(format!("Text just before the cursor: {}", serde_json::to_string(&tail).unwrap_or_default()));
    }
    lines.push(format!("Dictated: {}", raw.trim()));
    lines.join("\n")
}

/// The model's reply, or the raw transcript when it did something other
/// than clean (nothing back, or wildly longer).
pub fn accept_cleaned(raw: &str, reply: &str) -> String {
    let raw = raw.trim();
    let mut c = reply.trim();
    c = c.strip_prefix(['"', '\u{201c}']).unwrap_or(c);
    c = c.strip_suffix(['"', '\u{201d}']).unwrap_or(c);
    if c.is_empty() || c.chars().count() > raw.chars().count() * 2 + 20 {
        return raw.to_string();
    }
    c.to_string()
}

/// `namesNear`: capitalized words near the cursor plus those in every tag
/// and cite paragraph: the names the speaker is likely to say.
pub fn names_near(doc: &crate::model::Doc, para: usize) -> Vec<String> {
    use crate::model::Kind;
    let n = doc.paras.len();
    let (mut lo, mut hi) = (para.min(n.saturating_sub(1)), para.min(n.saturating_sub(1)));
    let mut near = String::new();
    // About 2500 characters either side of the cursor's paragraph.
    let mut before = 0;
    while lo > 0 && before < 2500 {
        lo -= 1;
        before += doc.paras[lo].text().chars().count();
    }
    let mut after = 0;
    while hi + 1 < n && after < 2500 {
        hi += 1;
        after += doc.paras[hi].text().chars().count();
    }
    for p in lo..=hi.min(n.saturating_sub(1)) {
        near.push_str(&doc.paras[p].text());
        near.push(' ');
    }
    for p in &doc.paras {
        if p.kind == Kind::Tag || (p.kind == Kind::Normal && p.has_cite()) {
            near.push_str(&p.text());
            near.push(' ');
        }
    }
    let re = Regex::new(r"\b[A-Z][a-zA-Z'\u{2019}-]{2,}\b").unwrap();
    let mut seen: Vec<String> = Vec::new();
    for m in re.find_iter(&near) {
        if !seen.iter().any(|s| s == m.as_str()) {
            seen.push(m.as_str().to_string());
        }
        if seen.len() >= 60 {
            break;
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary() {
        assert_eq!(match_command("Line.", None), Some("line"));
        assert_eq!(match_command("um site", None), Some("cite"));
        assert_eq!(match_command("and do", None), Some("undo"));
        assert_eq!(match_command("the line of argument", None), None);
        assert_eq!(match_command("condenze", None), Some("condense"), "one off, long word");
        assert_eq!(match_command("lime", None), None, "short words need an exact match");
        let mut p = Profile::new();
        p.insert("glow".into(), vec!["glove".into()]);
        assert_eq!(match_command("glove", Some(&p)), Some("glow"));
        assert_eq!(match_phrase("wake up wake up", &WAKE_PHRASES), Some("wake up"));
        assert_eq!(match_phrase("okay go to sleep", &SLEEP_PHRASES), Some("go to sleep"));
        let (a, c) = learn_aliases("glow", &["glove".into(), "site".into(), "glow".into()], None);
        assert_eq!(a, vec!["glove".to_string()]);
        assert_eq!(c, vec![("site".to_string(), "cite")]);
    }

    #[test]
    fn dictation_text() {
        assert_eq!(transform_dictation("this is good period i think so comma right question mark", "em"), "this is good. I think so, right?");
        assert_eq!(transform_dictation("warming dash spaced bad", "em"), "warming—bad", "a bare dash follows the setting");
        assert_eq!(transform_dictation("warming em dash spaced bad", "en"), "warming — bad");
        assert_eq!(transform_dictation("a dash b", "en-spaced"), "a – b");
        assert_eq!(transform_dictation("he said open quote yes close quote", "em"), "he said “yes”");
        assert_eq!(capitalize_for_context("next point", "Done. "), "Next point");
        assert_eq!(capitalize_for_context("next point", "and the "), "next point");
        assert_eq!(split_breaks("one new paragraph two"), vec!["one", "two"]);
    }

    /// A fake engine: speech is any sample above 0.1; decoding returns
    /// the text queued for the next decode.
    struct Fake {
        texts: Vec<String>,
    }
    struct FakeVad {
        in_speech: bool,
        seg: Vec<f32>,
        start: usize,
        seen: usize,
        silence: usize,
        done: Vec<(usize, Vec<f32>)>,
    }
    impl Vad for FakeVad {
        fn accept(&mut self, w: &[f32]) {
            let loud = w.iter().any(|s| s.abs() > 0.1);
            if loud {
                if !self.in_speech {
                    self.in_speech = true;
                    self.start = self.seen;
                    self.seg.clear();
                }
                self.silence = 0;
                self.seg.extend_from_slice(w);
            } else if self.in_speech {
                self.silence += w.len();
                if self.silence >= 3200 {
                    self.in_speech = false;
                    self.done.push((self.start, std::mem::take(&mut self.seg)));
                }
            }
            self.seen += w.len();
        }
        fn detected(&self) -> bool {
            self.in_speech
        }
        fn pop(&mut self) -> Option<(usize, Vec<f32>)> {
            (!self.done.is_empty()).then(|| self.done.remove(0))
        }
        fn flush(&mut self) {
            if self.in_speech {
                self.in_speech = false;
                self.done.push((self.start, std::mem::take(&mut self.seg)));
            }
        }
        fn reset(&mut self) {
            self.in_speech = false;
            self.seg.clear();
            self.done.clear();
        }
    }
    impl Engine for Fake {
        fn decode(&mut self, _s: &[f32]) -> String {
            if self.texts.is_empty() { String::new() } else { self.texts.remove(0) }
        }
        fn create_vad(&mut self) -> Box<dyn Vad> {
            Box::new(FakeVad { in_speech: false, seg: Vec::new(), start: 0, seen: 0, silence: 0, done: Vec::new() })
        }
    }

    fn feed(s: &mut Service, e: &mut Fake, loud_ms: usize, quiet_ms: usize, t: &mut f64, out: &mut Vec<Event>) {
        for (ms, level) in [(loud_ms, 0.5f32), (quiet_ms, 0.0)] {
            for _ in 0..ms / 32 {
                s.push(&vec![level; 512], e, *t, out);
                *t += 32.0;
            }
        }
    }

    #[test]
    fn service_commands_sleep_and_dictation() {
        let mut e = Fake { texts: vec!["Glow.".into(), "the line of argument".into(), "go to sleep".into(), "tag".into(), "wake up".into()] };
        let mut s = Service::new(None, 60.0);
        let (mut t, mut out) = (0.0, Vec::new());
        s.start(&mut e, t);
        feed(&mut s, &mut e, 500, 400, &mut t, &mut out);
        feed(&mut s, &mut e, 500, 400, &mut t, &mut out);
        feed(&mut s, &mut e, 500, 400, &mut t, &mut out);
        feed(&mut s, &mut e, 500, 400, &mut t, &mut out); // asleep: "tag" ignored
        feed(&mut s, &mut e, 500, 400, &mut t, &mut out); // "wake up"
        let ev: Vec<&Event> = out.iter().filter(|e| !matches!(e, Event::Level { .. })).collect();
        assert!(matches!(ev[0], Event::Command { verb: "glow", .. }), "{ev:?}");
        assert!(matches!(ev[1], Event::Rejection { too_long: false, .. }));
        assert!(matches!(ev[2], Event::Mode { to: Mode::Asleep, .. }));
        assert!(matches!(ev[3], Event::Mode { to: Mode::Command, .. }), "{ev:?}");
        assert_eq!(ev.len(), 4);
        // Dictation: lands at a pause, then at release.
        out.clear();
        e.texts = vec!["first part".into(), "second part".into()];
        s.set_dictation(true, None, &mut e, t, &mut out);
        feed(&mut s, &mut e, 800, 1000, &mut t, &mut out);
        feed(&mut s, &mut e, 800, 0, &mut t, &mut out);
        s.set_dictation(false, None, &mut e, t, &mut out);
        let texts: Vec<String> = out.iter().filter_map(|e| if let Event::Dictation { text, .. } = e { Some(text.clone()) } else { None }).collect();
        assert_eq!(texts, vec!["first part", "second part"]);
        assert_eq!(s.mode, Mode::Command);
        // Auto-sleep after the idle time.
        out.clear();
        let mut q = Service::new(None, 1.0);
        q.start(&mut e, 0.0);
        let mut t2 = 0.0;
        feed(&mut q, &mut e, 0, 1200, &mut t2, &mut out);
        assert!(out.iter().any(|e| matches!(e, Event::Mode { to: Mode::Asleep, .. })));
    }

    #[test]
    fn cleanup_replies_are_only_taken_when_they_clean() {
        assert_eq!(accept_cleaned("um so the aff", "\"So, the aff.\""), "So, the aff.");
        assert_eq!(accept_cleaned("um so the aff", ""), "um so the aff");
        assert_eq!(accept_cleaned("short", &"x".repeat(60)), "short");
        let u = cleanup_user(" hello there ", "Before text", &["Smith".into()]);
        assert_eq!(u, "Names in play: Smith\nText just before the cursor: \"Before text\"\nDictated: hello there");
        assert_eq!(cleanup_user("x", "  ", &[]), "Dictated: x");
    }

    #[test]
    fn names_come_from_near_the_cursor_and_the_tags() {
        use crate::model::{Doc, Kind, Para};
        let d = Doc::new(vec![Para::text_para(Kind::Tag, "Kissinger says deterrence holds"), Para::text_para(Kind::Normal, "then Waltz argued the opposite")]);
        let n = names_near(&d, 1);
        assert!(n.contains(&"Kissinger".to_string()) && n.contains(&"Waltz".to_string()));
        assert!(!n.contains(&"then".to_string()));
    }
}
