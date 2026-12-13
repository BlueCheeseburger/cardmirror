//! The short cite a debater says out loud, from a full cite line
//! (`flow-cite.ts`): "Cutler & Klarnet '26". The cell a sent card lands in
//! reads "Tag — Smith '24".

use regex::Regex;
use std::sync::OnceLock;

struct Res {
    honorific: Regex,
    postnominal: Regex,
    year: Regex,
    marker: Regex,
    reference: Regex,
    dashed: Regex,
    al: Regex,
    particle: Regex,
}

fn res() -> &'static Res {
    static R: OnceLock<Res> = OnceLock::new();
    R.get_or_init(|| {
        let r = |s: &str| Regex::new(s).unwrap();
        Res {
            honorific: r(r"(?i)^(dr|prof|professor|mr|mrs|ms|mx|sir|rev|hon|amb|gen|col|capt|lt|sen|rep|judge)\.?$"),
            postnominal: r(r"(?i)^(phd|ph\.d|jd|j\.d|md|m\.d|mba|ma|ba|bs|msc|llm|ll\.m|esq|cpa|cfp)\.?,?$"),
            year: r(r"(?i)^['’‘]?([0-9]{1,4}([/-][0-9]{1,2})?|[0-9]k)$"),
            marker: r(r"^<<.*>>$"),
            reference: r(r"(?i)FOR REFERENCE"),
            dashed: r(r"^(.{1,60}?)\s+[—–]\s+\S"),
            al: r(r"(?i)^al\.?,?$"),
            particle: r(r"(?i)^(van|von|der|den|de|del|della|di|da|du|la|le|el|al|bin|ibn|st\.?)$"),
        }
    })
}

/// The last name of a run of names, with its particles ("van der Berg").
fn surname(tokens: &[&str]) -> String {
    let clean: Vec<&str> = tokens.iter().map(|t| t.trim_end_matches(['.', ',', ';'])).filter(|t| !t.is_empty()).collect();
    let Some(mut start) = clean.len().checked_sub(1) else { return String::new() };
    while start > 0 && res().particle.is_match(clean[start - 1]) {
        start -= 1;
    }
    clean[start..].join(" ")
}

/// Best-effort short cite; empty when there is nothing usable.
pub fn short_cite(full: &str) -> String {
    let re = res();
    let tidy = full.replace(['’', '‘'], "'").split_whitespace().collect::<Vec<_>>().join(" ");
    let raw = tidy.trim_start_matches(|c: char| c.is_whitespace() || ",;:.-–—".contains(c));
    if raw.is_empty() || re.marker.is_match(raw) || re.reference.is_match(raw) {
        return String::new();
    }
    // "Rather 26 — Dan Rather. …": what's before the dash is the short cite.
    if let Some(m) = re.dashed.captures(raw) {
        let head = &m[1];
        if head.chars().any(|c| c.is_ascii_digit()) && !head.contains(['[', '(', ',']) {
            return head.trim().to_string();
        }
    }
    let cut = raw.find(['[', '(', ',']).filter(|i| *i > 0).or_else(|| {
        // The TS takes each delimiter's first spot past 0.
        raw.char_indices().skip(1).find(|(i, c)| "[(,".contains(*c) && raw.find(*c) == Some(*i)).map(|(i, _)| i)
    });
    let head = cut.map_or(raw, |i| &raw[..i]).trim().trim_end_matches(|c: char| c.is_whitespace() || ";:,.".contains(c));
    let mut tokens: Vec<&str> = head.split(' ').filter(|t| !t.is_empty() && !re.honorific.is_match(t) && !re.postnominal.is_match(t)).collect();
    if tokens.is_empty() {
        return String::new();
    }
    let trim = |t: &str| t.trim_end_matches(['.', ',', ';']).to_string();
    let mut year = String::new();
    if tokens.last().is_some_and(|t| re.year.is_match(&trim(t))) {
        year = trim(tokens.pop().unwrap());
    }
    let et_al = (0..tokens.len()).find(|&i| tokens[i].eq_ignore_ascii_case("et") && tokens.get(i + 1).is_some_and(|t| re.al.is_match(t)));
    if let Some(i) = et_al {
        tokens.truncate(i);
    }
    let name = match tokens.iter().position(|t| *t == "&" || t.eq_ignore_ascii_case("and")) {
        Some(j) if j > 0 && j + 1 < tokens.len() => format!("{} & {}", surname(&tokens[..j]), surname(&tokens[j + 1..])),
        _ => surname(&tokens),
    };
    // With no year and no delimiter it's only prose, not a cite head.
    if name.is_empty() || (year.is_empty() && cut.is_none()) {
        return String::new();
    }
    let mut out = name;
    if et_al.is_some() {
        out.push_str(" et al.");
    }
    if !year.is_empty() {
        out.push_str(if year.starts_with('\'') { " " } else { " '" });
        out.push_str(&year);
    }
    out
}
