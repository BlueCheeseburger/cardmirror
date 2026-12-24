//! Cites formatted by the downloadable local model (`local-cite.ts`). The
//! model writes the cite; this does what is better done exactly: the URL is
//! copied from the input, honorifics are dropped from the authors, a cite
//! from the last month gets a month/day date, and a reply naming an author
//! or year the input never had is refused, leaving the cite untouched.
//!
//! There are two models. The first (adapter 1) writes one line and is
//! finished by `finish_first`; it stays in use until the update to the
//! current one (adapter 3), which writes the cloud models' marked block, is
//! downloaded.

use std::sync::OnceLock;

use regex::Regex;

use crate::aicite::AiCite;
use crate::authorsearch::fold as fold_accents;

/// The instruction the first model was trained under: part of the model, not
/// a place to add rules.
pub const FIRST_PROMPT: &str = "Rewrite the debate citation in the standard format: Full Name YY, qualifications, \"Title,\" publication, date, URL. Use only text that is in the citation.";

struct Rules {
    honorific: Regex,
    suffix: Regex,
    particle: Regex,
    org: Regex,
    url: Regex,
    et_al: Regex,
    line: Regex,
    date: Regex,
    amp: Regex,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    let re = |s: &str| Regex::new(s).unwrap();
    R.get_or_init(|| Rules {
        honorific: re(r"(?i)^(?:dr|prof|professor|mr|mrs|ms|sen|rep|gen|lt|col|adm|amb|hon|sir|rev)\.?\s+"),
        suffix: re(r"(?i)^(jr\.?|sr\.?|ii|iii|iv|ph\.?d\.?|m\.?d\.?|j\.?d\.?|esq\.?)$"),
        particle: re(r"(?i)^(van|von|de|del|della|der|den|di|da|dos|du|la|le|bin|ibn|al|el|ter|ten|st\.?)$"),
        org: re(r"(?i)\b(office|department|dept|institute|institution|university|college|center|centre|council|committee|commission|board|agency|association|foundation|bank|news|times|post|press|group|staff|editorial|administration|bureau|ministry|service|society|network|project|initiative|corporation|company|inc|llc|house|senate|congress|government|organization|organisation|fund|union|forum|program|programme|team|journal|review|magazine|tribune|reuters|bloomberg|politico|economist|guardian|brookings|rand|csis|cbo|gao|crs|nato|oecd|imf|who|un)\b"),
        url: re(r#"(?i)\bhttps?://[^\s<>"'”’\])}]+|\bdoi:\s*10\.\d{4,9}/[^\s<>"'”’\])}]+|\b10\.\d{4,9}/[^\s<>"'”’\])}]+"#),
        et_al: re(r"(?i)\s+et\.? ?al\.?$"),
        line: re(r"^(.+?) (\d{4}|\d{1,2}), (.+)$"),
        date: re(r"(\d{1,2})/(\d{1,2})/(\d{4}|\d{2})"),
        amp: re(r"\s+&\s+"),
    })
}

/// Where the marked surname starts in a name (bytes): the last word that
/// isn't a suffix, back over particles. An organization is marked whole.
fn surname_start(name: &str) -> usize {
    let r = rules();
    if r.org.is_match(name) {
        return 0;
    }
    let words: Vec<&str> = name.split(' ').collect();
    let mut i = words.len() - 1;
    while i > 0 && r.suffix.is_match(words[i]) {
        i -= 1;
    }
    while i > 0 && r.particle.is_match(words[i - 1]) {
        i -= 1;
    }
    if i > 0 { words[..i].join(" ").len() + 1 } else { 0 }
}

fn drop_honorifics(name: &str) -> String {
    let mut s = name.trim();
    // Only while a whole name is left behind it.
    while let Some(m) = rules().honorific.find(s).filter(|m| s[m.end()..].trim().contains(char::is_whitespace)) {
        s = s[m.end()..].trim_start();
    }
    s.to_string()
}

fn fold(s: &str) -> String {
    fold_accents(s).split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The year is visible in the input, as four digits or two ('26, 3/26/26).
fn year_in_input(y: i32, raw: &str) -> bool {
    if raw.contains(&y.to_string()) {
        return true;
    }
    let yy = format!("{:02}", y % 100);
    raw.split(|c: char| !c.is_ascii_digit()).any(|w| w == yy)
}

/// URLs and DOIs copied straight from the input.
pub fn urls_in(raw: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for m in rules().url.find_iter(raw) {
        let u = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if !found.iter().any(|f| f.contains(u) || u.contains(f.as_str())) {
            found.push(u.into());
        }
    }
    found
}

/// Month/day for something published within the last month, else the year as
/// the model wrote it. Dates are (y, m, d).
pub fn short_date(date: (i32, u32, u32), now: (i32, u32, u32), year: &str) -> String {
    let month_ago = if now.1 == 1 { (now.0 - 1, 12, now.2) } else { (now.0, now.1 - 1, now.2) };
    if date >= month_ago && date <= now { format!("{}/{}", date.1, date.2) } else { year.into() }
}

/// The last full date in the cite's body, when it agrees with the lead's year.
fn body_date(body: &str, y: i32) -> Option<(i32, u32, u32)> {
    rules()
        .date
        .captures_iter(body)
        .filter(|c| {
            let m = c.get(0).unwrap();
            let edge = |ch: Option<char>| !ch.is_some_and(|c| c.is_ascii_digit() || c == '/');
            edge(body[..m.start()].chars().next_back()) && edge(body[m.end()..].chars().next())
        })
        .filter_map(|c| {
            let n = |i: usize| c[i].parse::<i32>().ok();
            let yr = if c[3].len() == 4 { n(3)? } else { y.div_euclid(100) * 100 + n(3)? };
            let (m, d) = (n(1)? as u32, n(2)? as u32);
            (yr == y && (1000..=2999).contains(&yr) && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((yr, m, d))
        })
        .last()
}

/// The input's own URL in the cite: one is copied over whatever was typed;
/// with none, a URL in the reply is an invention; with several, left alone.
fn restore_url(body: &str, raw: &str) -> String {
    let source = urls_in(raw);
    let typed: Vec<std::ops::Range<usize>> = rules().url.find_iter(body).map(|m| m.range()).collect();
    match source.as_slice() {
        [] => {
            let mut out = body.to_string();
            for r in &typed {
                out = out.replace(&body[r.clone()], "");
            }
            let out = out.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';').to_string();
            Regex::new(r",\s*,").unwrap().replace_all(&out, ",").into_owned()
        }
        [url] => match typed.last() {
            None => format!("{}, {url}", body.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.'))),
            Some(r) => format!("{}{url}{}", &body[..r.start], &body[r.end..]),
        },
        _ => body.into(),
    }
}

/// Check and finish the first model's cite (`finishLocalCite`), with the parts to
/// mark. `now` is (year, month, day).
pub fn finish_first(raw: &str, reply: &str, now: (i32, u32, u32)) -> Result<AiCite, String> {
    const REFUSED: &str = "The local cite model could not format this cite";
    let r = rules();
    let bad = || format!("{REFUSED}.");
    let line = reply.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).ok_or_else(bad)?;
    let m = r.line.captures(&line).ok_or_else(bad)?;
    let year = &m[2];
    let et_al = r.et_al.is_match(&m[1]);
    let lead = r.et_al.replace(&m[1], "").into_owned();
    let authors: Vec<String> = r.amp.split(&lead).map(drop_honorifics).filter(|a| !a.is_empty()).collect();
    let first = authors.first().ok_or_else(bad)?;
    let folded = format!(" {} ", fold(raw));
    for a in &authors {
        let surname = fold(&a[surname_start(a)..]);
        if !surname.is_empty() && !folded.contains(&format!(" {surname} ")) {
            return Err(format!("{REFUSED}: it named an author (\"{a}\") that is not in the selected text."));
        }
    }
    // Two digits are this century unless that would be the future.
    let mut y: i32 = year.parse().map_err(|_| bad())?;
    if year.len() < 4 {
        y += now.0 / 100 * 100;
        if y > now.0 + 1 {
            y -= 100;
        }
    }
    if !year_in_input(y, raw) {
        return Err(format!("{REFUSED}: it gave a year ({y}) that is not in the selected text."));
    }
    let body = restore_url(&m[3], raw);
    let short = body_date(&body, y).map_or_else(|| year.to_string(), |d| short_date(d, now, year));
    let names = format!("{}{}", authors.join(" & "), if et_al { " et al." } else { "" });
    let tokens = match authors.as_slice() {
        [a, b] if !et_al => vec![format!("{} & ", &a[surname_start(a)..]), format!("{} {short}", &b[surname_start(b)..])],
        _ => vec![format!("{names} {short}")[surname_start(first)..].to_string()],
    };
    Ok(AiCite { cite: format!("{names} {short}, {body}"), tokens })
}

// ---------- the current model ----------

/// The instruction the current model was trained under.
pub const PROMPT: &str = r#"Today's date is {DATE}.
Reformat the citation into standard debate house style and list F8 mark tokens:

[[CITE]]
FirstName LastName ShortDate, qualifications, "Title," Publication, vol./no./pp., MM/DD/YYYY, URL
[[TOKENS]]
Lastname ShortDate
[[END]]

Rules:
- ShortDate: m/d if published within 30 days of today (same year); yyyy if before 1950; y for 2001-2009; yy otherwise; No Date if undated.
- Authors: drop honorifics (Dr./Prof.); use "&" for 2 authors ("Last1 & " and "Last2 Date" tokens) and "et al." for 3+ ("Last1 et al. Date"); mark organization names whole. Copy every name and initial verbatim from input. Do not repeat the lead author's name in qualifications.
- Normalize full dates to MM/DD/YYYY (keep month-only/season/year as given; never invent days). Place date after publication, keep access dates before URL, keep editorial notes, and strip debate bracket shells and trailing cutter initials.
- Quote the full title verbatim (fix ALL-CAPS; preserve acronyms). Translate non-English titles/venues/quals to English. Keep URL/DOI verbatim at the end. Never drop or invent facts."#;

const REFUSED: &str = "The local cite model could not format this cite";

fn re(cell: &'static OnceLock<Regex>, s: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(s).unwrap())
}

/// A pattern compiled once.
macro_rules! rx {
    ($s:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        re(&R, $s)
    }};
}

const LINK: &str = r#"(?i)(?-u:\b)https?://[^\s<>"'”’\]}]+|(?-u:\b)doi:\s*10\.[0-9]{4,9}/[^\s<>"'”’\]\},;]+|(?-u:\b)10\.[0-9]{4,9}/[^\s<>"'”’\]\},;]+"#;

fn links() -> &'static Regex {
    rx!(LINK)
}

/// What the model is given: entities decoded, quotes straightened, and the
/// invisible junk of PDFs and the clipboard taken out, line by line.
pub fn clean_input(raw: &str) -> String {
    let named = |m: &regex::Captures| {
        match m[1].to_ascii_lowercase().as_str() {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" | "ldquo" | "rdquo" => "\"",
            "apos" | "lsquo" | "rsquo" => "'",
            "nbsp" => " ",
            "ndash" => "–",
            "mdash" => "—",
            _ => "...",
        }
        .to_string()
    };
    let code = |m: &regex::Captures, base: u32| u32::from_str_radix(&m[1], base).ok().filter(|c| *c > 0).and_then(char::from_u32).map_or_else(|| m[0].to_string(), String::from);
    let s = rx!(r"(?i)&(amp|lt|gt|quot|apos|nbsp|ndash|mdash|lsquo|rsquo|ldquo|rdquo|hellip);").replace_all(raw, named);
    let s = rx!(r"&#([0-9]+);").replace_all(&s, |m: &regex::Captures| code(m, 10));
    let s = rx!(r"(?i)&#x([0-9a-f]+);").replace_all(&s, |m: &regex::Captures| code(m, 16));
    // A soft hyphen rejoins the word it split.
    let s = rx!(r"\x{AD}\s*").replace_all(&s, "");
    let s: String = s
        .chars()
        .filter(|c| !crate::aicite::is_invisible(*c))
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{A0}' | '\u{2009}' | '\u{202F}' => ' ',
            c => c,
        })
        .collect();
    s.split('\n').map(|l| rx!(r"[ \t]+").replace_all(l, " ").trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

fn strip_lead_honorifics(cite: &str) -> String {
    let Some(m) = rx!(r#"^([^,"“]+?)\s+([0-9]{1,2}/[0-9]{1,2}|[0-9]{1,2}|19[0-4][0-9]|No Date)(,\s*.*)$"#).captures(cite) else { return cite.into() };
    let et_al = rx!(r"(?i)\s+et\.?\s*al\.?$");
    let core = et_al.replace(&m[1], "");
    let parts: Vec<String> = core
        .split('&')
        .map(|p| {
            let mut p = p.trim();
            while let Some(h) = rx!(r"(?i)^(?:dr|prof|professor|mr|mrs|ms|sen|rep|gen|lt|col|adm|amb|hon|sir|rev)\.?\s+").find(p).filter(|h| p[h.end()..].trim().contains(char::is_whitespace)) {
                p = &p[h.end()..];
            }
            p.trim().to_string()
        })
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return cite.into();
    }
    format!("{}{} {}{}", parts.join(" & "), if et_al.is_match(&m[1]) { " et al." } else { "" }, &m[2], &m[3])
}

fn month(s: &str) -> u32 {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let s = s.to_ascii_lowercase();
    M.iter().position(|m| s.starts_with(m)).map_or(0, |i| i as u32 + 1)
}

fn mdy(m: u32, d: &str, y: &str, was: &str) -> String {
    let d: u32 = d.parse().unwrap_or(0);
    if (1..=12).contains(&m) && (1..=31).contains(&d) { format!("{m:02}/{d:02}/{y}") } else { was.into() }
}

/// Whether the characters beside a match keep it from being a date.
fn alone(s: &str, m: &regex::Match, also: &str) -> bool {
    let edge = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_digit() || also.contains(c));
    edge(s[..m.start()].chars().next_back()) && edge(s[m.end()..].chars().next())
}

