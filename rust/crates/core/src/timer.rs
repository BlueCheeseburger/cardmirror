//! The speech and prep timer (`timer-state.ts`, `timer-pace.ts`,
//! `parseTimeInput` and `markerLabel`). Times are epoch milliseconds passed
//! in by the caller, so the state is plain data that survives a restart.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Speech,
    AffPrep,
    NegPrep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    pub mode: Mode,
    pub running: bool,
    /// When the current run began (epoch ms).
    pub running_since: Option<i64>,
    pub speech_base_ms: i64,
    pub aff_base_ms: i64,
    pub neg_base_ms: i64,
    pub prep_total_ms: i64,
    pub visible: bool,
    pub popped_out: bool,
    /// The mode whose clock ran out; cleared only by re-arming.
    pub expired: Option<Mode>,
    /// The speech clock is counting up.
    pub stopwatch: bool,
    pub stopwatch_base_ms: i64,
    /// The length the speech clock was last armed with.
    pub speech_total_ms: i64,
}

const DEFAULT_PREP_MS: i64 = 10 * 60 * 1000;

impl Default for Timer {
    fn default() -> Self {
        Timer {
            mode: Mode::Speech,
            running: false,
            running_since: None,
            speech_base_ms: 0,
            aff_base_ms: DEFAULT_PREP_MS,
            neg_base_ms: DEFAULT_PREP_MS,
            prep_total_ms: DEFAULT_PREP_MS,
            visible: false,
            popped_out: false,
            expired: None,
            stopwatch: false,
            stopwatch_base_ms: 0,
            speech_total_ms: 0,
        }
    }
}

impl Timer {
    pub fn is_stopwatch(&self) -> bool {
        self.mode == Mode::Speech && self.stopwatch
    }

    fn base(&self, m: Mode) -> i64 {
        match m {
            Mode::Speech => self.speech_base_ms,
            Mode::AffPrep => self.aff_base_ms,
            Mode::NegPrep => self.neg_base_ms,
        }
    }

    fn elapsed(&self, now: i64) -> i64 {
        match (self.running, self.running_since) {
            (true, Some(t)) => (now - t).max(0),
            _ => 0,
        }
    }

    /// `getVisibleRemainingMs` (the elapsed time while counting up).
    pub fn visible_ms(&self, now: i64) -> i64 {
        if self.is_stopwatch() {
            return self.stopwatch_base_ms + self.elapsed(now);
        }
        (self.base(self.mode) - self.elapsed(now)).max(0)
    }

    /// `getPrepRemainingMs`.
    pub fn prep_ms(&self, aff: bool, now: i64) -> i64 {
        let base = if aff { self.aff_base_ms } else { self.neg_base_ms };
        let active = self.mode == if aff { Mode::AffPrep } else { Mode::NegPrep };
        if active { (base - self.elapsed(now)).max(0) } else { base }
    }

    /// `startTimer`: a speech clock at 0:00 counts up; a spent prep clock
    /// stays put.
    pub fn start(&mut self, now: i64) {
        if self.running {
            return;
        }
        if self.mode == Mode::Speech && (self.stopwatch || self.speech_base_ms <= 0) {
            if !self.stopwatch {
                self.stopwatch_base_ms = 0;
            }
            self.stopwatch = true;
            self.running = true;
            self.running_since = Some(now);
            return;
        }
        if self.base(self.mode) <= 0 {
            return;
        }
        self.running = true;
        self.running_since = Some(now);
    }

    pub fn pause(&mut self, now: i64) {
        if !self.running {
            return;
        }
        let el = self.elapsed(now);
        self.running = false;
        self.running_since = None;
        if self.is_stopwatch() {
            self.stopwatch_base_ms += el;
            return;
        }
        match self.mode {
            Mode::AffPrep => self.aff_base_ms = (self.aff_base_ms - el).max(0),
            Mode::NegPrep => self.neg_base_ms = (self.neg_base_ms - el).max(0),
            Mode::Speech => self.speech_base_ms = (self.speech_base_ms - el).max(0),
        }
    }

    pub fn toggle(&mut self, now: i64) {
        if self.running { self.pause(now) } else { self.start(now) }
    }

    /// `markTimerExpired`, called each tick.
    pub fn check_expired(&mut self, now: i64) {
        if !self.is_stopwatch() && self.running && self.expired != Some(self.mode) && self.visible_ms(now) <= 0 {
            self.expired = Some(self.mode);
        }
    }

    pub fn reset(&mut self, prep_total_ms: i64) {
        *self = Timer { visible: self.visible, popped_out: self.popped_out, prep_total_ms, aff_base_ms: prep_total_ms, neg_base_ms: prep_total_ms, ..Timer::default() };
    }

