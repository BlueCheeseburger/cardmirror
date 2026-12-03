//! Clod, the persona for the AI "thinking…" indicator (`clod.ts`): while a
//! model composes a reply, the placeholder cycles through time-of-day
//! activities ("Clod is making toast…") instead of a plain "Thinking…".

use regex::Regex;

pub use crate::clod_data::{BY_TIME, HOLIDAYS};

pub const PERIODS: [&str; 4] = ["morning", "day", "evening", "night"];

/// Start and end hour (0-23) of each period; a period may cross midnight.
pub type Ranges = [(u32, u32); 4];

pub const DEFAULT_RANGES: Ranges = [(5, 9), (9, 20), (20, 23), (23, 5)];

/// The built-in pool for a period ("morning", …).
pub fn builtin(period: &str) -> &'static [&'static str] {
    BY_TIME.iter().find(|(k, _)| *k == period).map(|(_, v)| *v).unwrap_or(&[])
}

/// Which period an hour falls in (`currentClodPeriod`).
pub fn current_period(r: &Ranges, hour: u32) -> usize {
    for (i, &(start, end)) in r.iter().enumerate() {
        let hit = if start > end { hour >= start || hour < end } else { hour >= start && hour < end };
        if hit {
            return i;
        }
    }
    1
}

/// Today's holiday key, if it's on the list (`getCurrentHoliday`).
pub fn holiday(month: u32, day: u32) -> Option<&'static str> {
    match (month, day) {
        (1, 1) => Some("new_years"),
        (2, 2) => Some("groundhog"),
        (2, 14) => Some("valentines"),
        (2, 29) => Some("leapday"),
        (3, 14) => Some("piday"),
        (4, 22) => Some("earthday"),
        (10, 31) => Some("halloween"),
        (12, 25) => Some("christmas"),
        _ => None,
    }
}

/// The pool for this moment (`activitiesForNow`): a holiday replaces the day
/// pool; a non-empty custom list replaces the built-in one for its period.
pub fn activities_for_now(custom: &[Vec<String>; 4], ranges: &Ranges, hour: u32, month: u32, day: u32) -> Vec<String> {
    let p = current_period(ranges, hour);
    if p == 1 {
        if let Some(h) = holiday(month, day) {
            if let Some((_, v)) = HOLIDAYS.iter().find(|(k, _)| *k == h) {
                return v.iter().map(|s| s.to_string()).collect();
            }
        }
    }
    if !custom[p].is_empty() {
        return custom[p].clone();
    }
    builtin(PERIODS[p]).iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Pronouns {
    pub subject: String,
    pub object: String,
    pub possessive: String,
    pub reflexive: String,
}

impl Default for Pronouns {
    fn default() -> Self {
        preset("he")
    }
}

/// `PRONOUN_PRESETS` ("he", "she", "they", "it"; anything else is "he").
pub fn preset(k: &str) -> Pronouns {
    let (s, o, p, r) = match k {
        "she" => ("she", "her", "her", "herself"),
        "they" => ("they", "them", "their", "themself"),
        "it" => ("it", "it", "its", "itself"),
        _ => ("he", "him", "his", "himself"),
    };
    Pronouns { subject: s.into(), object: o.into(), possessive: p.into(), reflexive: r.into() }
}

/// `personalizeActivity`: swap the canonical Clod name and "he" words for
/// the configured persona's, on whole words only.
pub fn personalize(text: &str, name: &str, pr: &Pronouns) -> String {
    let base = preset("he");
    let mut out = text.to_string();
    let swap = |out: String, from: &str, to: &str| Regex::new(&format!(r"\b{from}\b")).unwrap().replace_all(&out, regex::NoExpand(to)).into_owned();
    // Longer words first, so "himself" goes before "him".
    if pr.reflexive != base.reflexive {
        out = swap(out, "himself", &pr.reflexive);
    }
    if pr.object != base.object {
        out = swap(out, "him", &pr.object);
    }
    if pr.possessive != base.possessive {
        out = swap(out, "his", &pr.possessive);
    }
    if pr.subject != base.subject {
        out = swap(out, "he", &pr.subject);
    }
    if name != "Clod" && !name.is_empty() {
        out = swap(out, "Clod", name);
    }
    out
}

/// `inFlightLine`: the one-line narration of an in-flight step from a gerund phrase.
pub fn in_flight_line(gerund: &str, enabled: bool, name: &str) -> String {
    if enabled {
        let n = name.trim();
        format!("{} is {gerund}\u{2026}", if n.is_empty() { "Clod" } else { n })
    } else {
        let mut c = gerund.chars();
        match c.next() {
            Some(f) => format!("{}{}\u{2026}", f.to_uppercase(), c.as_str()),
            None => "\u{2026}".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_period_follows_the_hour_across_midnight() {
        let r = DEFAULT_RANGES;
        assert_eq!([6, 12, 21, 23, 2, 4, 5].map(|h| current_period(&r, h)), [0, 1, 2, 3, 3, 3, 0]);
    }

    #[test]
    fn holidays_replace_only_the_day_pool_and_custom_lists_replace_the_builtin() {
        let none: [Vec<String>; 4] = Default::default();
        assert_eq!(activities_for_now(&none, &DEFAULT_RANGES, 12, 10, 31).len(), HOLIDAYS.iter().find(|(k, _)| *k == "halloween").unwrap().1.len());
        assert_eq!(activities_for_now(&none, &DEFAULT_RANGES, 6, 10, 31).len(), builtin("morning").len());
        let mut custom: [Vec<String>; 4] = Default::default();
        custom[0] = vec!["Clod is custom\u{2026}".into()];
        assert_eq!(activities_for_now(&custom, &DEFAULT_RANGES, 6, 5, 5), vec!["Clod is custom\u{2026}".to_string()]);
        assert!(builtin("day").len() > 100 && builtin("morning")[0].starts_with("Clod is"));
        assert_eq!(holiday(3, 14), Some("piday"));
        assert_eq!(holiday(3, 15), None);
    }

    #[test]
    fn the_persona_swaps_whole_words_only() {
        let t = "Clod is brushing his teeth and watching him, with history and shimmer, himself, he knows";
        assert_eq!(personalize(t, "Clod", &preset("he")), t);
        let she = personalize(t, "Mo", &preset("she"));
        assert_eq!(she, "Mo is brushing her teeth and watching her, with history and shimmer, herself, she knows");
        let they = personalize("Clod is making his toast", "Clod", &preset("they"));
        assert_eq!(they, "Clod is making their toast");
    }

    #[test]
    fn the_in_flight_line() {
        assert_eq!(in_flight_line("formatting the cite", true, " Mo "), "Mo is formatting the cite\u{2026}");
        assert_eq!(in_flight_line("formatting the cite", true, ""), "Clod is formatting the cite\u{2026}");
        assert_eq!(in_flight_line("formatting the cite", false, "Mo"), "Formatting the cite\u{2026}");
    }
}