fn dates_in(seg: &str) -> String {
    const MONTHS: &str = "january|february|march|april|may|june|july|august|september|october|november|december|sept|jan|feb|mar|apr|jun|jul|aug|sep|oct|nov|dec";
    const YEAR: &str = "(1[5-9][0-9]{2}|20[0-9]{2})";
    type C<'a> = regex::Captures<'a>;
    static A: OnceLock<Regex> = OnceLock::new();
    static B: OnceLock<Regex> = OnceLock::new();
    let a = A.get_or_init(|| Regex::new(&format!(r"(?i)(?-u:\b)(?:published:?\s+)?({MONTHS})\.?\s+([0-9]{{1,2}})(?:st|nd|rd|th)?,?\s+{YEAR}(?-u:\b)")).unwrap());
    let b = B.get_or_init(|| Regex::new(&format!(r"(?i)(?-u:\b)(?:published:?\s+)?([0-9]{{1,2}})(?:st|nd|rd|th)?\.?\s+({MONTHS})\.?,?\s+{YEAR}(?-u:\b)")).unwrap());
    let s = a.replace_all(seg, |m: &C| mdy(month(&m[1]), &m[2], &m[3], &m[0])).into_owned();
    // "No. 3 March 2019" is an issue number and a month, not March 3rd.
    let number = rx!(r"(?i)(?:(?-u:\b)(?:nos?|vol|volume|iss|issue|number|num|pp?|pages?|ch|chapter|part)|§)\.?\s*$");
    let s = b.replace_all(&s, |m: &C| if number.is_match(&s[..m.get(0).unwrap().start()]) { m[0].to_string() } else { mdy(month(&m[2]), &m[1], &m[3], &m[0]) }).into_owned();
    let n = |s: &str| s.parse().unwrap_or(0);
    let s = rx!(r"(?i)(?-u:\b)(?:published:?\s+)?(1[5-9][0-9]{2}|20[0-9]{2})-([0-9]{1,2})-([0-9]{1,2})(?-u:\b)").replace_all(&s, |m: &C| mdy(n(&m[2]), &m[3], &m[1], &m[0])).into_owned();
    let each = |s: &str, re: &Regex, also: &str| re.replace_all(s, |m: &C| if alone(s, &m.get(0).unwrap(), also) { mdy(n(&m[1]), &m[2], &m[3], &m[0]) } else { m[0].to_string() }).into_owned();
    let s = each(&s, rx!(r"([0-9]{1,2})-([0-9]{1,2})-(1[5-9][0-9]{2}|20[0-9]{2})"), "/-");
    let s = each(&s, rx!(r"([0-9]{1,2})/([0-9]{1,2})/(1[5-9][0-9]{2}|20[0-9]{2})"), "/");
    rx!(r"(?i)(?-u:\b)published:?\s+([0-9]{2}/[0-9]{2}/[0-9]{4}(?-u:\b))").replace_all(&s, "$1").into_owned()
}

