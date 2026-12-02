//! Card sharing's client-side rules: groups of recipients, blocked senders,
//! the recent-senders ledger, and an inbox message's own tags
//! (`settings.ts`' `sanitizePairingGroups` / `sanitizePairingStarred`,
//! `send-to-starred.ts`, `pairing/inbox-store.ts`). Pure: the mailbox, the
//! settings and the screens are in the app.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// A code the way settings keep it: trimmed, no inner whitespace.
pub fn normalize_code(c: &str) -> String {
    c.split_whitespace().collect()
}

/// Whether a sender is blocked (`filterBlockedItems`): compared after
/// normalizing; an unsigned item (no sender code) is never blocked, and a
/// blank entry in the list matches nothing.
pub fn is_blocked(sender_code: &str, blocked: &[String]) -> bool {
    let code = normalize_code(sender_code);
    !code.is_empty() && blocked.iter().map(|b| normalize_code(b)).any(|b| !b.is_empty() && b == code)
}

/// Someone who recently sent you a card or an invite, so they can be blocked
/// (or saved as a recipient) after the item is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentSender {
    pub code: String,
    pub name: String,
    pub at: u64,
}

pub const RECENT_SENDERS_CAP: usize = 10;

/// `mergeRecentSenders`: fold `(code, name, received_at)` items into the
/// ledger, deduped by normalized code (the newest name and time win), newest
/// first, capped. Items with no code are ignored.
pub fn merge_recent_senders(existing: &[RecentSender], items: &[(String, String, u64)], cap: usize) -> Vec<RecentSender> {
    let mut by: std::collections::HashMap<String, RecentSender> = std::collections::HashMap::new();
    for r in existing {
        let code = normalize_code(&r.code);
        if !code.is_empty() {
            by.insert(code, r.clone());
        }
    }
    for (raw, name, at) in items {
        let code = normalize_code(raw);
        if code.is_empty() {
            continue;
        }
        let incoming = name.trim();
        let prev = by.get(&code);
        let prev_at = prev.map(|p| p.at);
        let new_name = if !incoming.is_empty() && prev_at.map_or(true, |p| *at >= p) { incoming.to_string() } else { prev.map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| incoming.to_string()) };
        by.insert(code, RecentSender { code: raw.clone(), name: new_name, at: (*at).max(prev_at.unwrap_or(0)) });
    }
    let mut v: Vec<RecentSender> = by.into_values().collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then(a.code.cmp(&b.code)));
    v.truncate(cap);
    v
}

pub const TAG_MAX_LEN: usize = 40;
pub const TAGS_MAX: usize = 30;

/// One tag as stored (`cleanInboxTag`): single spaces, trimmed, capped; empty if nothing is left.
pub fn clean_tag(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TAG_MAX_LEN).collect::<String>().trim().to_string()
}

/// A tag list as stored (`cleanInboxTags`): each cleaned, blanks dropped, one
/// of each ignoring case (the first spelling wins), capped in number.
pub fn clean_tags(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for r in raw {
        let t = clean_tag(r);
        if t.is_empty() || !seen.insert(t.to_lowercase()) {
            continue;
        }
        out.push(t);
        if out.len() >= TAGS_MAX {
            break;
        }
    }
    out
}

/// Every tag in use across messages (`allTags`): one spelling per tag, sorted ignoring case.
pub fn all_tags<'a>(lists: impl IntoIterator<Item = &'a [String]>) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for l in lists {
        for t in l {
            seen.entry(t.to_lowercase()).or_insert_with(|| t.clone());
        }
    }
    let mut v: Vec<String> = seen.into_values().collect();
    v.sort_by_key(|t| t.to_lowercase());
    v
}

/// A message's tags with `tag` ticked or unticked (`toggle` in the tag pop-up).
pub fn toggle_tag(tags: &[String], tag: &str) -> Vec<String> {
    let key = tag.to_lowercase();
    if tags.iter().any(|t| t.to_lowercase() == key) {
        tags.iter().filter(|t| t.to_lowercase() != key).cloned().collect()
    } else {
        let mut v = tags.to_vec();
        v.push(tag.to_string());
        clean_tags(&v)
    }
}

/// Whether a message passes a tag filter (it needs at least one of the tags; none selected = any).
pub fn passes_tag_filter(item_tags: &[String], filter: &[String]) -> bool {
    filter.is_empty() || item_tags.iter().any(|t| filter.iter().any(|f| f.eq_ignore_ascii_case(t) || f.to_lowercase() == t.to_lowercase()))
}

/// A named set of recipients (`PairingGroup`): sending to it fans the card out to every member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub label: String,
    pub member_codes: Vec<String>,
}