    /// `loadSpeechPreset`, paused.
    pub fn load_preset(&mut self, minutes: f64, now: i64) {
        if self.running {
            self.pause(now);
        }
        let ms = (minutes * 60_000.0).max(0.0).floor() as i64;
        self.mode = Mode::Speech;
        self.speech_base_ms = ms;
        self.speech_total_ms = ms;
        self.expired = None;
        self.stopwatch = false;
        self.stopwatch_base_ms = 0;
    }

    /// `selectMode`.
    pub fn select(&mut self, m: Mode, now: i64) {
        if self.mode == m {
            return;
        }
        if self.running {
            self.pause(now);
        }
        self.mode = m;
    }

    /// `setActiveRemainingMs` (a typed time); no-op while running.
    pub fn set_active_ms(&mut self, ms: i64) {
        if self.running {
            return;
        }
        let v = ms.max(0);
        self.expired = None;
        match self.mode {
            Mode::AffPrep => self.aff_base_ms = v,
            Mode::NegPrep => self.neg_base_ms = v,
            Mode::Speech => {
                self.speech_base_ms = v;
                self.speech_total_ms = v;
                self.stopwatch = false;
                self.stopwatch_base_ms = 0;
            }
        }
    }

    /// `setTimerVisible`: hiding pauses the clock and retracts the pop-out.
    pub fn set_visible(&mut self, v: bool, now: i64) {
        if !v {
            self.pause(now);
            self.popped_out = false;
        }
        self.visible = v;
    }

    /// `speechCountdownRunning`.
    pub fn speech_countdown_running(&self) -> bool {
        self.running && self.mode == Mode::Speech && !self.is_stopwatch()
    }

    /// `speechClockStarted`: running, or paused part-way through.
    pub fn speech_started(&self, now: i64) -> bool {
        if self.mode != Mode::Speech || self.is_stopwatch() {
            return false;
        }
        self.running || (self.speech_total_ms > 0 && self.visible_ms(now) < self.speech_total_ms)
    }

    /// The display flashes in the second below each alert point.
    pub fn in_flash_window(&self, now: i64, alert_secs: &[u32]) -> bool {
        let v = self.visible_ms(now);
        self.running && !self.is_stopwatch() && v > 0 && alert_secs.iter().any(|&s| {
            let t = s as i64 * 1000;
            v <= t && v > t - 1000
        })
    }

    /// `markerLabel`: "Marked at 2:15" while the speech clock runs.
    pub fn marker_elapsed(&self, now: i64) -> Option<String> {
        if self.mode == Mode::Speech && self.running && (self.stopwatch || self.speech_total_ms > 0) {
            let v = self.visible_ms(now);
            let el = if self.stopwatch { v } else { self.speech_total_ms - v };
            let s = (el / 1000).max(0);
            return Some(format!("Marked at {}:{:02}", s / 60, s % 60));
        }
        None
    }
}

/// What each speech preset is for (`TIMER_PRESET_NAMES`).
pub const PRESET_NAMES: [&str; 4] = ["Cross-ex", "Rebuttal", "Constructive", "Preset 4"];

impl Timer {
    /// Whether the speech clock holds the first preset, Cross-ex
    /// (`isCrossExClock`): the reading bar sits that one out.
    pub fn is_cross_ex(&self, presets: &[f64]) -> bool {
        let Some(&first) = presets.first().filter(|m| **m > 0.0) else { return false };
        self.mode == Mode::Speech && !self.is_stopwatch() && self.speech_total_ms == (first * 60_000.0).floor() as i64
    }

    /// The fields everyone in a shared timer has in common
    /// (`SHARED_TIMER_FIELDS`), in the Electron app's format.
    pub fn shared_json(&self) -> serde_json::Value {
        let name = |m: Mode| match m {
            Mode::Speech => "speech",
            Mode::AffPrep => "affPrep",
            Mode::NegPrep => "negPrep",
        };
        serde_json::json!({
            "mode": name(self.mode),
            "running": self.running,
            "runningSince": self.running_since,
            "speechBaseRemainingMs": self.speech_base_ms,
            "affPrepBaseRemainingMs": self.aff_base_ms,
            "negPrepBaseRemainingMs": self.neg_base_ms,
            "expiredMode": self.expired.map(name),
            "stopwatch": self.stopwatch,
            "speechStopwatchBaseMs": self.stopwatch_base_ms,
            "speechTotalMs": self.speech_total_ms,
        })
    }

    /// Whether a press changed anything that is shared. The clock running out
    /// alone doesn't count: every machine marks its own.
    pub fn shared_changed(&self, was: &Timer) -> bool {
        let strip = |t: &Timer| Timer { expired: None, ..t.clone() }.shared_json();
        strip(self) != strip(was)
    }