/// Full dates as MM/DD/YYYY, outside quoted titles and links.
fn body_dates(cite: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for m in rx!(r#"(?i)"[^"]*"|“[^”]*”|https?://[^\s<>"')\]}]+"#).find_iter(cite) {
        out += &dates_in(&cite[at..m.start()]);
        out += m.as_str();
        at = m.end();
    }
    out + &dates_in(&cite[at..])
}

const ACRONYMS: &[&str] = &["NATO", "SSEE", "POLITICO", "UN", "EU", "UK", "US", "USA", "MIT", "IMF", "WTO", "WHO", "OECD", "GDP", "AI", "AGI", "LLM", "NSF", "NIH", "DARPA", "NASA", "DOD", "DOJ", "EPA", "FDA", "FTC", "SEC", "FED", "FBI", "CIA", "NSA", "CSIS", "RAND", "CNAS", "AEI", "CATO", "NBER", "MDPI", "IEEE", "ACM", "SSRN", "IPCC", "UNFCCC", "ASEAN", "BRICS", "CISA", "DHS", "GOP", "DNC", "RNC", "PAC", "LLC", "INC", "NGO", "CEO", "CFO", "CTO", "COO", "VP", "IDC", "UCLA", "NYU", "USC", "UNC", "UCSD", "UCSF", "LSE", "ETH", "CERN", "NDAA", "FISA", "CHIPS", "IRA", "NLRB", "OSHA", "FERC", "FCC", "FAA", "CDC", "CBO", "GAO", "CRS", "FDD", "ICJ", "ICC", "ECHR", "OSCE", "OPCW", "IAEA", "COVID", "HIV", "DNA", "RNA", "CRISPR", "STEM", "HVAC", "EV", "EVS", "LNG", "ESG", "DEI", "BBC", "CNN", "NPR", "PBS", "SBS", "FCW", "WSJ", "NYT", "FT", "AP", "AFP", "UPI", "ABC", "CBS", "NBC", "FOX", "MSNBC", "CNBC", "II", "III", "IV", "VI", "VII", "VIII", "IX", "XI", "XII", "USAID", "UNESCO", "UNICEF", "UNHCR", "FEMA", "NOAA", "NIST", "OMB", "OPM", "USTR", "CFPB", "FDIC", "FINRA", "NHTSA", "TSMC", "ASML", "NVIDIA", "AMD", "IBM", "HP", "GE", "GM", "OPEC", "PLA", "CCP", "PRC", "ROC", "DPRK", "ROK", "IDF", "UAE", "KSA", "ECB", "BOE", "OTCC", "PHD", "MD", "JD", "MBA"];
const MINOR: &[&str] = &["a", "an", "the", "and", "but", "or", "for", "nor", "on", "at", "to", "from", "by", "in", "of", "with", "as", "into", "over", "per", "vs", "via"];

