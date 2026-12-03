//! AI edit coordination (`src/editor/ai/edit-coordinator.ts`).
//!
//! An AI operation applies its edit after a slow model call, so the place
//! it captured must follow the document while it waits. A *lease* claims a
//! region for one operation. The ProseMirror original remaps the region
//! through every transaction's step map; this editor has snapshots rather
//! than steps, so [`map_pos`] derives the mapping by comparing the document
//! before and after a change (paragraphs in common at the start and end are
//! unchanged, and inside a single changed paragraph the common leading and
//! trailing characters are).
//!
//! Edits outside a lease just shift it. Edits inside it are refused (the
//! app undoes them and flashes the region); a collaborator's edit that
//! lands inside it releases the lease, since the operation's plan is stale.

use crate::edit::Pos;
use crate::model::{Doc, Para};

fn eq_para(a: &Para, b: &Para) -> bool {
    a == b
}

fn common_prefix_chars(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

fn common_suffix_chars(a: &str, b: &str, cap: usize) -> usize {
    a.chars().rev().zip(b.chars().rev()).take(cap).take_while(|(x, y)| x == y).count()
}

/// Where `p` of `old` lands in `new`, and whether the text it sat in was
/// replaced (deleted). `assoc` > 0 binds to the right of an insertion at
/// the position, < 0 to the left (a lease's start binds right and its end
/// left, so an insertion at an edge stays outside the region).
pub fn map_pos(old: &[Para], new: &[Para], p: Pos, assoc: i8) -> (Pos, bool) {
    let mut pre = 0;
    while pre < old.len() && pre < new.len() && eq_para(&old[pre], &new[pre]) {
        pre += 1;
    }
    if pre == old.len() && pre == new.len() {
        return (p, false);
    }
    let mut suf = 0;
    while suf < old.len() - pre && suf < new.len() - pre && eq_para(&old[old.len() - 1 - suf], &new[new.len() - 1 - suf]) {
        suf += 1;
    }
    let (old_mid_end, new_mid_end) = (old.len() - suf, new.len() - suf);
    if p.para < pre {
        return (p, false);
    }
    if p.para >= old_mid_end {
        let shifted = p.para + new.len() - old.len();
        return (Pos::new(shifted, p.offset), false);
    }
    // Inside the changed block of paragraphs.
    if old_mid_end - pre == 1 && new_mid_end - pre == 1 {
        let (o, n) = (old[pre].text(), new[pre].text());
        let pre_c = common_prefix_chars(&o, &n);
        let (oc, nc) = (o.chars().count(), n.chars().count());
        let suf_c = common_suffix_chars(&o, &n, oc.min(nc) - pre_c.min(oc.min(nc)));
        let (old_end, new_end) = (oc - suf_c, nc - suf_c);
        let off = p.offset;
        let shift = |o: usize| (o as isize + new_end as isize - old_end as isize).max(0) as usize;
        let pos = |o: usize| Pos::new(pre, o);
        if off < pre_c {
            return (pos(off), false);
        }
        if off > old_end {
            return (pos(shift(off)), false);
        }
        if pre_c == old_end {
            // A pure insertion point.
            return (pos(if assoc > 0 { new_end } else { pre_c }), false);
        }
        if off == pre_c {
            return (pos(pre_c), false);
        }
        if off == old_end {
            return (pos(new_end), false);
        }
        return (pos(if assoc < 0 { pre_c } else { new_end }), true);
    }
    // Several paragraphs changed: collapse to the block's edge.
    let at = if assoc < 0 || new_mid_end == pre { Pos::new(pre, 0) } else { Pos::new(new_mid_end - 1, new[new_mid_end - 1].len()) };
    (at, true)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub id: u64,
    pub label: String,
    pub from: Pos,
    pub to: Pos,
}

#[derive(Default, Debug)]
pub struct Coordinator {
    pub leases: Vec<Lease>,
    next: u64,
}

/// What a document change did to the leases.
#[derive(Default, Debug, PartialEq)]
pub struct Remap {
    /// Leases whose content was edited (a user edit: refuse it).
    pub touched: Vec<u64>,
    /// Leases dropped because their region collapsed.
    pub gone: Vec<u64>,
}

fn region_text(paras: &[Para], from: Pos, to: Pos) -> Option<Vec<Para>> {
    if from.para >= paras.len() || to.para >= paras.len() || to < from {
        return None;
    }
    let mut d = Doc::new(paras.to_vec());
    let _ = &mut d;
    Some(d.slice(from, to))
}

impl Coordinator {
    pub fn is_empty(&self) -> bool {
        self.leases.is_empty()
    }

    /// Claim `[from, to]` for one operation. None when it overlaps a live
    /// lease (a same-region operation is already running).
    pub fn claim(&mut self, from: Pos, to: Pos, label: &str) -> Option<u64> {
        let (from, to) = if to < from { (to, from) } else { (from, to) };
        if self.leases.iter().any(|l| from < l.to && l.from < to) {
            return None;
        }
        self.next += 1;
        let id = self.next;
        self.leases.push(Lease { id, label: label.into(), from, to });
        Some(id)
    }

    pub fn release(&mut self, id: u64) {
        self.leases.retain(|l| l.id != id);
    }

    pub fn region(&self, id: u64) -> Option<(Pos, Pos)> {
        self.leases.iter().find(|l| l.id == id).map(|l| (l.from, l.to))
    }

    /// Live ranges for advisory surfaces (the partner's "AI is editing here").
    pub fn ranges(&self) -> Vec<(Pos, Pos, String)> {
        self.leases.iter().map(|l| (l.from, l.to, l.label.clone())).collect()
    }

    /// The document went from `old` to `new`. Shift every lease; report the
    /// ones whose content changed.
    pub fn remap(&mut self, old: &[Para], new: &[Para]) -> Remap {
        let mut out = Remap::default();
        let mut keep = Vec::new();
        for l in self.leases.drain(..) {
            let (f, fd) = map_pos(old, new, l.from, 1);
            let (t, td) = map_pos(old, new, l.to, -1);
            if fd || td {
                out.touched.push(l.id);
            } else if t.para != f.para || t.offset != f.offset {
                // Length unchanged or not, compare the region's content.
                let before = region_text(old, l.from, l.to);
                let after = region_text(new, f, t);
                if before.is_none() || after.is_none() || before.unwrap() != after.unwrap() {
                    out.touched.push(l.id);
                }
            }
            if t <= f {
                out.gone.push(l.id);
                continue;
            }
            keep.push(Lease { from: f, to: t, ..l });
        }
        self.leases = keep;
        out
    }

    /// A collaborator's edit already merged into the shared document can't
    /// be refused: a lease it touched is released instead.
    pub fn release_touched(&mut self, touched: &[u64]) {
        self.leases.retain(|l| !touched.contains(&l.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn paras(t: &[&str]) -> Vec<Para> {
        t.iter().map(|s| Para::text_para(Kind::Normal, s)).collect()
    }

    #[test]
    fn positions_follow_edits_around_them() {
        let old = paras(&["aaa", "bbb", "ccc"]);
        // A paragraph inserted before.
        let new = paras(&["zzz", "aaa", "bbb", "ccc"]);
        assert_eq!(map_pos(&old, &new, Pos::new(1, 2), 1), (Pos::new(2, 2), false));
        // Text typed earlier in the same paragraph.
        let new = paras(&["aaa", "bXXbb", "ccc"]);
        assert_eq!(map_pos(&old, &new, Pos::new(1, 3), 1), (Pos::new(1, 5), false));
        assert_eq!(map_pos(&old, &new, Pos::new(1, 0), 1), (Pos::new(1, 0), false));
        // An insertion exactly at a position: right-binding goes after, left before.
        let new = paras(&["aaa", "bbbQ", "ccc"]);
        assert_eq!(map_pos(&old, &new, Pos::new(1, 3), 1), (Pos::new(1, 4), false));
        assert_eq!(map_pos(&old, &new, Pos::new(1, 3), -1), (Pos::new(1, 3), false));
        // Deleting a paragraph before pulls everything up.
        let new = paras(&["bbb", "ccc"]);
        assert_eq!(map_pos(&old, &new, Pos::new(2, 1), 1), (Pos::new(1, 1), false));
    }

    #[test]
    fn a_lease_shifts_for_outside_edits_and_flags_inside_ones() {
        let old = paras(&["aaa", "bbb", "ccc"]);
        let mut c = Coordinator::default();
        let id = c.claim(Pos::new(1, 0), Pos::new(1, 3), "cite").unwrap();
        assert!(c.claim(Pos::new(1, 1), Pos::new(2, 1), "x").is_none(), "overlap refused");
        assert!(c.claim(Pos::new(2, 0), Pos::new(2, 2), "y").is_some(), "disjoint is fine");
        // Insert a paragraph above: shifted, not touched.
        let new = paras(&["top", "aaa", "bbb", "ccc"]);
        let r = c.remap(&old, &new);
        assert!(r.touched.is_empty());
        assert_eq!(c.region(id), Some((Pos::new(2, 0), Pos::new(2, 3))));
        // Typing at the very edges stays outside the region.
        let new2 = paras(&["top", "aaa", "Qbbb", "ccc"]);
        let r = c.remap(&new, &new2);
        assert!(r.touched.is_empty());
        assert_eq!(c.region(id), Some((Pos::new(2, 1), Pos::new(2, 4))));
        // Typing inside is an edit to the leased text.
        let new3 = paras(&["top", "aaa", "QbXbb", "ccc"]);
        let r = c.remap(&new2, &new3);
        assert_eq!(r.touched, vec![id]);
    }

    #[test]
    fn a_collapsed_lease_is_dropped() {
        let old = paras(&["aaa", "bbb", "ccc"]);
        let mut c = Coordinator::default();
        let id = c.claim(Pos::new(1, 0), Pos::new(1, 3), "x").unwrap();
        let r = c.remap(&old, &paras(&["aaa", "ccc"]));
        assert!(r.gone.contains(&id));
        assert!(c.is_empty());
    }
}