/// `sanitizePairingGroups`: a group needs a label (80 characters at most); an
/// id that is missing or repeated is replaced; members are kept only if they
/// are known recipients, once each.
pub fn sanitize_groups(groups: Vec<Group>, known_codes: &[String], new_id: &mut dyn FnMut() -> String) -> Vec<Group> {
    let known: BTreeSet<&str> = known_codes.iter().map(String::as_str).filter(|c| !c.is_empty()).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for g in groups {
        let label: String = g.label.trim().chars().take(80).collect::<String>().trim().to_string();
        if label.is_empty() {
            continue;
        }
        let mut id = g.id.trim().to_string();
        if id.is_empty() || seen.contains(&id) {
            id = new_id();
        }
        let mut members: Vec<String> = Vec::new();
        for c in g.member_codes.iter().map(|c| c.trim().to_string()) {
            if known.contains(c.as_str()) && !members.contains(&c) {
                members.push(c);
            }
        }
        seen.insert(id.clone());
        out.push(Group { id, label, member_codes: members });
    }
    out
}

/// A send target: who gets it, the label for "Sent to …", and the group name
/// stamped on the card (`via`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub recipients: Vec<(String, String)>,
    pub label: String,
    pub via: Option<String>,
}

/// A group's reachable members, in the group's order (one may have been removed as a recipient).
pub fn group_target(g: &Group, contacts: &[(String, String)]) -> Target {
    let recipients: Vec<(String, String)> = g.member_codes.iter().filter_map(|c| contacts.iter().find(|(_, code)| code == c).cloned()).collect();
    Target { recipients, label: if g.label.is_empty() { "Group".into() } else { g.label.clone() }, via: Some(g.label.clone()) }
}

/// What is starred: one recipient (by code) or one group (by id).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "ref", rename_all = "lowercase")]
pub enum Starred {
    Partner(String),
    Group(String),
}

