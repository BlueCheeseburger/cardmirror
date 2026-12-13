//! Cites formatted by the downloadable local model (`local-cite.ts`). The
//! model writes the cite; this does what is better done exactly: the URL is
//! copied from the input, honorifics are dropped from the authors, a cite
//! from the last month gets a month/day date, and a reply naming an author
//! or year the input never had is refused, leaving the cite untouched.

use std::sync::OnceLock;

use regex::Regex;

use crate::aicite::AiCite;
use crate::authorsearch::fold as fold_accents;

/// The instruction the model was trained under: part of the model, not a
/// place to add rules.
pub const PROMPT: &str = "Rewrite the debate citation in the standard format: Full Name YY, qualifications, \"Title,\" publication, date, URL. Use only text that is in the citation.";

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

/// Check and finish the model's cite (`finishLocalCite`), with the parts to
/// mark. `now` is (year, month, day).
pub fn finish(raw: &str, reply: &str, now: (i32, u32, u32)) -> Result<AiCite, String> {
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
        finish(&raw, &reply, NOW).unwrap().tokens
    }

    #[test]
    fn an_ordinary_cite_is_kept_and_marked() {
        let c = finish(&raw(), &format!("\n{}\n\nNote: done.", reply()), NOW).unwrap();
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
        let c = finish(&format!("Dr. Hal Brands and Dr. Eric Edelman 17. 2017. {URL}"), &format!("Dr. Hal Brands & Dr. Eric Edelman 17, Professors, 2017, {URL}"), NOW).unwrap();
        assert!(c.cite.starts_with("Hal Brands & Eric Edelman 17, "));
        assert_eq!(finish(&raw(), &reply().replace("most-consequential", "most-consequentail"), NOW).unwrap().cite, reply());
        assert_eq!(finish(&raw(), &reply().replace(&format!(", {URL}"), ""), NOW).unwrap().cite, reply());
        let none = finish("Allison 24, Professor, Brookings, February 6", &reply(), NOW).unwrap().cite;
        assert!(none.ends_with("02/06/2024"), "{none}");
        assert_eq!(finish(&format!("{} archived at https://archive.org/x", raw()), &reply(), NOW).unwrap().cite, reply());
        assert_eq!(tokens(format!("Roque 26 [Ashley; 12/03/2026; {URL}]"), format!("Ashley Roque 26, reporter, 12/03/2026, {URL}")), ["Roque 12/3"]);
        assert_eq!(tokens(format!("Roque 25 [Ashley; accessed 12/03/2026, {URL}]"), format!("Ashley Roque 25, reporter, 12/03/2026, {URL}")), ["Roque 25"]);
        assert_eq!(short_date((2026, 11, 10), NOW, "26"), "26");
        assert_eq!(urls_in("doi: 10.1038/s41586-024-07236-z, 2024"), ["doi: 10.1038/s41586-024-07236-z"]);
    }

    #[test]
    fn inventions_are_refused() {
        let no = |r: String| finish(&raw(), &r, NOW).unwrap_err();
        assert!(no(reply().replace("Graham Allison", "Graham Ellison")).contains("author (\"Graham Ellison\")"));
        assert!(no(reply().replace("Allison 24", "Allison 23")).contains("year (2023)"));
        for r in ["I cannot format this citation.".to_string(), String::new(), format!("Graham Allison 24; Professor; {URL}")] {
            assert!(no(r).contains("could not format"));
        }
    }
}