    /// Take on a partner's shared fields. A running clock was sent as
    /// "running since" on their clock: a live update keeps the time it had
    /// run, one caught up on later trusts the clocks (`localizeFields`).
    pub fn apply_shared(&mut self, v: &serde_json::Value, sent_at: i64, now: i64) {
        let mode = |v: &serde_json::Value| match v.as_str() {
            Some("affPrep") => Some(Mode::AffPrep),
            Some("negPrep") => Some(Mode::NegPrep),
            Some("speech") => Some(Mode::Speech),
            _ => None,
        };
        let int = |k: &str, or: i64| v[k].as_f64().map_or(or, |x| x as i64);
        self.mode = mode(&v["mode"]).unwrap_or(self.mode);
        self.running = v["running"].as_bool().unwrap_or(false);
        self.running_since = v["runningSince"].as_f64().map(|x| x as i64);
        self.speech_base_ms = int("speechBaseRemainingMs", self.speech_base_ms);
        self.aff_base_ms = int("affPrepBaseRemainingMs", self.aff_base_ms);
        self.neg_base_ms = int("negPrepBaseRemainingMs", self.neg_base_ms);
        self.expired = mode(&v["expiredMode"]);
        self.stopwatch = v["stopwatch"].as_bool().unwrap_or(false);
        self.stopwatch_base_ms = int("speechStopwatchBaseMs", 0);
        self.speech_total_ms = int("speechTotalMs", self.speech_total_ms);
        if let (true, Some(since)) = (self.running, self.running_since) {
            let age = now - sent_at;
            self.running_since = Some(if (0..=5000).contains(&age) { now - (sent_at - since).max(0) } else { since.min(now) });
        }
    }
}

/// `formatMs`: countdowns round up, a count-up rounds down.
pub fn format_ms(ms: i64, up: bool) -> String {
    let ms = ms.max(0);
    let s = if up { ms / 1000 } else { (ms + 999) / 1000 };
    format!("{}:{:02}", s / 60, s % 60)
}

/// `parseTimeInput`: `MM:SS`, or keypad digits (the last two are seconds).
pub fn parse_time(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Some((m, sec)) = t.split_once(':') {
        if m.is_empty() || !m.chars().all(|c| c.is_ascii_digit()) || sec.is_empty() || sec.len() > 2 || !sec.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (m, sec): (i64, i64) = (m.parse().ok()?, sec.parse().ok()?);
        return (sec < 60).then_some((m * 60 + sec) * 1000);
    }
    if !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (m, sec) = if t.len() <= 2 { ("0", t) } else { t.split_at(t.len() - 2) };
    Some((m.parse::<i64>().ok()? * 60 + sec.parse::<i64>().ok()?) * 1000)
}

/// Timer profiles (`timerProfiles`): speech presets in minutes, prep minutes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub speech_presets: Vec<f64>,
    pub prep_minutes: f64,
}

pub const PROFILES: [(&str, &str); 3] = [("college", "College"), ("highSchool", "High school"), ("pomodoro", "Pomodoro")];

pub fn default_profile(id: &str) -> Profile {
    match id {
        "highSchool" => Profile { speech_presets: vec![3.0, 5.0, 8.0, 10.0], prep_minutes: 8.0 },
        "pomodoro" => Profile { speech_presets: vec![25.0, 15.0, 5.0, 45.0], prep_minutes: 0.0 },
        _ => Profile { speech_presets: vec![3.0, 6.0, 9.0, 12.0], prep_minutes: 10.0 },
    }
}

// ---------- pace (`timer-pace.ts`) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    OnTime,
    TooSlow,
    TooFast,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::OnTime => "On time",
            Verdict::TooSlow => "Too slow",
            Verdict::TooFast => "Too fast",
        }
    }
}

pub fn pace_tolerance(need: f64) -> f64 {
    (need * 0.03).max(5.0)
}

/// `paceVerdict`: clock vs the time needed for what's left.
pub fn pace_verdict(clock: f64, need: f64) -> (Verdict, f64) {
    let d = clock - need;
    let tol = pace_tolerance(need);
    if d < -tol {
        (Verdict::TooSlow, d)
    } else if d > tol {
        (Verdict::TooFast, d)
    } else {
        (Verdict::OnTime, d)
    }
}

/// `paceHue`: green on pace, toward red behind, toward blue ahead.
pub fn pace_hue(delta: f64, need: f64) -> f64 {
    let tol = pace_tolerance(need);
    let full = (need * 0.15).max(20.0);
    let over = (delta.abs() - tol).max(0.0);
    let x = (over / (full - tol).max(1.0)).min(1.0);
    if delta < 0.0 { 130.0 - x * 130.0 } else { 130.0 + x * (215.0 - 130.0) }
}

