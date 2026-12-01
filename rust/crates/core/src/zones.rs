//! Linked copies (`transclusion_ref`) and live views (`self_ref`): the
//! pure core of `src/editor/transclusion.ts` / `transclusion-actions.ts` /
//! `transclusion-divergence.ts`, on the flat paragraph model.

use std::path::{Path, PathBuf};

use crate::edit::Pos;
use crate::model::*;
use crate::native::{content_hash, shape_hash};

/// " › " (space, U+203A, space).
pub const CRUMB_SEP: &str = " \u{203A} ";

/// "SourceFile › Heading" (`crumbLabel`), dropping `.cmir`.
pub fn crumb_label(source_name: &str, heading: &str) -> String {
    let base = source_name.strip_suffix(".cmir").or_else(|| source_name.strip_suffix(".CMIR")).unwrap_or(source_name);
    if base.is_empty() { heading.to_string() } else { format!("{base}{CRUMB_SEP}{heading}") }
}

/// Content pulled into a zone keeps only plain content (nested zones are
/// flattened) and gets fresh heading ids (`prepareZoneContent`).
pub fn prepare_content(mut content: Vec<Para>, zone: u32) -> Vec<Para> {
    for p in &mut content {
        p.zone = Some(zone);
        if p.kind.is_heading() {
            p.id = Some(new_heading_id());
        }
        p.touch();
    }
    content
}

fn plain(paras: &[Para]) -> Vec<Para> {
    paras.iter().cloned().map(|mut p| {
        p.zone = None;
        p
    }).collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum ZoneError {
    NoSection,
    EmptySection,
    NotAZone,
}

impl std::fmt::Display for ZoneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ZoneError::NoSection => "that heading isn't in the source any more",
            ZoneError::EmptySection => "that heading has nothing under it",
            ZoneError::NotAZone => "not a linked copy",
        })
    }
}

