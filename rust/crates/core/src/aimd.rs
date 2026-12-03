//! The small Markdown the AI panels show (`markdown-dom.ts`): chat replies
//! (headings, paragraphs, bullet and numbered lists with one level of
//! nesting, block quotes, rules, fenced code, inline **bold**, *italic*,
//! `code` and ~~strikethrough~~) and the emphasis-only subset the question
//! cards use, where every other character stays literal.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(usize, Vec<Span>),
    Para(Vec<Vec<Span>>),
    List { ordered: bool, start: usize, items: Vec<ListItem> },
    Quote(Vec<Vec<Span>>),
    Rule,
    Code(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub text: Vec<Span>,
    pub children: Vec<Vec<Span>>,
}

fn word(c: Option<char>) -> bool {
    c.map_or(false, |c| c.is_alphanumeric() || c == '_')
}

/// Where `pat` next occurs in `chars` at or after `from`.
fn find(chars: &[char], from: usize, pat: &[char]) -> Option<usize> {
    if pat.is_empty() || chars.len() < pat.len() {
        return None;
    }
    (from..=chars.len() - pat.len()).find(|&i| chars[i..i + pat.len()] == *pat)
}

fn push(out: &mut Vec<Span>, text: String, base: &Span) {
    if !text.is_empty() {
        out.push(Span { text, ..base.clone() });
    }
}

fn scan(chars: &[char], base: &Span, all: bool, out: &mut Vec<Span>) {
    let mut lit = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let rest_double = |d: char| chars.get(i) == Some(&d) && chars.get(i + 1) == Some(&d);
        // **bold** / __bold__
        if (c == '*' || c == '_') && rest_double(c) {
            let pat = [c, c];
            if let Some(end) = find(chars, i + 3, &pat).filter(|&e| e > i + 2) {
                let ok = c == '*' || (!word(i.checked_sub(1).and_then(|k| chars.get(k).copied())) && !word(chars.get(end + 2).copied()));
                if ok {
                    push(out, std::mem::take(&mut lit), base);
                    scan(&chars[i + 2..end], &Span { bold: true, ..base.clone() }, all, out);
                    i = end + 2;
                    continue;
                }
            }
        }
        // *italic* / _italic_ (no space after the opener or before the closer)
        if (c == '*' || c == '_') && chars.get(i + 1).map_or(false, |n| !n.is_whitespace()) && !rest_double(c) {
            let mut at = i + 2;
            let mut found = None;
            while let Some(e) = chars[at.min(chars.len())..].iter().position(|&x| x == c).map(|k| k + at.min(chars.len())) {
                if e > i + 1 && !chars[e - 1].is_whitespace() && chars.get(e + 1) != Some(&c) {
                    found = Some(e);
                    break;
                }
                at = e + 1;
            }
            if let Some(end) = found {
                let ok = c == '*' || (!word(i.checked_sub(1).and_then(|k| chars.get(k).copied())) && !word(chars.get(end + 1).copied()));
                if ok {
                    push(out, std::mem::take(&mut lit), base);
                    scan(&chars[i + 1..end], &Span { italic: true, ..base.clone() }, all, out);
                    i = end + 1;
                    continue;
                }
            }
        }
        if all && c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == '`').filter(|&k| k > 0).map(|k| k + i + 1) {
                push(out, std::mem::take(&mut lit), base);
                out.push(Span { text: chars[i + 1..end].iter().collect(), code: true, ..base.clone() });
                i = end + 1;
                continue;
            }
        }
        if all && c == '~' && chars.get(i + 1) == Some(&'~') {
            if let Some(end) = find(chars, i + 3, &['~', '~']).filter(|&e| e > i + 2) {
                push(out, std::mem::take(&mut lit), base);
                scan(&chars[i + 2..end], &Span { strike: true, ..base.clone() }, all, out);
                i = end + 2;
                continue;
            }
        }
        lit.push(c);
        i += 1;
    }
    push(out, lit, base);
}

/// Only **bold** and *italic*; everything else is literal text.
pub fn emphasis(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    scan(&chars, &Span::default(), false, &mut out);
    out
}

/// Bold, italic, `code` and ~~strikethrough~~.
pub fn inline(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    scan(&chars, &Span::default(), true, &mut out);
    out
}

struct Marker {
    indent: usize,
    ordered: bool,
    number: usize,
    text: String,
}

fn marker(line: &str) -> Option<Marker> {
    let indent = line.len() - line.trim_start().len();
    let t = &line[indent..];
    let mut it = t.chars();
    let first = it.next()?;
    if matches!(first, '-' | '*' | '+') && t[1..].starts_with(char::is_whitespace) && !t[1..].trim().is_empty() {
        // "---" / "***" are rules, not bullets.
        return Some(Marker { indent, ordered: false, number: 1, text: t[1..].trim_start().to_string() });
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let after = &t[digits.len()..];
        if (after.starts_with('.') || after.starts_with(')')) && after[1..].starts_with(char::is_whitespace) {
            return Some(Marker { indent, ordered: true, number: digits.parse().unwrap_or(1), text: after[1..].trim_start().to_string() });
        }
    }
    None
}