/// `pacedNeedSec`: what's left, scaled so the whole doc fits the whole speech.
pub fn paced_need(need: f64, total: Option<f64>, speech_total: f64) -> f64 {
    match total {
        Some(t) if t > 0.0 && speech_total > 0.0 => need * speech_total / t,
        _ => need,
    }
}

/// A doc more than this many seconds longer than the speech is a masterfile.
pub const MASTERFILE_OVER_SEC: f64 = 180.0;

/// `expectedReadSec`: how far into the document's read time the reader
/// should be, or None (no length, or a masterfile).
pub fn expected_read_sec(clock: f64, total: f64, speech_total: f64) -> Option<f64> {
    if total <= 0.0 || (speech_total > 0.0 && total - speech_total > MASTERFILE_OVER_SEC) {
        return None;
    }
    let done = if speech_total > 0.0 { total * (speech_total - clock) / speech_total } else { total - clock };
    Some(done.clamp(0.0, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_clock_keeps_its_time_across_machines() {
        let mut a = Timer::default();
        a.load_preset(6.0, 0);
        assert!(!a.is_cross_ex(&[3.0, 6.0]) && a.is_cross_ex(&[6.0]));
        a.start(1_000);
        let sent = 11_000;
        // Their clock is 50 s ahead of ours... the time left is the same.
        let mut b = Timer::default();
        b.apply_shared(&a.shared_json(), sent, sent + 200);
        assert_eq!(b.visible_ms(sent + 200), a.visible_ms(sent));
        // Caught up on a minute later: the clocks are trusted.
        let mut c = Timer::default();
        c.apply_shared(&a.shared_json(), sent, sent + 60_000);
        assert_eq!(c.visible_ms(sent + 60_000), a.visible_ms(sent + 60_000));
        let mut d = a.clone();
        d.expired = Some(Mode::Speech);
        assert!(!d.shared_changed(&a));
        d.pause(5_000);
        assert!(d.shared_changed(&a));
    }


    #[test]
    fn countdown_stopwatch_and_prep() {
        let mut t = Timer::default();
        t.load_preset(6.0, 0);
        t.start(1000);
        assert_eq!(t.visible_ms(61_000), 300_000);
        assert_eq!(t.marker_elapsed(61_000).as_deref(), Some("Marked at 1:00"));
        t.pause(61_000);
        assert!(t.speech_started(70_000));
        t.select(Mode::AffPrep, 70_000);
        t.start(70_000);
        assert_eq!(t.prep_ms(true, 130_000), 540_000);
        assert_eq!(t.prep_ms(false, 130_000), 600_000);
        t.select(Mode::Speech, 130_000);
        assert_eq!(t.aff_base_ms, 540_000);
        assert_eq!(t.visible_ms(130_000), 300_000);
        // Run out, latch red, pause, count overtime up.
        t.start(0);
        t.check_expired(400_000);
        assert_eq!(t.expired, Some(Mode::Speech));
        t.pause(400_000);
        t.start(400_000);
        assert!(t.is_stopwatch());
        assert_eq!(format_ms(t.visible_ms(401_500), true), "0:01");
        t.reset(480_000);
        assert_eq!((t.expired, t.aff_base_ms, t.stopwatch), (None, 480_000, false));
        t.start(0);
        assert!(t.is_stopwatch(), "a reset speech clock counts up");
        assert_eq!(format_ms(1, false), "0:01");
    }

    #[test]
    fn typed_times_and_flash() {
        assert_eq!(parse_time("8:00"), Some(480_000));
        assert_eq!(parse_time("800"), Some(480_000));
        assert_eq!(parse_time("130"), Some(90_000));
        assert_eq!(parse_time("90"), Some(90_000));
        assert_eq!(parse_time("1:75"), None);
        assert_eq!(parse_time("x"), None);
        let mut t = Timer::default();
        t.set_active_ms(10_000);
        t.start(0);
        assert!(t.in_flash_window(5_500, &[5, 3, 1]));
        assert!(!t.in_flash_window(4_000, &[5, 3, 1]));
    }

    #[test]
    fn pace() {
        assert_eq!(pace_verdict(100.0, 100.0).0, Verdict::OnTime);
        assert_eq!(pace_verdict(80.0, 100.0).0, Verdict::TooSlow);
        assert!((pace_hue(0.0, 100.0) - 130.0).abs() < 1e-9);
        assert_eq!(expected_read_sec(180.0, 360.0, 360.0), Some(180.0));
        assert_eq!(expected_read_sec(0.0, 900.0, 360.0), None, "masterfile");
        assert_eq!(paced_need(60.0, Some(120.0), 240.0), 120.0);
    }
}
