//! Stylepox cleaning: a line-by-line port of `src/ooxml/style-clean/`
//! (`style-cleaner.ts`, `legacy-remap.ts`, `style-fixup.ts`,
//! `template-styles.ts`). It rewrites a .docx's `document.xml` and
//! `styles.xml` so the formatting is carried by the Verbatim styles only:
//! normalize required style names → inject missing canonical styles →
//! remap legacy styles → normalize aliases → formatting→styles conversion →
//! keep only the canonical (+ protected) style set → fix dangling refs.
//!
//! Kept from the TS on purpose: the number-sequence branch of
//! process_entirely_bold clears every run with no cite style (the original
//! compares run objects from two separate `paragraph.runs` calls).

pub mod ooxml;
pub mod xml;

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

use ooxml::{para, run, OoxmlDoc, SizeMode, StyleRef, Styles};
use xml::XDoc;

use crate::docx_import::{is_unambiguous_legacy, legacy_role, LegacyRole};

/// `COMBINED_STYLE_MAP`: styleId → (canonical name, alias). The cleaner keeps
/// only these (plus protected styles).
pub const COMBINED_STYLE_MAP: [(&str, &str, Option<&str>); 35] = [
    ("Normal", "Normal", None),
    ("Heading1", "Heading 1", Some("Pocket")),
    ("Heading2", "Heading 2", Some("Hat")),
    ("Heading3", "Heading 3", Some("Block")),
    ("Heading4", "Heading 4", Some("Tag")),
    ("Emphasis", "Emphasis", None),
    ("Heading1Char", "Heading 1 Char", Some("Pocket Char")),
    ("Heading2Char", "Heading 2 Char", Some("Hat Char")),
    ("Heading3Char", "Heading 3 Char", Some("Block Char")),
    ("Heading4Char", "Heading 4 Char", Some("Tag Char")),
    ("Style13ptBold", "Style13ptBold", Some("Cite")),
    ("StyleUnderline", "StyleUnderline", Some("Underline")),
    ("Heading5", "Heading 5", None),
    ("Heading5Char", "Heading 5 Char", None),
    ("Header", "Header", None),
    ("HeaderChar", "Header Char", None),
    ("Footer", "Footer", None),
    ("FooterChar", "Footer Char", None),
    ("BodyText", "Body Text", None),
    ("BodyTextChar", "Body Text Char", None),
    ("NoSpacing", "No Spacing", None),
    ("NoSpacingChar", "No Spacing Char", None),
    ("Undertag", "Undertag", None),
    ("UndertagChar", "Undertag Char", None),
    ("Analytic", "Analytic", None),
    ("AnalyticChar", "Analytic Char", None),
    ("DefaultParagraphFont", "Default Paragraph Font", None),
    ("TableNormal", "Normal Table", None),
    ("NoList", "No List", None),
    ("FollowedHyperlink", "FollowedHyperlink", None),
    ("Strong", "Strong", None),
    ("BookTitle", "Book Title", None),
    ("111111", "Outline List 2", None),
    ("Hyperlink", "Hyperlink", None),
    ("UnresolvedMention", "Unresolved Mention", None),
];

fn combined(id: &str) -> Option<(&'static str, Option<&'static str>)> {
    COMBINED_STYLE_MAP.iter().find(|(i, _, _)| *i == id).map(|(_, n, a)| (*n, *a))
}

const VARIATIONS: [(&str, &[&str]); 3] = [
    ("Style13ptBold", &["Style13ptBold", "Style 13 pt Bold"]),
    ("StyleUnderline", &["StyleUnderline", "Style Underline"]),
    ("Emphasis", &["Emphasis"]),
];

fn canonical_styles() -> String {
    crate::docx_export::canonical_styles_xml("Calibri")
}

#[derive(Default)]
pub struct CleanOptions<'a> {
    /// Style names (case-insensitive) never removed or reassigned away from;
    /// their basedOn / link dependencies are kept too.
    pub protected_style_names: Vec<String>,
    /// Called with (runs processed, total runs) during the conversion pass.
    pub progress: Option<&'a mut dyn FnMut(usize, usize)>,
}

fn required_styles_missing(st: &Styles) -> bool {
    VARIATIONS.iter().any(|(_, vars)| !vars.iter().any(|v| st.has(v)))
}