impl Doc {
    /// Insert a linked copy of `heading_id` from `source` at `at`.
    /// `source_ref` is " self" for a copy of this document's own section.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_zone(
        &mut self,
        at: Pos,
        source: &Doc,
        heading_id: &str,
        source_ref: &str,
        source_abs: &str,
        source_name: &str,
        live_view: bool,
        now_ms: f64,
    ) -> Result<Pos, ZoneError> {
        let (content, label, _) = source.extract_section(heading_id).ok_or(ZoneError::NoSection)?;
        if content.is_empty() {
            return Err(ZoneError::EmptySection);
        }
        let id = self.new_zone_id();
        let content = prepare_content(plain(&content), id);
        let z = Zone {
            id,
            live_view,
            source_ref: source_ref.into(),
            source_ref_base: "doc".into(),
            source_heading_id: heading_id.into(),
            source_abs: source_abs.into(),
            source_content_hash: content_hash(&content),
            source_shape_hash: shape_hash(&content),
            last_refreshed: now_ms,
            source_label: crumb_label(source_name, &label),
        };
        self.zones.push(z);
        let end = self.insert_blocks(at, &content);
        // insert_blocks mints fresh heading ids: hash what actually landed.
        let landed = self.zone_paras(id);
        let z = self.zones.iter_mut().find(|z| z.id == id).unwrap();
        z.source_content_hash = content_hash(&landed);
        z.source_shape_hash = shape_hash(&landed);
        Ok(end)
    }

    /// Paragraphs of a zone.
    pub fn zone_paras(&self, id: u32) -> Vec<Para> {
        self.zone_range(id).map(|r| self.paras[r].to_vec()).unwrap_or_default()
    }

    /// Edited locally since the last pull (`isZoneEdited`).
    pub fn zone_edited(&self, id: u32) -> bool {
        match self.zone(id) {
            Some(z) => content_hash(&self.zone_paras(id)) != z.source_content_hash,
            None => false,
        }
    }

    /// The source has moved on since the last pull (`zoneDiverged`):
    /// `source_section` is a fresh read of the source section.
    pub fn zone_diverged(&self, id: u32, source_section: &[Para]) -> bool {
        let Some(z) = self.zone(id) else { return false };
        let reference = if !z.source_shape_hash.is_empty() {
            z.source_shape_hash.clone()
        } else if !self.zone_edited(id) {
            shape_hash(&self.zone_paras(id))
        } else {
            return false;
        };
        shape_hash(&plain(source_section)) != reference
    }

    /// Replace a zone's content with a fresh read of its source
    /// (`refreshZoneAtPos`).
    pub fn refresh_zone(&mut self, id: u32, source: &Doc, source_name: Option<&str>, now_ms: f64) -> Result<(), ZoneError> {
        let range = self.zone_range(id).ok_or(ZoneError::NotAZone)?;
        let heading = self.zone(id).ok_or(ZoneError::NotAZone)?.source_heading_id.clone();
        let (content, label, _) = source.extract_section(&heading).ok_or(ZoneError::NoSection)?;
        if content.is_empty() {
            return Err(ZoneError::EmptySection);
        }
        let content = prepare_content(plain(&content), id);
        let (h, sh) = (content_hash(&content), shape_hash(&content));
        self.paras.splice(range, content);
        let z = self.zones.iter_mut().find(|z| z.id == id).unwrap();
        z.source_content_hash = h;
        z.source_shape_hash = sh;
        z.last_refreshed = now_ms;
        let name = source_name.map(str::to_string).unwrap_or_else(|| {
            z.source_label.split_once(CRUMB_SEP).map(|(a, _)| a.to_string()).unwrap_or_default()
        });
        z.source_label = crumb_label(if z.source_ref == SELF_SOURCE_REF || z.live_view { "" } else { &name }, &label);
        Ok(())
    }

    /// Turn a zone back into ordinary content (`detachZoneAtPos`).
    pub fn detach_zone(&mut self, id: u32) {
        for p in &mut self.paras {
            if p.zone == Some(id) {
                p.zone = None;
                p.touch();
            }
        }
        self.zones.retain(|z| z.id != id);
    }
}

/// `relativeSourceRef`: `to_file` relative to `from_file`'s folder, with
/// forward slashes. None across drives.
pub fn relative_source_ref(from_file: &str, to_file: &str) -> Option<String> {
    fn split(p: &str) -> (String, Vec<String>) {
        let s = p.replace('\\', "/");
        let (drive, rest) = match s.as_bytes() {
            [d, b':', b'/', ..] if d.is_ascii_alphabetic() => (s[..2].to_uppercase(), s[2..].to_string()),
            _ => (String::new(), s.clone()),
        };
        (drive, rest.split('/').filter(|x| !x.is_empty() && *x != ".").map(str::to_string).collect())
    }
    let (fd, fs) = split(from_file);
    let (td, ts) = split(to_file);
    if fd != td {
        return None;
    }
    let from_dir = &fs[..fs.len().saturating_sub(1)];
    let mut common = 0;
    while common < from_dir.len() && common < ts.len() && from_dir[common] == ts[common] {
        common += 1;
    }
    let mut rel: Vec<String> = std::iter::repeat_n("..".to_string(), from_dir.len() - common).collect();
    rel.extend(ts[common..].iter().cloned());
    Some(if rel.is_empty() { ".".into() } else { rel.join("/") })
}

/// Where a zone's source file is on this machine: its absolute path if that
/// still exists (the tie-breaker), else `source_ref` next to the document.
pub fn resolve_source(doc_path: Option<&Path>, z: &Zone) -> Option<PathBuf> {
    if !z.source_abs.is_empty() && Path::new(&z.source_abs).is_file() {
        return Some(PathBuf::from(&z.source_abs));
    }
    let dir = doc_path?.parent()?;
    let p = dir.join(z.source_ref.replace('\\', "/"));
    p.is_file().then_some(p)
}