fn letters(w: &str) -> String {
    w.chars().filter(char::is_ascii_alphabetic).collect()
}

/// Three shouted words in a row that aren't acronyms.
fn shouted(s: &str) -> bool {
    let mut run = 0;
    rx!(r"[A-Za-z][A-Za-z'.-]*").find_iter(s).any(|w| {
        let w = letters(w.as_str());
        run = if w.len() >= 4 && w == w.to_ascii_uppercase() && !ACRONYMS.contains(&w.as_str()) { run + 1 } else { 0 };
        run >= 3
    })
}

fn title_case(title: &str) -> String {
    let words: Vec<&str> = title.split(' ').collect();
    let acronym = |w: &str| {
        let b = letters(w).to_ascii_uppercase();
        b.len() >= 2 && ACRONYMS.contains(&b.as_str())
    };
    let part = |w: &str| {
        let mut c = w.chars();
        match c.next() {
            _ if acronym(w) => w.to_uppercase(),
            Some(f) => f.to_uppercase().chain(c.as_str().to_lowercase().chars()).collect(),
            None => String::new(),
        }
    };
    let one = |(i, w): (usize, &&str)| {
        if acronym(w) {
            return w.to_uppercase();
        }
        if w.contains('-') {
            return w.split('-').map(part).collect::<Vec<_>>().join("-");
        }
        let after = i > 0 && !words[i - 1].ends_with([':', '?', '!', '—', '–']);
        if after && i < words.len() - 1 && MINOR.contains(&letters(&w.to_lowercase()).as_str()) {
            return w.to_lowercase();
        }
        match w.find(|c: char| c.is_ascii_alphabetic()) {
            Some(k) => format!("{}{}{}", &w[..k], w[k..k + 1].to_uppercase(), w[k + 1..].to_lowercase()),
            None => w.to_string(),
        }
    };
    words.iter().enumerate().map(one).collect::<Vec<_>>().join(" ")
}