fn is_rule(line: &str) -> bool {
    let t: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3 && matches!(t[0], '-' | '*' | '_') && t.iter().all(|&c| c == t[0])
}

fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start();
    let n = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&n) && t[n..].starts_with(char::is_whitespace) {
        let text = t[n..].trim().trim_end_matches('#').trim_end().to_string();
        return Some((n, text));
    }
    None
}

pub fn blocks(src: &str) -> Vec<Block> {
    let src = src.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if line.trim_start().starts_with("```") {
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(Block::Code(body.join("\n")));
            continue;
        }
        if let Some((level, text)) = heading(line) {
            out.push(Block::Heading(level, inline(&text)));
            i += 1;
            continue;
        }
        if is_rule(line) {
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        if line.trim_start().starts_with('>') {
            let mut q = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                q.push(inline(lines[i].trim_start()[1..].trim_start()));
                i += 1;
            }
            out.push(Block::Quote(q));
            continue;
        }
        if let Some(first) = marker(line) {
            let (ordered, base) = (first.ordered, first.indent);
            let mut items: Vec<ListItem> = Vec::new();
            while i < lines.len() {
                let l = lines[i];
                if l.trim().is_empty() {
                    // A blank line inside a list continues it when another item follows.
                    if lines.get(i + 1).and_then(|n| marker(n)).map_or(false, |m| m.ordered == ordered) {
                        i += 1;
                        continue;
                    }
                    break;
                }
                if let Some(m) = marker(l) {
                    if m.indent <= base && m.ordered != ordered {
                        break;
                    }
                    if m.indent > base && !items.is_empty() {
                        items.last_mut().unwrap().children.push(inline(&m.text));
                    } else {
                        items.push(ListItem { text: inline(&m.text), children: Vec::new() });
                    }
                    i += 1;
                    continue;
                }
                if l.starts_with(char::is_whitespace) && !items.is_empty() {
                    // A wrapped line continues the item above.
                    let last = items.last_mut().unwrap();
                    let more = inline(&format!(" {}", l.trim()));
                    last.text.extend(more);
                    i += 1;
                    continue;
                }
                break;
            }
            out.push(Block::List { ordered, start: first.number, items });
            continue;
        }
        let mut para = Vec::new();
        while i < lines.len() {
            let l = lines[i];
            if l.trim().is_empty() || heading(l).is_some() || is_rule(l) || l.trim_start().starts_with('>') || l.trim_start().starts_with("```") || marker(l).is_some() {
                break;
            }
            para.push(inline(l.trim()));
            i += 1;
        }
        out.push(Block::Para(para));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(s: &[Span]) -> String {
        s.iter().map(|x| format!("{}{}{}", if x.bold { "B:" } else { "" }, if x.italic { "I:" } else { "" }, x.text)).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn emphasis_only_keeps_other_markdown_literal() {
        assert_eq!(flat(&emphasis("a **b** and *c* `d` ~~e~~")), "a |B:b| and |I:c| `d` ~~e~~");
        assert_eq!(flat(&emphasis("snake_case_name stays")), "snake_case_name stays");
        assert_eq!(flat(&emphasis("2 * 3 * 4")), "2 * 3 * 4");
        assert_eq!(flat(&emphasis("**bold *and italic***")), "B:bold *and italic|*");
    }

    #[test]
    fn inline_adds_code_and_strike() {
        let s = inline("use `x` not ~~y~~");
        assert!(s.iter().any(|x| x.code && x.text == "x"));
        assert!(s.iter().any(|x| x.strike && x.text == "y"));
    }

    #[test]
    fn blocks_cover_what_chat_replies_use() {
        let b = blocks("### Author\nShort para\nsecond line\n\n- one\n- two\n  - nested\n\n1. a\n2. b\n\n> quote\n\n---\n\n```\ncode\n```");
        assert!(matches!(&b[0], Block::Heading(3, h) if flat(h) == "Author"));
        assert!(matches!(&b[1], Block::Para(l) if l.len() == 2));
        match &b[2] {
            Block::List { ordered: false, items, .. } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[1].children.len(), 1);
            }
            o => panic!("{o:?}"),
        }
        assert!(matches!(&b[3], Block::List { ordered: true, start: 1, items } if items.len() == 2));
        assert!(matches!(&b[4], Block::Quote(_)));
        assert!(matches!(&b[5], Block::Rule));
        assert!(matches!(&b[6], Block::Code(c) if c == "code"));
    }
}
