//! The outline's search (`computeSearch` in the desktop nav panel): which
//! headings match, where in their text, and which rows stay as the
//! clickable skeleton (every match and all its ancestors).

use std::collections::{BTreeMap, HashSet};

use crate::model::{Doc, Kind, OutlineItem};

/// Search key: lower case, with the find bar's typography folding: curly and
/// straight quotes match each other, every dash matches a hyphen, and `...`
/// matches `…`. Each folded char carries the index of the original char it
/// came from, so a match can be marked in the original text.
pub fn fold(text: &str) -> Vec<(char, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '.' && chars.get(i + 1) == Some(&'.') && chars.get(i + 2) == Some(&'.') {
            out.push(('\u{2026}', i));
            i += 3;
            continue;
        }
        let f = match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            _ => c,
        };
        for l in f.to_lowercase() {
            out.push((l, i));
        }
        i += 1;
    }
    out
}

fn folded_str(text: &str) -> String {
    fold(text).into_iter().map(|(c, _)| c).collect()
}

/// Where `query` (already folded) first occurs in `text`, as a char range of
/// the original text.
pub fn find_in(text: &str, query: &str) -> Option<(usize, usize)> {
    let f = fold(text);
    let q: Vec<char> = query.chars().collect();
    if q.is_empty() || q.len() > f.len() {
        return None;
    }
    (0..=f.len() - q.len()).find(|&s| f[s..s + q.len()].iter().map(|(c, _)| *c).eq(q.iter().copied())).map(|s| (f[s].1, f[s + q.len() - 1].1 + 1))
}

#[derive(Debug, Default)]
pub struct OutlineSearch {
    /// Item index -> the match in the heading's own title (a char range), or
    /// `None` when it matched only in the text under it.
    pub hits: BTreeMap<usize, Option<(usize, usize)>>,
    /// Every match and all its ancestors.
    pub keep: HashSet<usize>,
}

/// `level` limits the searched headings to one outline level (0 = all). With
/// `content`, text under a heading (or a heading outside the searched level)
/// that contains the query credits the nearest searched heading above it
/// whose section actually holds it.
pub fn search(doc: &Doc, items: &[OutlineItem], query: &str, level: u8, content: bool) -> OutlineSearch {
    let q = folded_str(query.trim());
    let mut r = OutlineSearch::default();
    if q.is_empty() {
        return r;
    }
    let searched = |it: &OutlineItem| level == 0 || it.level == level;
    for (i, it) in items.iter().enumerate() {
        if searched(it) {
            if let Some(m) = find_in(&it.title, &q) {
                r.hits.insert(i, Some(m));
            }
        }
    }
    if content {
        let mut next = 0;
        let mut owner: Option<(usize, u8)> = None;
        for (k, p) in doc.paras.iter().enumerate() {
            let mut own_text = false;
            while next < items.len() && items[next].para <= k {
                let it = &items[next];
                if owner.is_some_and(|(_, l)| it.level <= l) {
                    owner = None;
                }
                if searched(it) {
                    owner = Some((next, it.level));
                    if it.para == k {
                        own_text = true;
                    }
                }
                next += 1;
            }
            let Some((o, _)) = owner else { continue };
            if own_text || r.hits.contains_key(&o) {
                continue;
            }
            let text = if p.kind == Kind::Raw { p.table.iter().map(|row| row.join(" ").replace('\n', " ")).collect::<Vec<_>>().join(" ") } else { p.text() };
            if folded_str(&text).contains(&q) {
                r.hits.insert(o, None);
            }
        }
    }
    let mut stack: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        while stack.last().is_some_and(|&s| items[s].level >= it.level) {
            stack.pop();
        }
        if r.hits.contains_key(&i) {
            r.keep.insert(i);
            r.keep.extend(stack.iter().copied());
        }
        stack.push(i);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Para;

    fn doc() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Pocket, "Aff"),
            Para::text_para(Kind::Block, "Solvency"),
            Para::text_para(Kind::Tag, "Cuts costs"),
            Para::text_para(Kind::Normal, "The plan saves money"),
            Para::text_para(Kind::Block, "Topicality"),
            Para::text_para(Kind::Tag, "It\u{2019}s topical"),
        ])
    }

    #[test]
    fn matches_titles_and_keeps_ancestors() {
        let d = doc();
        let items = d.outline();
        let r = search(&d, &items, "topical", 0, false);
        // Both "Topicality" and the tag hold it; the pocket and the other block stay out of the hits.
        assert_eq!(r.hits.len(), 2);
        assert!(r.keep.contains(&0));
    }

    #[test]
    fn content_credits_the_owning_heading() {
        let d = doc();
        let items = d.outline();
        let r = search(&d, &items, "saves money", 0, true);
        let tag = items.iter().position(|i| i.title == "Cuts costs").unwrap();
        assert_eq!(r.hits.get(&tag), Some(&None));
        // The pocket and block above it stay as the skeleton; the other block does not.
        assert!(r.keep.contains(&0) && r.keep.contains(&1) && r.keep.contains(&tag));
        assert!(!r.keep.contains(&items.iter().position(|i| i.title == "Topicality").unwrap()));
        // Only searching blocks credits the block whose section holds the text.
        let r = search(&d, &items, "saves money", 3, true);
        assert_eq!(r.hits.keys().copied().collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn typography_folds_and_the_match_maps_back() {
        let d = doc();
        let items = d.outline();
        let r = search(&d, &items, "it's", 0, false);
        let tag = items.iter().position(|i| i.title.starts_with("It")).unwrap();
        assert_eq!(r.hits.get(&tag), Some(&Some((0, 4))));
        assert_eq!(find_in("wait... what", "\u{2026} w"), Some((4, 9)));
    }
}