/// `resolveStarredTarget`: the starred recipient or group as a target, or none
/// if what was starred no longer exists.
pub fn starred_target(star: Option<&Starred>, contacts: &[(String, String)], groups: &[Group]) -> Option<Target> {
    match star? {
        Starred::Partner(code) => {
            let (name, c) = contacts.iter().find(|(_, c)| c == code && !c.is_empty())?;
            Some(Target { recipients: vec![(name.clone(), c.clone())], label: if name.is_empty() { c.clone() } else { name.clone() }, via: None })
        }
        Starred::Group(id) => Some(group_target(groups.iter().find(|g| &g.id == id)?, contacts)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn blocking_compares_normalized_codes_and_never_blocks_the_unsigned() {
        let blocked = vec![s("  cmk1.abc def "), s(""), s("   ")];
        assert!(is_blocked("cmk1.abcdef", &blocked));
        assert!(is_blocked(" cmk1. abcdef", &blocked));
        assert!(!is_blocked("cmk1.other", &blocked));
        // An unsigned item is not matched by a stray blank in the list.
        assert!(!is_blocked("", &blocked));
        assert!(!is_blocked("   ", &blocked));
        assert!(!is_blocked("cmk1.abcdef", &[]));
    }

    #[test]
    fn the_recent_senders_ledger_dedupes_orders_and_caps() {
        let led = merge_recent_senders(&[], &[(s("A"), s("Ann"), 10), (s("B"), s("Bo"), 30), (s("A"), s("Annie"), 20), (s(""), s("Nobody"), 99)], 10);
        assert_eq!(led.iter().map(|r| (r.code.as_str(), r.name.as_str(), r.at)).collect::<Vec<_>>(), [("B", "Bo", 30), ("A", "Annie", 20)]);
        // An older message doesn't replace a newer name or time, but fills a blank one.
        let led = merge_recent_senders(&led, &[(s("A"), s("Old name"), 5)], 10);
        assert_eq!((led[1].name.as_str(), led[1].at), ("Annie", 20));
        let led = merge_recent_senders(&[RecentSender { code: s("C"), name: s(""), at: 1 }], &[(s("C"), s("Cy"), 0)], 10);
        assert_eq!(led[0].name, "Cy");
        // Spacing in a code doesn't make a second sender.
        let led = merge_recent_senders(&[], &[(s("x y"), s("X"), 1), (s("xy"), s("X2"), 2)], 10);
        assert_eq!(led.len(), 1);
        // Capped, newest first.
        let many: Vec<(String, String, u64)> = (0..25).map(|i| (format!("c{i}"), format!("n{i}"), i as u64)).collect();
        let led = merge_recent_senders(&[], &many, RECENT_SENDERS_CAP);
        assert_eq!((led.len(), led[0].code.as_str()), (10, "c24"));
    }

    #[test]
    fn tags_are_cleaned_deduped_and_capped() {
        assert_eq!(clean_tag("  two   words  "), "two words");
        assert_eq!(clean_tag("   "), "");
        assert_eq!(clean_tag(&"x".repeat(60)).chars().count(), TAG_MAX_LEN);
        assert_eq!(clean_tags(&[s("Aff"), s("aff"), s(" "), s("Neg"), s("AFF")]), ["Aff", "Neg"], "the first spelling wins");
        let many: Vec<String> = (0..50).map(|i| format!("t{i}")).collect();
        assert_eq!(clean_tags(&many).len(), TAGS_MAX);
    }

    #[test]
    fn the_tag_popup_ticks_unticks_and_lists_every_tag_once() {
        let mine = vec![s("Aff")];
        assert_eq!(toggle_tag(&mine, "neg"), ["Aff", "neg"]);
        assert_eq!(toggle_tag(&mine, "AFF"), Vec::<String>::new());
        let a = vec![s("zeta"), s("Alpha")];
        let b = vec![s("alpha"), s("Beta")];
        assert_eq!(all_tags([a.as_slice(), b.as_slice()]), ["Alpha", "Beta", "zeta"]);
        assert!(passes_tag_filter(&a, &[]));
        assert!(passes_tag_filter(&a, &[s("ALPHA"), s("other")]));
        assert!(!passes_tag_filter(&a, &[s("beta")]));
    }

    #[test]
    fn groups_keep_a_label_a_unique_id_and_known_members_once() {
        let known = vec![s("c1"), s("c2")];
        let mut n = 0;
        let mut next = || {
            n += 1;
            format!("grp-{n}")
        };
        let g = |id: &str, label: &str, m: &[&str]| Group { id: s(id), label: s(label), member_codes: m.iter().map(|x| s(x)).collect() };
        let out = sanitize_groups(vec![g("a", " Smith/Jones ", &["c1", "c9", "c1", " c2 "]), g("a", "Dup id", &["c2"]), g("", "No id", &[]), g("z", "   ", &["c1"])], &known, &mut next);
        assert_eq!(out.iter().map(|g| (g.id.as_str(), g.label.as_str())).collect::<Vec<_>>(), [("a", "Smith/Jones"), ("grp-1", "Dup id"), ("grp-2", "No id")]);
        assert_eq!(out[0].member_codes, ["c1", "c2"]);
        assert_eq!(sanitize_groups(vec![g("q", &"L".repeat(120), &[])], &known, &mut next)[0].label.chars().count(), 80);
    }

    #[test]
    fn a_group_send_reaches_its_known_members_in_order_with_its_name_stamped() {
        let contacts = vec![(s("Ann"), s("c1")), (s("Bo"), s("c2")), (s("Cy"), s("c3"))];
        let g = Group { id: s("g"), label: s("Team"), member_codes: vec![s("c3"), s("c9"), s("c1")] };
        let t = group_target(&g, &contacts);
        assert_eq!(t.recipients, [(s("Cy"), s("c3")), (s("Ann"), s("c1"))]);
        assert_eq!((t.label.as_str(), t.via.as_deref()), ("Team", Some("Team")));
    }

    #[test]
    fn the_starred_target_is_a_recipient_or_a_group_and_vanishes_with_it() {
        let contacts = vec![(s("Ann"), s("c1")), (s(""), s("c2"))];
        let groups = vec![Group { id: s("g"), label: s("Team"), member_codes: vec![s("c1")] }];
        let p = starred_target(Some(&Starred::Partner(s("c1"))), &contacts, &groups).unwrap();
        assert_eq!((p.label.as_str(), p.via), ("Ann", None));
        // A recipient with no name is labelled by its code.
        assert_eq!(starred_target(Some(&Starred::Partner(s("c2"))), &contacts, &groups).unwrap().label, "c2");
        let g = starred_target(Some(&Starred::Group(s("g"))), &contacts, &groups).unwrap();
        assert_eq!((g.recipients.len(), g.via.as_deref()), (1, Some("Team")));
        assert!(starred_target(Some(&Starred::Partner(s("gone"))), &contacts, &groups).is_none());
        assert!(starred_target(Some(&Starred::Group(s("gone"))), &contacts, &groups).is_none());
        assert!(starred_target(None, &contacts, &groups).is_none());
        // How it is stored: {kind, ref}.
        assert_eq!(serde_json::to_string(&Starred::Group(s("g"))).unwrap(), r#"{"kind":"group","ref":"g"}"#);
    }
}