fn normalize_required_style_names(st: &mut Styles) {
    for (id, vars) in VARIATIONS {
        let Some(s) = st.by_id(id) else { continue };
        if st.name(s).is_some_and(|n| vars.contains(&n.as_str())) {
            continue;
        }
        if let Some((canon, _)) = combined(id) {
            st.set_name(s, canon);
        }
    }
}

fn normalize_style_definitions(st: &mut Styles) {
    let targets: [(&str, &[&str]); 3] = [
        ("Style13ptBold", &["Style 13 pt Bold", "Cite", "Old Cite"]),
        ("StyleUnderline", &["Style Underline", "Underline"]),
        ("Emphasis", &["Emphasis"]),
    ];
    for s in st.all() {
        let Some(name) = st.name(s) else { continue };
        let Some(alias_str) = st.alias(s).filter(|a| !a.is_empty()) else { continue };
        let aliases: Vec<String> = alias_str.split(',').map(|a| a.trim().to_string()).collect();
        for (target, acceptable) in targets {
            if acceptable.contains(&name.as_str()) && aliases.iter().any(|a| a == target) {
                st.set_name(s, target);
                let mut new_aliases: Vec<String> = aliases.iter().filter(|a| *a != target).cloned().collect();
                new_aliases.push(name.clone());
                st.set_alias(s, &new_aliases.join(","));
                break;
            }
        }
    }
}

fn verify_style_availability(st: &Styles) -> Result<(), String> {
    let groups: [(&str, &[&str]); 3] = [
        ("citation", &["Style13ptBold", "Style 13 pt Bold"]),
        ("underline", &["StyleUnderline", "Style Underline"]),
        ("emphasis", &["Emphasis"]),
    ];
    let missing: Vec<&str> = groups.iter().filter(|(_, v)| !v.iter().any(|x| st.has(x))).map(|(p, _)| *p).collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Document missing required style types: {}. Please ensure document has appropriate styles for: citation, underlining, and emphasis formatting.",
            missing.join(", ")
        ))
    }
}

fn style_variation(st: &Styles, base: &str) -> String {
    let Some((_, vars)) = VARIATIONS.iter().find(|(b, _)| *b == base) else { return base.into() };
    vars.iter().find(|v| st.has(v)).map(|v| v.to_string()).unwrap_or_else(|| base.into())
}

fn need(st: &Styles, key: &str) -> Result<String, String> {
    st.get_id(key).ok_or_else(|| format!("no style with id or name '{key}'"))
}

fn trimmed_nonempty(s: &str) -> bool {
    !js_trim(s).is_empty()
}