fn trim_link(u: &str) -> &str {
    let mut u = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '>', ']']);
    while u.ends_with(')') && u.matches(')').count() > u.matches('(').count() {
        u = &u[..u.len() - 1];
    }
    u
}

/// The links of the input, once each.
pub fn links_in(raw: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for m in links().find_iter(raw) {
        let u = trim_link(m.as_str());
        let low = u.to_lowercase();
        if !found.iter().any(|f| f.to_lowercase().contains(&low) || low.contains(&f.to_lowercase())) {
            found.push(u.into());
        }
    }
    found
}

/// The input's own link in the cite, and no cutter's initials after it.
fn link_back(mut cite: String, raw: &str) -> String {
    let source = links_in(raw);
    let typed: Vec<std::ops::Range<usize>> = links().find_iter(&cite).map(|m| m.range()).collect();
    let [link] = source.as_slice() else {
        if !source.is_empty() || typed.is_empty() {
            return cite;
        }
        for r in typed.into_iter().rev() {
            cite.replace_range(r, "");
        }
        let s = rx!(r",\s*,").replace_all(&cite, ",");
        return s.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';').trim().into();
    };
    let Some(last) = typed.last() else {
        return format!("{}, {link}", cite.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.')));
    };
    let got = trim_link(&cite[last.clone()]).to_string();
    let mut end = last.start + got.len();
    if !got.to_lowercase().contains(&link.to_lowercase()) {
        cite.replace_range(last.start..end, link);
        end = last.start + link.len();
    }
    let tail = &cite[end..];
    let noted = rx!(r"(?i)(?-u:\b)(?:accessed|edited|sic|emphasis)(?-u:\b)").is_match(tail);
    if !noted && rx!(r"^[\s,;.]*(?:\[[A-Za-z0-9_-]{1,16}\]|(?://)?[A-Za-z0-9_-]{1,14}(?:\s+[A-Za-z]{1,10})?)\s*\.?$").is_match(tail) {
        cite.truncate(end);
    }
    cite
}

/// One letter changed, added or left out.
fn one_off(a: &str, b: &str) -> bool {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() > b.len() {
        std::mem::swap(&mut a, &mut b);
    }
    if a == b || b.len() - a.len() > 1 {
        return false;
    }
    let k = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if a.len() == b.len() { a[k + 1..] == b[k + 1..] } else { a[k..] == b[k + 1..] }
}