/// JS `String.prototype.trim` (Unicode whitespace plus U+FEFF).
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// `_find_font_size_variation`: the runs larger than the most common size.
fn find_font_size_variation(sizes: &[(usize, Option<f64>)]) -> Option<HashSet<usize>> {
    let data: Vec<(usize, f64)> =
        sizes.iter().filter_map(|&(r, s)| s.filter(|s| (6.0..=72.0).contains(s)).map(|s| (r, s))).collect();
    if data.is_empty() {
        return None;
    }
    let mut counts: Vec<(f64, usize)> = Vec::new();
    for &(_, s) in &data {
        let rounded = (s * 2.0 + 0.5).floor() / 2.0;
        match counts.iter_mut().find(|(k, _)| *k == rounded) {
            Some(c) => c.1 += 1,
            None => counts.push((rounded, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.partial_cmp(&b.0).unwrap()));
    let base = counts[0].0;
    let larger: HashSet<usize> = data.iter().filter(|(_, s)| *s > base + 0.5).map(|(r, _)| *r).collect();
    (!larger.is_empty()).then_some(larger)
}

/// `processEntirelyBoldParagraph`.
fn process_entirely_bold(p: &mut xml::Elem, wp: &str, st: &Styles) -> Result<bool, String> {
    let ri = para::run_indexes(p);
    let bold_runs: Vec<usize> = ri.iter().copied().filter(|&i| trimmed_nonempty(&run::text(para::run(p, i)))).collect();
    if bold_runs.is_empty() {
        return Ok(false);
    }
    if !bold_runs.iter().all(|&i| run::real_bold(para::run_mut(p, i), wp, st)) {
        return Ok(false);
    }
    let cs = need(st, &style_variation(st, "Style13ptBold"))?;
    let apply = |p: &mut xml::Elem, keep: &dyn Fn(usize) -> bool| {
        for &i in &bold_runs {
            let r = para::run_mut(p, i);
            run::set_style(r, wp, keep(i).then_some(cs.as_str()));
            run::clear_formatting(r, SizeMode::Always);
        }
    };
    let text = para::text(p);
    if js_trim(&text).encode_utf16().count() <= 60 {
        apply(p, &|_| true);
        return Ok(true);
    }
    let sizes: Vec<(usize, Option<f64>)> = bold_runs.iter().map(|&i| (i, run::size_pt(para::run(p, i)))).collect();
    if let Some(larger) = find_font_size_variation(&sizes) {
        apply(p, &|i| larger.contains(&i));
        return Ok(true);
    }
    let hl: HashSet<usize> = bold_runs.iter().copied().filter(|&i| run::highlight(para::run(p, i)).is_some()).collect();
    if !hl.is_empty() {
        apply(p, &|i| hl.contains(&i));
        return Ok(true);
    }
    // Number sequence: matches nothing by identity in the original.
    if ri.iter().any(|&i| run::text(para::run(p, i)).chars().any(|c| c.is_ascii_digit())) {
        apply(p, &|_| false);
        return Ok(true);
    }
    apply(p, &|_| true);
    Ok(true)
}

fn ensure_heading_style(doc: &mut OoxmlDoc, id: &str) -> Option<String> {
    if let Some(s) = doc.styles.get_id(id) {
        return Some(s);
    }
    doc.styles.inject_missing(&canonical_styles());
    doc.styles.get_id(id)
}

fn attempt_text_conversion(
    doc: &mut OoxmlDoc,
    convert_analytics: bool,
    protected_lower: &HashSet<String>,
    protected_ids: &HashSet<String>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<(), String> {
    verify_style_availability(&doc.styles)?;
    let wp = doc.wp();
    let is_protected = |n: &Option<String>| n.as_ref().is_some_and(|n| protected_lower.contains(&n.to_lowercase()));

    let citation_style = style_variation(&doc.styles, "Style13ptBold");
    let underline_style = style_variation(&doc.styles, "StyleUnderline");
    let emphasis_style = style_variation(&doc.styles, "Emphasis");

    let is_analytic = |n: &Option<String>| convert_analytics && n.as_ref().is_some_and(|n| n.to_lowercase().contains("analytic"));

    // ----- First pass: header detection -----
    enum Target {
        Heading(&'static str),
        Analytic,
    }
    for pi in doc.paragraph_indexes() {
        let target = {
            let st = &doc.styles;
            let p = doc.para(pi);
            let pname = st.name(para::style(p, st));
            if is_protected(&pname) {
                continue;
            }
            let outline = para::effective_outline_level(p, st);
            let any = |f: &dyn Fn(&xml::Elem) -> bool| para::runs(p).any(f);
            match outline {
                Some(0) if any(&|r| run::bold(r) == Some(true) && run::size_pt(r) == Some(26.0)) => Some(Target::Heading("Heading1")),
                Some(1) if any(&|r| run::bold(r) == Some(true) && run::size_pt(r) == Some(22.0)) => Some(Target::Heading("Heading2")),
                Some(2)
                    if any(&|r| run::bold(r) == Some(true) && run::underline(r) == Some(true) && run::size_pt(r) == Some(16.0)) =>
                {
                    Some(Target::Heading("Heading3"))
                }
                Some(3) => {
                    if is_analytic(&pname) {
                        Some(Target::Analytic)
                    } else if para::effectively_bold(p, st) {
                        Some(Target::Heading("Heading4"))
                    } else {
                        None
                    }
                }
                _ if is_analytic(&pname) => Some(Target::Analytic),
                _ => None,
            }
        };
        let id = match target {
            None => continue,
            Some(Target::Heading(h)) => ensure_heading_style(doc, h),
            Some(Target::Analytic) => doc.styles.get_id("Analytic").or_else(|| ensure_heading_style(doc, "Heading4")),
        };
        let Some(id) = id else { return Err("no heading style".into()) };
        let (p, _) = doc.para_mut(pi);
        para::set_style(p, &wp, &id);
    }

    // ----- Remove character styles not in the map -----
    let st = &doc.styles;
    let remove: Vec<StyleRef> = st
        .all()
        .into_iter()
        .filter(|&s| {
            if st.type_int(s) != Some(2) {
                return false;
            }
            let sid = st.style_id(s);
            if sid.as_ref().is_some_and(|i| protected_ids.contains(i)) {
                return false;
            }
            sid.is_none_or(|i| combined(&i).is_none())
        })
        .collect();
    doc.styles.remove(&remove);

    // ----- Second pass: run-level processing -----
    let mut section_has_underline = false;
    let mut seeking_text = false;
    let mut can_cite;
    let paras = doc.paragraph_indexes();
    let total_runs: usize = if progress.is_some() { paras.iter().map(|&i| para::run_indexes(doc.para(i)).len()).sum() } else { 0 };
    let mut processed = 0usize;

    for &pi in &paras {
        let (p, st) = doc.para_mut(pi);
        let style_name = st.name(para::style(p, st)).unwrap_or_default();
        if style_name.starts_with("Heading") || style_name.starts_with("Analytic") {
            section_has_underline = false;
            seeking_text = true;
            continue;
        }
        if seeking_text {
            let has_text = para::runs(p).any(|r| trimmed_nonempty(&run::text(r)));
            if has_text && !style_name.starts_with("Undertag") {
                can_cite = true;
                seeking_text = false;
            } else {
                continue;
            }
        } else {
            can_cite = false;
        }

        let ris = para::run_indexes(p);
        for &ri in &ris {
            let r = para::run_mut(p, ri);
            if run::real_underline(r, &wp, st) && !run::real_bold(r, &wp, st) {
                section_has_underline = true;
                break;
            }
        }

        let mut entirely_bold_done = false;
        for &ri in &ris {
            if let Some(cb) = progress.as_mut() {
                processed += 1;
                if processed % 200 == 0 || processed == total_runs {
                    cb(processed, total_runs);
                }
            }
            let rn = st.name(run::style(para::run(p, ri), st));
            if is_protected(&rn) {
                continue;
            }
            let r = para::run_mut(p, ri);
            if !can_cite && rn.as_ref().is_some_and(|n| n.contains("Title")) {
                run::set_style(r, &wp, Some(&need(st, &underline_style)?));
                run::clear_formatting(r, SizeMode::Conditional);
                continue;
            }
            if run::has_border(r) || st.has_border(run::style(r, st)) {
                run::set_style(r, &wp, Some(&need(st, &emphasis_style)?));
                run::remove_borders(r);
                run::clear_formatting(r, SizeMode::Skip);
                continue;
            }
            if rn.as_deref() == Some(citation_style.as_str()) && !can_cite && !run::real_underline(r, &wp, st) {
                if run::highlight(r).is_some() {
                    run::set_style(r, &wp, Some(&need(st, &underline_style)?));
                } else {
                    run::set_style(r, &wp, None);
                }
                run::clear_formatting(r, SizeMode::Conditional);
                continue;
            }
            if (rn.as_deref() == Some(citation_style.as_str()) || rn.as_deref() == Some("Style 13 pt Bold"))
                && run::is_bold_off(r, &wp)
            {
                run::set_style(r, &wp, None);
            }
            let is_u = run::real_underline(r, &wp, st);
            let is_b = run::real_bold(r, &wp, st);

            if can_cite {
                if !entirely_bold_done && process_entirely_bold(p, &wp, st)? {
                    entirely_bold_done = true;
                    let _ = entirely_bold_done;
                    break;
                }
                let r = para::run_mut(p, ri);
                let sn = st.name(run::style(r, st));
                if is_b && !(sn.as_deref() == Some(underline_style.as_str()) || sn.as_deref() == Some(emphasis_style.as_str())) {
                    run::set_style(r, &wp, Some(&need(st, &citation_style)?));
                    run::clear_formatting(r, SizeMode::Always);
                    continue;
                }
            }
            let r = para::run_mut(p, ri);
            let sn = st.name(run::style(r, st));
            if is_u && !is_b && !(sn.as_deref() == Some(emphasis_style.as_str()) || sn.as_deref() == Some(citation_style.as_str())) {
                run::set_style(r, &wp, Some(&need(st, &underline_style)?));
            } else if is_b && is_u {
                let s = if section_has_underline { &emphasis_style } else { &underline_style };
                run::set_style(r, &wp, Some(&need(st, s)?));
            }
            run::clear_formatting(r, SizeMode::Conditional);
        }
    }

    // ----- Sweep 1: highlighted Normal/unstyled → Underline -----
    for &pi in &paras {
        let (p, st) = doc.para_mut(pi);
        for ri in para::run_indexes(p) {
            let r = para::run_mut(p, ri);
            if run::highlight(r).is_some() {
                let nm = st.name(run::style(r, st));
                if nm.as_deref().is_none_or(|n| n == "Normal" || n == "Default Paragraph Font") {
                    run::set_style(r, &wp, Some(&need(st, &underline_style)?));
                }
            }
        }
    }
    // ----- Sweep 2: clear <=7pt size from non-Normal styled runs -----
    for &pi in &paras {
        let (p, st) = doc.para_mut(pi);
        for ri in para::run_indexes(p) {
            let r = para::run_mut(p, ri);
            let nm = st.name(run::style(r, st));
            if nm.as_deref().is_some_and(|n| n != "Normal" && n != "Default Paragraph Font")
                && run::size_pt(r).is_some_and(|s| s <= 7.0)
            {
                run::clear_size(r);
            }
        }
    }
    // ----- Final cleanup: font names, paragraph spacing/ind/jc -----
    for &pi in &paras {
        let (p, _) = doc.para_mut(pi);
        for ri in para::run_indexes(p) {
            run::clear_name(para::run_mut(p, ri));
        }
        para::remove_paragraph_formatting(p);
    }
    doc.unwrap_hyperlinks();
    Ok(())
}

fn process_document_styles(st: &mut Styles, protected_ids: &HashSet<String>) {
    let mut remove = Vec::new();
    for s in st.all() {
        let (Some(sid), Some(name)) = (st.style_id(s), st.name(s)) else { continue };
        if let Some((tname, talias)) = combined(&sid) {
            if name != tname {
                st.set_name(s, tname);
            }
            match talias {
                Some(a) => st.set_alias(s, a),
                None => {
                    if st.alias(s).is_some() {
                        st.remove_alias(s)
                    }
                }
            }
        } else if !protected_ids.contains(&sid) {
            remove.push(s);
        }
    }
    st.remove(&remove);
}

fn compute_protected_closure(st: &Styles, protected_lower: &HashSet<String>) -> HashSet<String> {
    let mut closure = HashSet::new();
    if protected_lower.is_empty() {
        return closure;
    }
    let mut queue = Vec::new();
    for s in st.all() {
        if let (Some(sid), Some(nm)) = (st.style_id(s), st.name(s)) {
            if protected_lower.contains(&nm.to_lowercase()) && closure.insert(sid.clone()) {
                queue.push(sid);
            }
        }
    }
    while let Some(id) = queue.pop() {
        let Some(s) = st.by_id(&id) else { continue };
        for dep in [st.based_on_id(s), st.link_id(s)].into_iter().flatten() {
            if closure.insert(dep.clone()) {
                queue.push(dep);
            }
        }
    }
    closure
}

/// `buildLegacyHeadingMap`.
fn legacy_heading_map(levels: &HashSet<i64>, mixed: bool) -> impl Fn(i64) -> i64 {
    let mut map = HashMap::new();
    if !mixed {
        let mut sorted: Vec<i64> = levels.iter().copied().collect();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let ranked = [3, 2, 1];
        for (i, l) in sorted.into_iter().enumerate() {
            map.insert(l, ranked[i.min(2)]);
        }
    }
    move |level| if mixed { (level + 1).clamp(1, 5) } else { *map.get(&level).unwrap_or(&1) }
}

/// `remapLegacyStyles`.
fn remap_legacy_styles(doc: &mut OoxmlDoc, mixed: bool, protected_lower: &HashSet<String>) -> bool {
    struct Info {
        role: LegacyRole,
        unambiguous: bool,
    }
    let st = &doc.styles;
    let mut legacy: HashMap<String, Info> = HashMap::new();
    for s in st.all() {
        let name = st.name(s);
        let Some(role) = legacy_role(name.as_deref(), None) else { continue };
        if name.as_ref().is_some_and(|n| protected_lower.contains(&n.to_lowercase())) {
            continue;
        }
        let Some(sid) = st.style_id(s) else { continue };
        legacy.insert(sid, Info { role, unambiguous: is_unambiguous_legacy(name.as_deref(), None) });
    }
    if legacy.is_empty() {
        return false;
    }
    let mut tripped = false;
    let mut heading_levels = HashSet::new();
    for pi in doc.paragraph_indexes() {
        let p = doc.para(pi);
        let pid = st.style_id(para::style(p, st)).unwrap_or_default();
        if let Some(info) = legacy.get(&pid) {
            tripped |= info.unambiguous;
            if info.role == LegacyRole::Heading {
                heading_levels.insert(para::effective_outline_level(p, st).unwrap_or(-1));
            }
        }
        for r in para::runs(p) {
            let rid = st.style_id(run::style(r, st)).unwrap_or_default();
            if legacy.get(&rid).is_some_and(|i| i.unambiguous) {
                tripped = true;
            }
        }
    }
    if !tripped {
        return false;
    }
    doc.styles.inject_missing(&canonical_styles());
    let level_for = legacy_heading_map(&heading_levels, mixed);
    let wp = doc.wp();
    for pi in doc.paragraph_indexes() {
        let (p, st) = doc.para_mut(pi);
        let pid = st.style_id(para::style(p, st)).unwrap_or_default();
        if let Some(info) = legacy.get(&pid) {
            let target = match info.role {
                LegacyRole::Tag => Some("Heading4".to_string()),
                LegacyRole::Heading => {
                    let lvl = level_for(para::effective_outline_level(p, st).unwrap_or(-1)).min(4);
                    Some(format!("Heading{lvl}"))
                }
                LegacyRole::Cite | LegacyRole::Body => Some("Normal".to_string()),
                _ => None,
            };
            if let Some(id) = target.and_then(|t| st.get_id(&t)) {
                para::set_style(p, &wp, &id);
            }
        }
        for ri in para::run_indexes(p) {
            let r = para::run_mut(p, ri);
            let rid = st.style_id(run::style(r, st)).unwrap_or_default();
            let Some(info) = legacy.get(&rid) else { continue };
            let target = match info.role {
                LegacyRole::CharCite => st.get_id("Style13ptBold"),
                LegacyRole::CharUnderline => st.get_id("StyleUnderline"),
                _ => None,
            };
            if let Some(id) = target {
                run::set_style(r, &wp, Some(&id));
            }
        }
    }
    true
}

/// `fixDanglingStyleRefs` over one part's text.
fn strip_dangling(text: &str, tags: &[&str], defined: &HashSet<String>) -> String {
    let mut out = text.to_string();
    for tag in tags {
        let re = regex::Regex::new(&format!(r#"<w:{tag}\s+w:val="([^"]+)"\s*/?>"#)).unwrap();
        out = re.replace_all(&out, |c: &regex::Captures| if defined.contains(&c[1]) { c[0].to_string() } else { String::new() }).into_owned();
    }
    out
}

/// `cleanDocumentBytes`: clean a .docx and return the new bytes.
pub fn clean_document_bytes(bytes: &[u8], opts: CleanOptions) -> Result<Vec<u8>, String> {
    let protected_lower: HashSet<String> = opts.protected_style_names.iter().map(|n| n.to_lowercase()).collect();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Not a .docx file: {e}"))?;
    let mut read = |name: &str| -> Option<String> {
        let mut f = zip.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let doc_xml = read("word/document.xml").ok_or("word/document.xml missing")?;
    let styles_xml = read("word/styles.xml").ok_or("word/styles.xml missing")?;
    let mut doc = OoxmlDoc {
        document: XDoc::parse(&doc_xml).map_err(|e| format!("document.xml: {e}"))?,
        styles: Styles::new(XDoc::parse(&styles_xml).map_err(|e| format!("styles.xml: {e}"))?),
    };

    normalize_required_style_names(&mut doc.styles);
    let missing = required_styles_missing(&doc.styles);
    if missing {
        doc.styles.inject_missing(&canonical_styles());
    }
    remap_legacy_styles(&mut doc, !missing, &protected_lower);
    let protected_ids = compute_protected_closure(&doc.styles, &protected_lower);
    normalize_style_definitions(&mut doc.styles);
    attempt_text_conversion(&mut doc, true, &protected_lower, &protected_ids, opts.progress)?;
    process_document_styles(&mut doc.styles, &protected_ids);

    // Save, then fixDanglingStyleRefs.
    let styles_out = doc.styles.xml.serialize();
    let defined: HashSet<String> = regex::Regex::new(r#"w:styleId="([^"]+)""#)
        .unwrap()
        .captures_iter(&styles_out)
        .map(|c| c[1].to_string())
        .collect();
    let mut replaced: HashMap<String, String> = HashMap::new();
    replaced.insert("word/styles.xml".into(), strip_dangling(&styles_out, &["basedOn", "link", "next"], &defined));
    let content_tags = ["pStyle", "rStyle", "tblStyle"];
    replaced.insert("word/document.xml".into(), strip_dangling(&doc.document.serialize(), &content_tags, &defined));
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    for n in &names {
        if n.starts_with("word/") && n.ends_with(".xml") && !replaced.contains_key(n) {
            if let Some(t) = read_entry(&mut zip, n) {
                let nt = strip_dangling(&t, &content_tags, &defined);
                if nt != t {
                    replaced.insert(n.clone(), nt);
                }
            }
        }
    }

    let mut out = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut out);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(|e| e.to_string())?;
            let name = f.name().to_string();
            if let Some(body) = replaced.get(&name) {
                drop(f);
                w.start_file(name, o).map_err(|e| e.to_string())?;
                w.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
            } else {
                w.raw_copy_file(f).map_err(|e| e.to_string())?;
            }
        }
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(out.into_inner())
}

fn read_entry(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// The distinct style names (with their `w:type`) in a .docx's styles.xml,
/// sorted by name: the "Add from template" list (`readTemplateStyleNames`).
pub fn template_style_names(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Not a .docx file: {e}"))?;
    let Some(xml) = read_entry(&mut zip, "word/styles.xml") else { return Ok(Vec::new()) };
    let doc = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
    let w = xml::W_NS;
    let mut seen: Vec<(String, String)> = Vec::new();
    for s in doc.descendants().filter(|n| n.has_tag_name((w, "style"))) {
        let Some(name) = s.descendants().find(|n| n.has_tag_name((w, "name"))).and_then(|n| n.attribute((w, "val"))) else { continue };
        if name.is_empty() || seen.iter().any(|(n, _)| n == name) {
            continue;
        }
        seen.push((name.to_string(), s.attribute((w, "type")).unwrap_or("").to_string()));
    }
    seen.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then(a.0.cmp(&b.0)));
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn build(body: &str, styles: &[(&str, &str, &str)]) -> Vec<u8> {
        let styles: String = styles
            .iter()
            .map(|(ty, id, name)| format!(r#"<w:style w:type="{ty}" w:styleId="{id}"><w:name w:val="{name}"/></w:style>"#))
            .collect();
        let mut out = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut out);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("[Content_Types].xml", o).unwrap();
            w.write_all(b"<Types/>").unwrap();
            w.start_file("word/document.xml", o).unwrap();
            w.write_all(format!("<?xml version=\"1.0\"?>\n<w:document {NS}><w:body>{body}</w:body></w:document>").as_bytes()).unwrap();
            w.start_file("word/styles.xml", o).unwrap();
            w.write_all(format!("<?xml version=\"1.0\"?>\n<w:styles {NS}>{styles}</w:styles>").as_bytes()).unwrap();
            w.finish().unwrap();
        }
        out.into_inner()
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        read_entry(&mut z, name).unwrap()
    }

    // Port of tests/ooxml/style-cleaner.test.ts (end-to-end).
    #[test]
    fn removes_junk_remaps_tags_unwraps_links_keeps_protected() {
        let bytes = build(
            concat!(
                r#"<w:p><w:pPr><w:pStyle w:val="Tags"/></w:pPr><w:r><w:t>A tag</w:t></w:r></w:p>"#,
                r#"<w:p><w:pPr><w:pStyle w:val="JunkStyle"/></w:pPr><w:r><w:t>junk styled</w:t></w:r></w:p>"#,
                r#"<w:p><w:pPr><w:pStyle w:val="ProtectMe"/></w:pPr><w:r><w:t>protected text</w:t></w:r></w:p>"#,
                r#"<w:p><w:hyperlink r:id="rId1"><w:r><w:t>link text</w:t></w:r></w:hyperlink></w:p>"#,
            ),
            &[("paragraph", "Tags", "Tags"), ("paragraph", "JunkStyle", "Junk Style"), ("paragraph", "ProtectMe", "Protect Me")],
        );
        let out = clean_document_bytes(&bytes, CleanOptions { protected_style_names: vec!["Protect Me".into()], progress: None }).unwrap();
        let styles = part(&out, "word/styles.xml");
        let doc = part(&out, "word/document.xml");
        assert!(!styles.contains(r#"w:styleId="JunkStyle""#));
        assert!(styles.contains(r#"w:styleId="ProtectMe""#));
        assert!(styles.contains(r#"w:styleId="Heading4""#) && styles.contains(r#"<w:name w:val="heading 4"/>"#));
        assert!(!styles.contains(r#"w:styleId="Tags""#));
        assert!(!doc.contains(r#"w:val="Tags""#));
        assert!(!doc.contains("hyperlink") && doc.contains("link text"));
        assert!(doc.contains(r#"<w:pStyle w:val="Heading4"/>"#));
    }

    #[test]
    fn leaves_no_dangling_style_references() {
        let bytes = build(r#"<w:p><w:pPr><w:pStyle w:val="Tags"/></w:pPr><w:r><w:t>tag</w:t></w:r></w:p>"#, &[("paragraph", "Tags", "Tags")]);
        let out = clean_document_bytes(&bytes, CleanOptions::default()).unwrap();
        let styles = part(&out, "word/styles.xml");
        let doc = part(&out, "word/document.xml");
        let ids: HashSet<String> = regex::Regex::new(r#"w:styleId="([^"]+)""#).unwrap().captures_iter(&styles).map(|c| c[1].to_string()).collect();
        let re = regex::Regex::new(r#"<w:(?:pStyle|rStyle|basedOn|link|next) w:val="([^"]+)""#).unwrap();
        for c in re.captures_iter(&doc).chain(re.captures_iter(&styles)) {
            assert!(ids.contains(&c[1]), "dangling {}", &c[1]);
        }
    }

    #[test]
    fn direct_formatting_becomes_styles() {
        // A tag, then a cite line (bold → Style13ptBold), then card text with
        // underline (→ StyleUnderline) and bold+underline (→ Emphasis).
        let bytes = build(
            concat!(
                r#"<w:p><w:pPr><w:pStyle w:val="Heading4"/></w:pPr><w:r><w:t>Tag</w:t></w:r></w:p>"#,
                r#"<w:p><w:r><w:rPr><w:b/><w:sz w:val="26"/></w:rPr><w:t>Smith 24</w:t></w:r><w:r><w:t> professor</w:t></w:r></w:p>"#,
                r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Arial"/><w:u w:val="single"/></w:rPr><w:t>read</w:t></w:r><w:r><w:rPr><w:b/><w:u w:val="single"/></w:rPr><w:t>key</w:t></w:r></w:p>"#,
            ),
            &[("paragraph", "Heading4", "heading 4")],
        );
        let doc = part(&clean_document_bytes(&bytes, CleanOptions::default()).unwrap(), "word/document.xml");
        assert!(doc.contains(r#"<w:rStyle w:val="Style13ptBold"/></w:rPr><w:t>Smith 24"#), "{doc}");
        assert!(doc.contains(r#"<w:rStyle w:val="StyleUnderline"/></w:rPr><w:t>read"#), "{doc}");
        assert!(doc.contains(r#"<w:rStyle w:val="Emphasis"/></w:rPr><w:t>key"#), "{doc}");
        assert!(!doc.contains("rFonts") && !doc.contains("w:jc"));
    }

    #[test]
    fn lists_template_style_names() {
        let bytes = build("", &[("paragraph", "B", "beta"), ("character", "A", "Alpha"), ("paragraph", "A2", "Alpha")]);
        assert_eq!(template_style_names(&bytes).unwrap(), vec![("Alpha".into(), "character".into()), ("beta".into(), "paragraph".into())]);
    }

    #[test]
    fn not_a_zip_is_reported() {
        assert!(clean_document_bytes(b"nope", CleanOptions::default()).unwrap_err().starts_with("Not a .docx file"));
    }
}