/// Words the model miscopied by one letter, from the input.
fn copy_typos(mut cite: String, mut tokens: Vec<String>, raw: &str) -> AiCite {
    let word = rx!(r"[A-Za-zÀ-ÖØ-öø-ÿ]{5,}");
    let mut known: Vec<(String, &str)> = Vec::new();
    for m in word.find_iter(raw) {
        let low = m.as_str().to_lowercase();
        if !known.iter().any(|k| k.0 == low) {
            known.push((low, m.as_str()));
        }
    }
    // An initial left off the front: "S. Hans" was "G.S. Hans".
    if let Some(m) = rx!(r"^([A-Z]\.)\s+([A-Z][A-Za-zÀ-ÖØ-öø-ÿ'-]+)").captures(&cite) {
        let full = Regex::new(&format!(r"(?-u:\b)([A-Z]\.\s*{})\s+{}(?-u:\b)", regex::escape(&m[1]), regex::escape(&m[2]))).unwrap();
        if let Some(f) = full.captures(raw).filter(|f| !cite.starts_with(&f[1])) {
            cite = format!("{}{}", &f[1], &cite[m[1].len()..]);
        }
    }
    let fix = |seg: &str, case: bool| {
        word.replace_all(seg, |m: &regex::Captures| {
            let w = &m[0];
            let low = w.to_lowercase();
            if known.iter().any(|k| k.0 == low) {
                return w.to_string();
            }
            let mut near = known.iter().filter(|k| one_off(&low, &k.0));
            let (Some(c), None) = (near.next(), near.next()) else { return w.to_string() };
            let title = |s: &str| {
                let mut c = s.chars();
                c.next().map(|f| f.to_uppercase().chain(c.as_str().to_lowercase().chars()).collect::<String>()).unwrap_or_default()
            };
            match w {
                _ if !case => c.1.to_string(),
                w if w == w.to_uppercase() => c.1.to_uppercase(),
                w if w == title(w) => title(c.1),
                w if w == low => c.0.clone(),
                _ => c.1.to_string(),
            }
        })
        .into_owned()
    };
    let lead = cite.find([',', '"', '“']).unwrap_or(cite.len());
    let new = fix(&cite[..lead], false);
    if new != cite[..lead] {
        cite = new + &cite[lead..];
        for t in tokens.iter_mut().filter(|t| !cite.contains(t.as_str())) {
            let n = fix(t, false);
            if cite.contains(&n) {
                *t = n;
            }
        }
    }
    let cite = rx!(r#""([^"]{6,})""#).replace_all(&cite, |m: &regex::Captures| format!("\"{}\"", fix(&m[1], true))).into_owned();
    AiCite { cite, tokens }
}

/// The date after the authors: month/day for the last month of this year, the
/// whole year before 1950, one digit for 2001 to 2009, two otherwise.
pub fn lead_date((y, m, d): (i32, u32, u32), now: (i32, u32, u32)) -> String {
    let ago = if now.1 == 1 { (now.0 - 1, 12, now.2) } else { (now.0, now.1 - 1, now.2) };
    if y == now.0 && (y, m, d) >= ago && (y, m, d) <= now {
        format!("{m}/{d}")
    } else if y < 1950 {
        y.to_string()
    } else if (2001..=2009).contains(&y) {
        (y % 100).to_string()
    } else {
        format!("{:02}", y % 100)
    }
}

/// The lead's date in the right form, when the cite's own full date is the
/// same year.
fn lead_cutoff(c: AiCite, now: (i32, u32, u32)) -> AiCite {
    let Some(m) = rx!(r#"^([^,"“]+?)\s+([0-9]{1,2}/[0-9]{1,2}|[0-9]{1,2}|19[0-4][0-9])(,\s*.*)$"#).captures(&c.cite) else { return c };
    let (names, short, rest) = (&m[1], &m[2], &m[3]);
    let body = links().replace_all(rest, " ");
    let body = rx!(r"(?i)(?-u:\b)accessed:?\s*[0-9]{1,2}[/-][0-9]{1,2}[/-][0-9]{2,4}(?-u:\b)").replace_all(&body, " ");
    let date = rx!(r"([0-9]{1,2})/([0-9]{1,2})/([0-9]{4}|[0-9]{2})")
        .captures_iter(&body)
        .filter(|c| alone(&body, &c.get(0).unwrap(), "/"))
        .filter_map(|c| {
            let n = |k: usize| c[k].parse::<i32>().unwrap_or(0);
            let y = if c[3].len() == 4 { n(3) } else { n(3) + if n(3) >= 50 { 1900 } else { 2000 } };
            ((1000..=2999).contains(&y) && (1..=12).contains(&n(1)) && (1..=31).contains(&n(2))).then_some((y, n(1) as u32, n(2) as u32))
        })
        .last();
    let Some(date) = date else { return c };
    let want = lead_date(date, now);
    let year = match (short.contains('/'), short.len(), short.parse::<i32>().unwrap_or(0)) {
        (true, ..) => now.0,
        (_, 4, n) => n,
        (_, 1, n) => 2000 + n,
        (.., n) => n + if n >= 50 { 1900 } else { 2000 },
    };
    if want == short || year != date.0 {
        return c;
    }
    let cite = format!("{names} {want}{rest}");
    let tokens: Vec<String> = c.tokens.iter().map(|t| t.strip_suffix(short).filter(|t| t.ends_with(' ')).map_or_else(|| t.clone(), |t| format!("{t}{want}"))).collect();
    if tokens.iter().all(|t| cite.contains(t.as_str())) { AiCite { cite, tokens } } else { c }
}

/// Refuse an author or a year the input never had.
fn faithful(cite: &str, raw: &str, now: (i32, u32, u32)) -> Result<(), String> {
    // A name inside a link isn't an author.
    let words = fold(&links().replace_all(raw, " "));
    let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    let m = rx!(r#"^([^,"“]+?)\s+([0-9]{1,2}/[0-9]{1,2}|[0-9]{1,2}|1[5-9][0-9]{2}|No Date)(?:,|\s|$)"#).captures(cite).ok_or_else(|| format!("{REFUSED}."))?;
    let year = |y: i32| if year_in_input(y, raw) { Ok(()) } else { Err(format!("{REFUSED}: it gave a year ({y}) that is not in the selected text.")) };
    if let Ok(mut y) = m[2].parse::<i32>() {
        if m[2].len() < 4 {
            y += now.0 / 100 * 100;
            if y > now.0 + 1 {
                y -= 100;
            }
        }
        year(y)?;
    }
    let lead = fold(&m[1]);
    for w in lead.split(' ').filter(|w| w.len() >= 3 && !["date", "the", "and", "for"].contains(w)) {
        if !words.iter().any(|r| *r == w || (r.len() >= 3 && one_off(w, r))) {
            return Err(format!("{REFUSED}: it named an author (\"{w}\") that is not in the selected text."));
        }
    }
    let body = links().replace_all(cite, " ");
    rx!(r"(?-u:\b)(1[5-9][0-9]{2}|20[0-9]{2})(?-u:\b)").find_iter(&body).try_for_each(|m| year(m.as_str().parse().unwrap_or(0)))
}

/// Check and finish the current model's reply (`finishLocalCiteBlock`).
pub fn finish(raw: &str, reply: &str, now: (i32, u32, u32)) -> Result<AiCite, String> {
    let c = crate::aicite::parse_cite_response(reply)?;
    let raw = clean_input(raw);
    let mut cite = strip_lead_honorifics(&c.cite);
    if !raw.contains("''") {
        cite = rx!("''+").replace_all(&cite, "'").into_owned();
    }
    // The model knows today's date and sometimes says it read the page today.
    if !rx!(r"(?i)(?-u:\b)(?:accessed|retrieved|visited|access date|date of access)(?-u:\b)").is_match(&raw) {
        cite = rx!(r"(?i),?\s*\(?(?-u:\b)accessed:?\s+[0-9]{1,2}[/-][0-9]{1,2}[/-][0-9]{2,4}\)?").replace_all(&cite, "").into_owned();
    }
    cite = body_dates(&cite);
    cite = rx!(r#""([^"]{8,})""#).replace_all(&cite, |m: &regex::Captures| if shouted(&m[1]) { format!("\"{}\"", title_case(&m[1])) } else { m[0].to_string() }).into_owned();
    cite = link_back(cite, &raw);
    let mut c = lead_cutoff(copy_typos(cite, c.tokens, &raw), now);
    faithful(&c.cite, &raw, now)?;
    let cite = &c.cite;
    c.tokens.retain(|t| !t.trim().is_empty() && cite.contains(t.as_str()));
    if c.tokens.is_empty() { Err(format!("{REFUSED}.")) } else { Ok(c) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: (i32, u32, u32) = (2026, 12, 11);
    const URL: &str = "https://www.brookings.edu/articles/most-consequential-relationship/";

    fn raw() -> String {
        format!("Allison ’24 [Graham; February 6; Professor of Government at Harvard University; Brookings, “The most consequential relationship in the world?” {URL}]")
    }
    fn reply() -> String {
        format!("Graham Allison 24, Professor of Government at Harvard University, \"The most consequential relationship in the world?\" Brookings, 02/06/2024, {URL}")
    }
    fn tokens(raw: String, reply: String) -> Vec<String> {
        finish_first(&raw, &reply, NOW).unwrap().tokens
    }

    #[test]
    fn an_ordinary_cite_is_kept_and_marked() {
        let c = finish_first(&raw(), &format!("\n{}\n\nNote: done.", reply()), NOW).unwrap();
        assert_eq!((c.cite, c.tokens), (reply(), vec!["Allison 24".to_string()]));
        assert_eq!(tokens(format!("Bivens ’22 [Josh and Asha Banerjee; {URL}]"), format!("Josh Bivens & Asha Banerjee 22, economist, \"Inflation,\" EPI, 05/24/2022, {URL}")), ["Bivens & ", "Banerjee 22"]);
        assert_eq!(tokens(format!("Hardy et al ’24 [Emily; {URL}]"), format!("Emily Hardy et al. 24, fellow, \"Minerals,\" 06/26/2024, {URL}")), ["Hardy et al. 24"]);
        assert_eq!(tokens(format!("Van Evera 99, MIT, {URL}"), format!("Van Evera 99, professor at MIT, 1999, {URL}")), ["Van Evera 99"]);
        assert_eq!(tokens(format!("CBO 24 - Congressional Budget Office, 2024, {URL}"), format!("Congressional Budget Office 24, agency, 2024, {URL}")), ["Congressional Budget Office 24"]);
        assert_eq!(tokens(format!("Keynes 1936, economist, {URL}"), format!("Keynes 1936, economist, 1936, {URL}")), ["Keynes 1936"]);
        assert_eq!(tokens(format!("Waltz 79, professor, 1979, {URL}"), format!("Waltz 79, professor, 1979, {URL}")), ["Waltz 79"]);
    }

    #[test]
    fn honorifics_urls_and_recent_dates_are_repaired() {
        let c = finish_first(&format!("Dr. Hal Brands and Dr. Eric Edelman 17. 2017. {URL}"), &format!("Dr. Hal Brands & Dr. Eric Edelman 17, Professors, 2017, {URL}"), NOW).unwrap();
        assert!(c.cite.starts_with("Hal Brands & Eric Edelman 17, "));
        assert_eq!(finish_first(&raw(), &reply().replace("most-consequential", "most-consequentail"), NOW).unwrap().cite, reply());
        assert_eq!(finish_first(&raw(), &reply().replace(&format!(", {URL}"), ""), NOW).unwrap().cite, reply());
        let none = finish_first("Allison 24, Professor, Brookings, February 6", &reply(), NOW).unwrap().cite;
        assert!(none.ends_with("02/06/2024"), "{none}");
        assert_eq!(finish_first(&format!("{} archived at https://archive.org/x", raw()), &reply(), NOW).unwrap().cite, reply());
        assert_eq!(tokens(format!("Roque 26 [Ashley; 12/03/2026; {URL}]"), format!("Ashley Roque 26, reporter, 12/03/2026, {URL}")), ["Roque 12/3"]);
        assert_eq!(tokens(format!("Roque 25 [Ashley; accessed 12/03/2026, {URL}]"), format!("Ashley Roque 25, reporter, 12/03/2026, {URL}")), ["Roque 25"]);
        assert_eq!(short_date((2026, 11, 10), NOW, "26"), "26");
        assert_eq!(urls_in("doi: 10.1038/s41586-024-07236-z, 2024"), ["doi: 10.1038/s41586-024-07236-z"]);
    }

    #[test]
    fn inventions_are_refused() {
        let no = |r: String| finish_first(&raw(), &r, NOW).unwrap_err();
        assert!(no(reply().replace("Graham Allison", "Graham Ellison")).contains("author (\"Graham Ellison\")"));
        assert!(no(reply().replace("Allison 24", "Allison 23")).contains("year (2023)"));
        for r in ["I cannot format this citation.".to_string(), String::new(), format!("Graham Allison 24; Professor; {URL}")] {
            assert!(no(r).contains("could not format"));
        }
    }

    /// Answers written by the Electron app's own code for the same replies.
    #[test]
    fn the_same_answers_as_the_electron_app() {
        let all: serde_json::Value = serde_json::from_str(include_str!("localcite_cases.json")).unwrap();
        let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
        for c in all["clean"].as_array().unwrap() {
            assert_eq!(clean_input(&s(&c["raw"])), s(&c["out"]));
        }
        for c in all["finish"].as_array().unwrap() {
            let tokens: Vec<String> = c["tokens"].as_array().unwrap().iter().map(s).collect();
            let got = finish(&s(&c["raw"]), &format!("[[CITE]]\n{}\n[[TOKENS]]\n{}\n[[END]]", s(&c["cite"]), tokens.join("\n")), (2026, 12, 13));
            match (got, c["error"].as_str()) {
                (Ok(g), None) => assert_eq!((g.cite, g.tokens), (s(&c["out"]), c["marks"].as_array().unwrap().iter().map(s).collect())),
                (Err(g), Some(e)) => assert_eq!(g, e.replace("author token", "author")),
                (g, e) => panic!("{}: {g:?}, not {e:?}", c["cite"]),
            }
        }
    }

    #[test]
    fn the_lead_date() {
        for (d, w) in [((2026, 11, 20), "11/20"), ((2026, 11, 10), "26"), ((2026, 12, 25), "26"), ((2005, 3, 1), "5"), ((2000, 3, 1), "00"), ((1936, 2, 4), "1936")] {
            assert_eq!(lead_date(d, (2026, 12, 13)), w);
        }
        assert_eq!(lead_date((2025, 12, 20), (2026, 1, 5)), "25");
    }
}
