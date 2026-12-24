//! The Electron app's settings, read into this app's (Settings → General →
//! CardMirror Native → Switch there; `settings.exportObject()`).
//!
//! Every key of that app is either read in `apply` or listed in `NOT_COPIED`
//! with the reason, which a test checks against its real list of keys. A
//! value of the wrong shape is skipped, leaving what this app had.

use std::cell::RefCell;
use std::collections::BTreeSet;

use cardmirror_core::cites::RefHighlight;
use cardmirror_core::condense::HeadingMode;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::Settings;

/// Keys that stay behind, and why.
pub const NOT_COPIED: &[(&str, &str)] = &[
    ("anthropicApiKey", "an API key: never written to a file"),
    ("openrouterApiKey", "an API key"),
    ("geminiApiKey", "an API key"),
    ("googleTranslateApiKey", "an API key"),
    ("myMemoryEmail", "kept with the API keys"),
    ("pairingOwnCode", "the pairing code belongs to that install"),
    ("pairingConnectedUntil", "part of that install's pairing"),
    ("pairingMirrorPartner", "part of that install's pairing"),
    ("readMode", "one window's state"),
    ("autosaveEnabled", "one window's state"),
    ("navPaneVisible", "one window's state"),
    ("navWidth", "a panel's width: this app keeps its own"),
    ("commentsColumnWidth", "a panel's width: this app keeps its own"),
    ("hasSeenUiTour", "this app's tour is its own"),
    ("hasSeenCutInPlaceNotice", "a notice this app doesn't have"),
    ("hasSeenWindowKeysOffer", "an offer this app doesn't have"),
    ("voiceInputDeviceId", "a browser's id for a microphone, not its name"),
    ("voiceModelEngine", "there is one engine"),
    ("aiLocalCiteModel", "there is one model"),
    ("mobileLayout", "the web edition's"),
    ("gestureZoom", "not in either app's Settings"),
    ("openMultipleFiles", "not in either app's Settings"),
    ("openReplacesUntitled", "not in either app's Settings"),
    ("paceGuidesSkipCrossEx", "not in either app's Settings"),
    ("timerPosition", "not in either app's Settings"),
    ("timerSyncPreview", "not in either app's Settings"),
];

struct In<'a> {
    map: &'a Map<String, Value>,
    /// Every key asked for.
    read: RefCell<BTreeSet<String>>,
}

impl In<'_> {
    fn raw(&self, key: &str) -> Option<&Value> {
        self.read.borrow_mut().insert(key.to_string());
        self.map.get(key)
    }
    /// Copy a value that has the same shape in both apps.
    fn to<T: DeserializeOwned>(&self, key: &str, into: &mut T) {
        if let Some(v) = self.raw(key).and_then(|v| serde_json::from_value(v.clone()).ok()) {
            *into = v;
        }
    }
    /// A switch this app keeps the other way round.
    fn not(&self, key: &str, into: &mut bool) {
        if let Some(b) = self.raw(key).and_then(Value::as_bool) {
            *into = !b;
        }
    }
    /// One of `allowed`.
    fn one(&self, key: &str, allowed: &[&str], into: &mut String) {
        if let Some(s) = self.raw(key).and_then(Value::as_str).filter(|s| allowed.contains(s)) {
            *into = s.to_string();
        }
    }
    /// Whether a choice is `yes`.
    fn is(&self, key: &str, yes: &str, into: &mut bool) {
        if let Some(s) = self.raw(key).and_then(Value::as_str) {
            *into = s == yes;
        }
    }
    /// A number kept in range; whole where `T` is.
    fn num<T: FromF64>(&self, key: &str, lo: f64, hi: f64, into: &mut T) {
        if let Some(n) = self.raw(key).and_then(Value::as_f64).filter(|n| n.is_finite()) {
            *into = T::from_f64(n.clamp(lo, hi));
        }
    }
    /// A color or name, or None for "none".
    fn maybe(&self, key: &str, into: &mut Option<String>) {
        match self.raw(key) {
            Some(Value::Null) => *into = None,
            Some(Value::String(s)) => *into = Some(s.clone()),
            _ => {}
        }
    }
    /// Text where this app keeps "the default" as None.
    fn unless(&self, key: &str, default: &str, into: &mut Option<String>) {
        if let Some(s) = self.raw(key).and_then(Value::as_str) {
            *into = (s != default).then(|| s.to_string());
        }
    }
    /// The object at `key`, read the same way.
    fn within(&self, key: &str, f: impl FnOnce(&In)) {
        if let Some(Value::Object(map)) = self.raw(key) {
            f(&In { map, read: Default::default() });
        }
    }
    fn list(&self, key: &str) -> Option<&Vec<Value>> {
        self.raw(key).and_then(Value::as_array)
    }
}

trait FromF64 {
    fn from_f64(n: f64) -> Self;
}
macro_rules! from_f64 { ($($t:ty => $n:ident $e:expr),*) => { $(impl FromF64 for $t { fn from_f64($n: f64) -> Self { $e } })* } }
from_f64!(f64 => n n, f32 => n n as f32, u8 => n n.round() as u8, u32 => n n.round() as u32, u64 => n n.round() as u64);

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Copy what the Electron app exported over `s`, leaving the rest of it.
pub fn apply(map: &Map<String, Value>, s: &mut Settings) {
    read(&In { map, read: Default::default() }, s);
}

fn read(i: &In, s: &mut Settings) {
    // General
    i.num("navMaxLevel", 1.0, 4.0, &mut s.outline_max_level);
    i.num("navSearchLevel", 0.0, 4.0, &mut s.nav_search_level);
    i.not("navSearchHideNonMatches", &mut s.nav_search_show_all);
    i.to("navSearchContent", &mut s.nav_search_content);
    i.not("autoApplyDiskChanges", &mut s.no_auto_apply_disk);
    i.to("multiDocWorkspace", &mut s.workspace);
    i.is("multiDocLayoutMode", "wide", &mut s.wide_layout);
    i.is("arrangeSpeechSide", "left", &mut s.arrange_speech_left);
    i.num("arrangeSpeechPct", 10.0, 90.0, &mut s.arrange_speech_pct);
    i.not("lastWorkspaceEnabled", &mut s.no_last_workspace);
    i.not("checkForUpdatesOnLaunch", &mut s.no_auto_update_check);
    i.num("updateChecksPausedUntil", 0.0, 1e15, &mut s.update_checks_paused_until);
    i.num("chromeScalePct", 50.0, 300.0, &mut s.chrome_scale_pct);
    i.to("flowHostOnLaunch", &mut s.flow_host_on_launch);
    i.to("editorSpellcheck", &mut s.spellcheck);
    i.not("spellcheckSkipNames", &mut s.spell_check_names);
    if let Some(on) = i.raw("pluginsEnabled").and_then(Value::as_bool) {
        // Which ones are on is kept beside that app's settings; the switch
        // sends the list along.
        let ids: Vec<String> = i.map.get("enabledPlugins").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
        s.plugins_enabled.retain(|p| p.starts_with("file:"));
        if on {
            s.plugins_enabled.extend(ids);
        }
    }
    i.to("pluginCommunityInstalls", &mut s.plugin_community);

    // Saving
    if let Some(t) = i.raw("speechDocFilenameTemplate").and_then(Value::as_str) {
        s.speech_template = if t == cardmirror_core::speechname::DEFAULT_TEMPLATE { String::new() } else { t.to_string() };
    }
    i.is("defaultSpeechDocFormat", "cmir", &mut s.speech_cmir);
    i.to("defaultSpeechDocFolder", &mut s.speech_folder);
    i.not("includeSpeechDocPocket", &mut s.speech_no_pocket);
    let p = &mut s.presets;
    i.to("prefixPresetSaveFilenames", &mut p.use_prefix);
    i.to("sendDocPrefix", &mut p.send_prefix);
    i.to("readDocPrefix", &mut p.read_prefix);
    i.to("markedDocPrefix", &mut p.marked_prefix);
    i.to("starredDocPrefix", &mut p.starred_prefix);
    for (dest, folder, into) in [
        ("sendDocDestination", "sendDocFolder", &mut p.send_folder),
        ("readDocDestination", "readDocFolder", &mut p.read_folder),
        ("markedCardsDestination", "markedCardsFolder", &mut p.marked_folder),
        ("starredDocDestination", "starredDocFolder", &mut p.starred_folder),
    ] {
        // An empty folder is this app's "beside the document".
        let mut fixed = !into.is_empty();
        i.is(dest, "fixedFolder", &mut fixed);
        i.to(folder, into);
        if !fixed {
            into.clear();
        }
    }
    i.one("defaultSaveFormat", &["docx", "cmir"], &mut s.prefs.default_format);
    for (key, into) in [("sendDocFormat", &mut p.send_cmir), ("readDocFormat", &mut p.read_cmir), ("markedDocFormat", &mut p.marked_cmir), ("starredDocFormat", &mut p.starred_cmir)] {
        match i.raw(key).and_then(Value::as_str) {
            Some("default") => *into = s.prefs.default_format == "cmir",
            Some(f) => *into = f == "cmir",
            None => {}
        }
    }
    i.is("sendDocNumbering", "remove", &mut p.send_remove_numbers);
    i.is("markedDocNumbering", "remove", &mut p.marked_remove_numbers);
    i.is("starredDocNumbering", "remove", &mut p.starred_remove_numbers);
    let h = &mut s.history;
    i.to("versionHistory", &mut h.tier);
    i.num("versionHistoryDocCapMb", 0.0, 1e6, &mut h.doc_cap_mb);
    i.num("versionHistoryTotalCapMb", 0.0, 1e6, &mut h.total_cap_mb);

    // File search
    i.to("fileSearchRoots", &mut s.file_search.roots);
    i.to("fileSearchExclusions", &mut s.file_search.exclusions);
    i.one("fileSearchFormats", &["both", "cmir", "docx"], &mut s.file_search.formats);
    i.to("fileSearchHighestFolders", &mut s.file_search_highest);
    i.to("fileSearchPreferredFolders", &mut s.file_search_preferred);
    i.is("fileSearchTiebreak", "alphabetical", &mut s.file_search_alphabetical);
    i.to("fileSearchObjectTypes", &mut s.file_search_object_types);
    i.to("fileSearchOutlineDepth", &mut s.file_search_outline_depth);
    i.unless("authorAttackWords", cardmirror_core::authorsearch::DEFAULT_ATTACK_WORDS, &mut s.author_attack_words);

    preferences(i, &mut s.prefs);
    display(i, &mut s.display);
    colors(i, s);
    reading(i, &mut s.reading);
    editing(i, s);
    ai(i, &mut s.ai);

    let v = &mut s.voice;
    i.num("voiceAutoSleepSeconds", 0.0, 86_400.0, &mut v.auto_sleep_s);
    i.one("voiceDashStyle", &crate::voice::DASH_STYLES.map(|d| d.0), &mut v.dash_style);
    i.to("voiceDictateKey", &mut v.dictate_key);
    i.to("voiceDictateToggle", &mut v.dictate_toggle);
    i.num("voiceDictateSilenceSeconds", 2.0, 600.0, &mut v.dictate_silence_s);
    i.to("voiceCleanupEnabled", &mut v.cleanup);
    // Profiles are per microphone, by an id only a browser knows; the one for
    // the system's default carries over.
    if let Some(p) = i.raw("voiceProfiles").and_then(|v| v.get("")).and_then(|v| v.get("aliases")).and_then(|a| serde_json::from_value(a.clone()).ok()) {
        v.profiles.insert(String::new(), p);
    }

    let f = &mut s.flow;
    i.is("flowDefaultLayout", "stockIssues", &mut f.stock_issues);
    i.one("flowFormat", &["policy", "pf", "custom"], &mut f.format);
    i.to("flowCustomColumns", &mut f.custom_columns);
    i.to("flowAffColor", &mut f.aff);
    i.to("flowNegColor", &mut f.neg);
    i.num("flowFontSize", 10.0, 20.0, &mut f.font_size);
    i.num("flowRowHeight", 20.0, 64.0, &mut f.row_height);
    i.is("flowTypeface", "mono", &mut f.mono);
    i.to("flowRowNumbers", &mut f.row_numbers);
    i.to("flowSendSectionTitles", &mut f.section_titles);
    i.to("flowAutosave", &mut f.autosave);

    // Collaboration
    i.to("commentAuthor", &mut s.user_name);
    i.to("commentAuthorInitials", &mut s.user_initials);
    i.not("commentsVisible", &mut s.hide_comments);
    i.to("pairingEnabled", &mut s.pairing_enabled);
    i.to("pairingDisplayName", &mut s.pairing_name);
    for (key, into) in [("pairingRelayUrl", &mut s.relay_url), ("pairingRelayToken", &mut s.relay_token)] {
        // Empty is "the usual relay".
        if let Some(t) = i.raw(key).and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
            *into = t.to_string();
        }
    }
    i.not("collabShowCursors", &mut s.hide_partner_cursors);
    if let Some(list) = i.list("pairingPartners") {
        for p in list {
            let code = text(p, "code");
            if code.is_empty() || s.contacts.iter().any(|c| c.code == code) {
                continue;
            }
            s.contacts.push(crate::pairing::Contact { name: text(p, "name"), code, starred: false, hidden: p.get("hidden").and_then(Value::as_bool).unwrap_or(false) });
        }
    }
    if let Some(list) = i.list("pairingGroups") {
        for g in list {
            let id = text(g, "id");
            if id.is_empty() || s.groups.iter().any(|x| x.id == id) {
                continue;
            }
            let member_codes = g.get("memberCodes").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default();
            s.groups.push(cardmirror_core::sharing::Group { id, label: text(g, "label"), member_codes });
        }
    }
    if let Some(star) = i.raw("pairingStarred").filter(|v| v.is_object()) {
        let (kind, to) = (text(star, "kind"), text(star, "ref"));
        s.starred_group = (kind == "group").then(|| to.clone());
        for c in &mut s.contacts {
            c.starred = kind == "partner" && c.code == to;
        }
    }
    if let Some(codes) = i.raw("pairingBlockedCodes").and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok()) {
        for c in codes {
            if !s.blocked_codes.contains(&c) {
                s.blocked_codes.push(c);
            }
        }
    }
    i.one("pairingReceiveFlash", &["once", "off", "repeat"], &mut s.receive_flash);

    // Keyboard and the ribbon
    if let Some(Value::Object(keys)) = i.raw("ribbonKeyOverrides") {
        s.key_overrides.clear();
        for (id, v) in keys {
            let list: Vec<String> = match v {
                Value::String(k) => vec![k.clone()],
                Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
                _ => continue,
            };
            s.key_overrides.insert(id.clone(), list.into_iter().filter(|k| !k.is_empty()).collect());
        }
    }
    i.to("keyboardMacros", &mut s.keyboard_macros);
    i.to("ribbonCustomButtons", &mut s.ribbon_custom);
}

fn preferences(i: &In, p: &mut super::Prefs) {
    i.one("externalInsertPolicy", &["ask", "open", "off"], &mut p.external_insert);
    if let Some(list) = i.list("externalAppConsents") {
        p.external_apps = list
            .iter()
            .filter(|c| !text(c, "id").is_empty())
            .map(|c| super::external::Consent { id: text(c, "id"), allow: text(c, "decision") == "allow", first_seen: text(c, "firstSeen"), last_seen: text(c, "lastSeen") })
            .collect();
    }
    i.to("newSpeechDocInSpeechSlot", &mut p.new_speech_in_slot);
    i.to("autoMarkSpeechSlotDoc", &mut p.auto_mark_speech);
    i.to("swapOnPaneDrop", &mut p.swap_on_drop);
    i.to("dragInteractions", &mut p.drag_rearrange);
    i.to("navFollowCursor", &mut p.nav_follow_cursor);
    i.to("jumpToDocTopOnReadModeToggle", &mut p.read_mode_jump_top);
    i.to("repeatWithModY", &mut p.repeat_with_redo);
    i.to("dragSelectsWholeWords", &mut p.drag_whole_words);
    i.to("findRememberLastQuery", &mut p.find_remember);
    i.to("findLastQuery", &mut p.find_last);
    i.to("findResultsExpanded", &mut p.find_results);
    if let Some(order) = i.raw("findCategoryOrder").and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok()) {
        let sorted = |o: &[String]| o.iter().cloned().collect::<BTreeSet<_>>();
        if order.len() == p.find_order.len() && sorted(&order) == sorted(&super::Prefs::default().find_order) {
            p.find_order = order;
        }
    }
    i.to("showOnboardingStarter", &mut p.onboarding_starter);
    i.one("defaultTextStyle", &["pocket", "hat", "block", "tag", "analytic", "undertag", "cite", "underline", "emphasis", "normal", "clear"], &mut p.default_text_style);
    i.to("exportSaveUndo", &mut p.export_save_undo);
    i.to("pinAutoEnabled", &mut p.pin_auto);
    i.one("iconSet", &["modern", "classic"], &mut p.icon_set);
    i.to("showExtraFormattingButtons", &mut p.extra_formatting);
    i.one("ribbonTooltipMode", &["both", "tooltip", "shortcut", "none"], &mut p.tooltip_mode);
    i.to("showCharacterStyles", &mut p.character_styles);
    i.one("formattingPanelMode", &["labels", "shortcuts", "both", "hidden"], &mut p.panel_mode);
    i.to("formattingPanelPreview", &mut p.panel_preview);
    i.to("formatNavPaneByType", &mut p.nav_by_type);
    i.num("navFontScalePct", 50.0, 200.0, &mut p.nav_font_pct);
    i.to("navAnalyticItalics", &mut p.nav_analytic_italics);
    i.to("showCitePreview", &mut p.cite_preview);
    i.to("flashcardDueDot", &mut p.flashcard_dot);
    i.to("showNumberingButtons", &mut p.numbering_buttons);
    i.to("timerCompact", &mut p.timer_compact);
    i.to("showQuickCardButtons", &mut p.quick_card_buttons);
    for (key, into) in ["enterAfterPocket", "enterAfterHat", "enterAfterBlock", "enterAfterTag", "enterAfterAnalytic", "enterAfterUndertag"].into_iter().zip(&mut p.enter_after) {
        i.one(key, &["normal", "pocket", "hat", "block", "tag", "analytic", "undertag"], into);
    }
    i.to("enterAlwaysAnalytic", &mut p.enter_analytic);
    i.to("condenseOnPaste", &mut p.condense_on_paste);
    i.to("smartPasteConversion", &mut p.smart_paste);
    i.one("pasteCursor", &["after", "tag"], &mut p.paste_cursor);
    i.to("insertHeadingsAfterSection", &mut p.insert_after_section);
    i.to("logosImportCondense", &mut p.logos_condense);
    i.to("logosImportShrink", &mut p.logos_shrink);
    i.to("logosImportHighlight", &mut p.logos_highlight);
    i.num("pairingPollSeconds", 5.0, 3600.0, &mut p.poll_secs);
    i.one("reduceMotion", &["auto", "on", "off"], &mut p.reduce_motion);
    i.to("readerReduceMotion", &mut p.reader_reduce_motion);
    i.to("disableCursorBlink", &mut p.steady_caret);
    i.to("accessibilityTreeEnabled", &mut p.screen_reader);
    i.to("showCursorColorNames", &mut p.cursor_color_names);
    i.to("appTheme", &mut p.app_theme);
    i.to("systemTitleBar", &mut p.system_title_bar);
    i.to("customColorOverrides", &mut p.color_overrides);
    if let Some(f) = i.raw("uiFont").and_then(Value::as_str) {
        p.ui_font = (!f.trim().is_empty()).then(|| f.to_string());
    }
    i.to("editorPickupChord", &mut p.pickup_chord);
    i.one("homeTips", &["text-editors", "debate-editors", "cardmirror", "off"], &mut p.home_tips);
    i.to("homeTipsDismissed", &mut p.home_tips_known);
    i.to("hasSeenTipsOffer", &mut p.seen_tips_offer);

    let m = &mut p.modes;
    i.one("hoverSelectPreset", &["homerow", "frow", "custom"], &mut m.preset);
    i.num("hoverSelectFRowStart", 2.0, 9.0, &mut m.frow_start);
    i.to("hoverSelectHomeRowStart", &mut m.home_start);
    i.to("hoverSelectCustomKeys", &mut m.custom);
    i.to("hoverSelectArmOnOpen", &mut m.arm_on_open);
    i.to("hoverSelectKeyDisplay", &mut m.key_display);
    i.one("hoverSelectWheel", &["auto", "on", "off"], &mut m.wheel);
    i.num("hoverSelectWheelStep", 40.0, 200.0, &mut m.wheel_step);
    i.num("hoverSelectStackSeconds", 0.0, 3.0, &mut m.stack_seconds);
    i.to("hoverSelectChunkKey", &mut m.chunk_key);
    i.to("hoverSelectNudge", &mut m.nudge);
    i.to("hoverSelectStickyEnds", &mut m.sticky_ends);
    i.one("hoverSelectGrip", &["off", "light", "firm"], &mut m.grip);
    i.to("hoverSelectDwell", &mut m.dwell);
    i.num("hoverSelectDwellSeconds", 0.3, 2.0, &mut m.dwell_seconds);
    i.to("dragPrecisionKey", &mut m.drag_key);
    i.to("precisionKeyLatches", &mut m.latches);
    i.one("hatModeOrder", &["homerow", "alphabetical"], &mut m.hat_order);
    i.to("hatModeAutoAdvance", &mut m.hat_advance);
    i.to("hatModeSentenceTrim", &mut m.hat_trim);
    i.one("hatModeWheel", &["window", "scroll"], &mut m.hat_wheel);
    i.to("dragFreeTally", &mut m.tally);
}

fn display(i: &In, d: &mut crate::display::Display) {
    i.one("theme", &["system", "light", "dark"], &mut d.theme);
    match i.raw("docTheme").and_then(Value::as_str) {
        Some("followApp") => d.doc_theme = "follow".into(),
        Some(t @ ("light" | "dark")) => d.doc_theme = t.into(),
        _ => {}
    }
    let mut pct = f64::from(d.zoom) * 100.0;
    i.num("defaultZoomPct", 25.0, 400.0, &mut pct);
    d.zoom = (pct / 100.0) as f32;
    i.within("displaySizes", |i| {
        for (key, into) in [
            ("normal", &mut d.body_pt),
            ("pocket", &mut d.pocket_pt),
            ("hat", &mut d.hat_pt),
            ("block", &mut d.block_pt),
            ("tag", &mut d.tag_pt),
            ("analytic", &mut d.analytic_pt),
            ("cite", &mut d.cite_pt),
            ("undertag", &mut d.undertag_pt),
        ] {
            i.num(key, 1.0, 200.0, into);
        }
    });
    let sp = &mut d.spacing;
    i.within("displayParagraphSpacing", |i| {
        for (key, into) in [
            ("body", &mut sp.body),
            ("cite", &mut sp.cite),
            ("tag", &mut sp.tag),
            ("analytic", &mut sp.analytic),
            ("pocket", &mut sp.pocket),
            ("hat", &mut sp.hat),
            ("block", &mut sp.block),
            ("undertag", &mut sp.undertag),
        ] {
            i.num(&format!("{key}Before"), 0.0, 72.0, &mut into.0);
            i.num(&format!("{key}After"), 0.0, 72.0, &mut into.1);
        }
    });
    let t = &mut d.typo;
    i.within("displayTypography", |i| {
        i.to("citeUnderlined", &mut t.cite_underlined);
        i.to("underlineBold", &mut t.underline_bold);
        i.to("hatUnderlineDouble", &mut t.hat_double);
        i.to("emphasisBold", &mut t.emphasis_bold);
        i.to("emphasisItalic", &mut t.emphasis_italic);
        i.to("emphasisBox", &mut t.emphasis_box);
        i.num("emphasisBoxSize", 0.25, 6.0, &mut t.emphasis_box_pt);
        i.to("pocketBox", &mut t.pocket_box);
        i.num("pocketBoxSize", 0.25, 6.0, &mut t.pocket_box_pt);
        i.num("underlineSize", 0.0, 6.0, &mut t.underline_pt);
        i.to("undertagItalic", &mut t.undertag_italic);
        i.to("undertagBold", &mut t.undertag_bold);
    });
    let l = &mut d.line_heights;
    for (key, into) in [
        ("lineHeight", &mut l.body),
        ("lineHeightCite", &mut l.cite),
        ("lineHeightTag", &mut l.tag),
        ("lineHeightAnalytic", &mut l.analytic),
        ("lineHeightHeading", &mut l.heading),
        ("lineHeightUndertag", &mut l.undertag),
    ] {
        i.num(key, 0.8, 3.0, into);
    }
    let c = &mut d.colors;
    i.within("displayColors", |i| {
        i.to("analytic", &mut c.analytic);
        i.to("undertag", &mut c.undertag);
        i.to("readingMarker", &mut c.reading_marker);
        i.to("zoneDiverged", &mut c.zone_diverged);
    });
    let a = &mut d.align;
    i.within("styleAlignments", |i| {
        for (key, into) in [
            ("tag", &mut a.tag),
            ("paragraph", &mut a.paragraph),
            ("cardBody", &mut a.card_body),
            ("analyticBody", &mut a.analytic_body),
            ("analytic", &mut a.analytic),
            ("undertag", &mut a.undertag),
            ("citeParagraph", &mut a.cite_paragraph),
        ] {
            i.one(key, &["default", "center", "justify"], into);
        }
    });
    if let Some(f) = i.raw("bodyFont").and_then(Value::as_str) {
        d.font = (!f.trim().is_empty() && f != "Times New Roman").then(|| f.to_string());
    }
    if let Some(px) = i.raw("maxTextWidthPx").and_then(Value::as_f64) {
        d.max_text_px = if px <= 0.0 { 0 } else { px.clamp(400.0, 3000.0).round() as u32 };
    }
    i.one("maxTextWidthAlign", &["left", "center", "right"], &mut d.text_align);
    i.to("underlineFollowsFontColor", &mut d.underline_follows_color);
    i.to("distinguishShading", &mut d.distinguish_shading);
    i.to("markUnreadAfterMarker", &mut d.mark_unread);
    i.to("markerPill", &mut d.marker_pill);
    i.to("colorVisionFriendly", &mut d.color_vision);
    i.to("annotationShapes", &mut d.annotation_shapes);
    i.to("unboldCites", &mut d.unbold_cites);
    i.to("overrideHighlightColor", &mut d.override_highlight);
    i.to("overrideShadingColor", &mut d.override_shading);
    for (key, into) in [("overrideHighlightSlots", &mut d.highlight_slots), ("overrideShadingSlots", &mut d.shading_slots)] {
        if let Some(slots) = i.raw(key).and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok()).filter(|v| !v.is_empty()) {
            *into = slots;
        }
    }
    i.to("showCardNumbering", &mut d.show_numbering);
    i.to("cardNumberingFormat", &mut d.num_format);
    i.to("cardNumberingSubFormat", &mut d.sub_format);
    i.to("cardNumberingSubCapitalized", &mut d.sub_caps);
    i.to("cardNumberingSubBold", &mut d.sub_bold);
    i.one("cardNumberingIndent", &["off", "tag", "card"], &mut d.num_indent);
    i.one("cardNumberingSubIndent", &["off", "tag", "card"], &mut d.sub_indent);
    i.to("cardNumberingMatchHeadingColor", &mut d.num_match);
    i.to("hideEmphasisBordersInReadMode", &mut d.hide_read_boxes);
    let r = &mut d.read;
    i.to("readModeParagraphIntegrity", &mut r.paragraph_integrity);
    i.to("readModeKeepEntireCite", &mut r.keep_entire_cite);
    i.to("readModeBoldCites", &mut r.bold_cites);
    i.to("readModeShowUndertags", &mut r.show_undertags);
    i.to("readModeShowBackground", &mut r.show_background);
}

fn colors(i: &In, s: &mut Settings) {
    let c = &mut s.colors;
    match i.raw("lastHighlightColor") {
        Some(Value::Null) => c.no_highlight = true,
        Some(Value::String(h)) => {
            c.no_highlight = false;
            s.display.highlight.clone_from(h);
        }
        _ => {}
    }
    i.maybe("lastShadingColor", &mut c.shading);
    i.maybe("lastFontColor", &mut c.font);
    i.to("defaultHighlightColor", &mut c.default_highlight);
    i.to("defaultShadingColor", &mut c.default_shading);
    i.to("standardizeHighlightException", &mut c.highlight_exception);
    i.to("standardizeShadingException", &mut c.shading_exception);
    i.to("copyPreviousCiteNearestOnly", &mut c.cite_nearest_only);
    let r = &mut c.reference;
    i.to("createReferenceIncludeHeading", &mut r.include_heading);
    i.one("createReferenceDelimiter", &["[", "[[", "<", "<<", "{", "{{"], &mut r.delimiter);
    i.to("createReferenceIncludeCite", &mut r.include_cite);
    i.to("createReferenceCustomHeading", &mut r.custom_heading);
    i.to("createReferenceHeadingBold", &mut r.heading_bold);
    i.to("createReferenceHeadingItalic", &mut r.heading_italic);
    i.to("createReferenceHeadingEmphasized", &mut r.heading_emphasized);
    i.to("createReferenceHeadingUnderlined", &mut r.heading_underlined);
    i.to("createReferenceShrinks", &mut r.shrink);
    i.num("createReferenceShrinkPt", 1.0, 10.0, &mut r.shrink_pt);
    i.to("forReferenceUseGray50", &mut r.gray50);
    match i.raw("createReferenceHighlightMode").and_then(Value::as_str) {
        Some("shading") => r.highlight = RefHighlight::Shading,
        Some("convert") => r.highlight = RefHighlight::Convert,
        Some("keep") => r.highlight = RefHighlight::Keep,
        Some("remove") => r.highlight = RefHighlight::Remove,
        _ => {}
    }
}

fn reading(i: &In, r: &mut crate::reading::ReadingSettings) {
    if let Some(list) = i.list("readers") {
        let wpm = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).filter(|n| *n > 0.0);
        let readers: Vec<_> = list
            .iter()
            .filter_map(|v| {
                Some(cardmirror_core::readtime::Reader { name: text(v, "name"), wpm: wpm(v, "wpm")?, tag_wpm: wpm(v, "tagWpm"), lay_wpm: wpm(v, "layWpm"), lay_tag_wpm: wpm(v, "layTagWpm") })
            })
            .collect();
        if !readers.is_empty() {
            r.readers = readers;
        }
    }
    i.is("defaultSpeakingMode", "lay", &mut r.default_lay);
    i.to("liveDocWordCount", &mut r.live_doc);
    i.to("liveContainerReadTime", &mut r.live_container);
    i.to("liveRemainingReadTime", &mut r.live_remaining);
    i.to("liveSelectionWordCount", &mut r.live_selection);
    let orders = crate::reading::ORDERS.map(|o| o.0);
    i.one("wordCountOrder", &orders, &mut r.order_edit);
    i.one("wordCountOrderReadMode", &orders, &mut r.order_read);

    i.one("timerProfile", &cardmirror_core::timer::PROFILES.map(|p| p.0), &mut r.timer_profile);
    let profiles = &mut r.profiles;
    i.within("timerProfiles", |i| {
        for (id, _) in cardmirror_core::timer::PROFILES {
            let mut p = profiles.get(id).cloned().unwrap_or_else(|| cardmirror_core::timer::default_profile(id));
            i.within(id, |i| {
                i.to("speechPresets", &mut p.speech_presets);
                i.num("prepMinutes", 0.0, 600.0, &mut p.prep_minutes);
            });
            profiles.insert(id.to_string(), p);
        }
    });
    i.to("timerSpeechPresets", &mut r.speech_presets);
    let prep = r.prep_minutes;
    i.num("timerPrepMinutes", 0.0, 600.0, &mut r.prep_minutes);
    if prep != r.prep_minutes && !r.timer.running {
        r.timer.reset((r.prep_minutes * 60_000.0) as i64);
    }
    i.to("timerShowFourthPreset", &mut r.show_fourth_preset);
    i.to("timerFlashEnabled", &mut r.flash);
    i.to("timerFlashSeconds", &mut r.flash_secs);
    i.to("timerSoundEnabled", &mut r.sound);
    i.num("timerSoundVolume", 0.0, 100.0, &mut r.sound_volume);
    i.to("paceGuides", &mut r.pace_guides);
    i.one("timerPrepLabel", &["both", "text", "color"], &mut r.prep_label);
    i.to("autoScrollWithTimer", &mut r.auto_scroll_with_timer);
}

fn editing(i: &In, s: &mut Settings) {
    i.not("paragraphIntegrity", &mut s.integrity_off);
    i.not("usePilcrows", &mut s.no_pilcrows);
    match i.raw("headingMode").and_then(Value::as_str) {
        Some("strict") => s.heading_mode = HeadingMode::Strict,
        Some("respect") => s.heading_mode = HeadingMode::Respect,
        Some("demolish") => s.heading_mode = HeadingMode::Demolish,
        _ => {}
    }
    i.one("condenseWarningDelimiter", &["[", "[[", "<", "<<", "{", "{{", "custom"], &mut s.warning_delim);
    i.to("condenseWarningCustomPauseMarker", &mut s.warning_pause);
    i.to("condenseWarningCustomResumeMarker", &mut s.warning_resume);
    i.to("extractUndertagInQuotes", &mut s.undertag_quotes);
    i.not("autoBridgeFormattingGaps", &mut s.gap_bridge_off);
    i.is("formattingGapClass", "whitespace", &mut s.gap_whitespace_only);
    i.to("shrinkRestoresOmissionsToNormal", &mut s.shrink_protects);
    if let Some(n) = i.raw("shrinkToPt").and_then(Value::as_f64) {
        s.shrink_to_pt = (n != 4.0).then_some(n.clamp(1.0, 20.0) as f32);
    }
    i.unless("shrinkToWarningBefore", super::SHRINK_TO_BEFORE, &mut s.shrink_to_before);
    i.unless("shrinkToWarningAfter", super::SHRINK_TO_AFTER, &mut s.shrink_to_after);
    if let Some(list) = i.list("shrinkCustomProtections") {
        s.shrink_rules = list.iter().map(|r| (text(r, "pattern"), r.get("isRegex").and_then(Value::as_bool).unwrap_or(false))).filter(|r| !r.0.is_empty()).collect();
    }
    i.not("clearFormattingOnNamedStyleToggleOff", &mut s.f9_keeps_formatting);
    i.to("clearRemovesHighlighting", &mut s.strip_highlight_on_clear);
    i.to("highlightUnderlinedOnly", &mut s.highlight_underlined_only);
    i.to("acronymPatterns", &mut s.acronym_patterns);
    i.to("customStyles", &mut s.custom_styles);
    i.to("cleanProtectedStyles", &mut s.clean_protected_styles);
    i.to("showDropzonePill", &mut s.show_dropzone);
    i.to("quickCardActiveTags", &mut s.quick_card_active_tags);
    match i.raw("navLongHeadings").and_then(Value::as_str) {
        Some("end") => s.nav_long = 0,
        Some("middle") => s.nav_long = 1,
        Some("wrap") => s.nav_long = 2,
        _ => {}
    }

    let a = &mut s.autocorrect;
    i.to("smartQuotes", &mut a.smart_quotes);
    i.to("smartQuoteDatesAsApostrophes", &mut a.quote_years);
    i.to("autoLinkUrls", &mut a.link_urls);
    i.to("autoCapitalizeSentences", &mut a.auto_capitalize);
    i.to("customDashEnabled", &mut a.custom_dash);
    let dashes = ["en", "en-spaced", "em", "em-spaced"];
    i.one("customDashStyle", &dashes, &mut a.dash_style);
    i.one("customDashTrigger", &["---", "--"], &mut a.dash_trigger);
    i.to("customDashOtherEnabled", &mut a.dash_other);
    i.one("customDashOtherStyle", &dashes, &mut a.dash_other_style);
    i.to("customAutocorrectEnabled", &mut a.custom_autocorrect);
    if let Some(list) = i.list("customAutocorrects") {
        a.entries = list.iter().map(|e| (text(e, "from"), text(e, "to"))).filter(|e| !e.0.is_empty()).collect();
    }
}

fn ai(i: &In, a: &mut super::aiui::AiSettings) {
    i.to("aiFeaturesEnabled", &mut a.enabled);
    i.one("aiProvider", &["anthropic", "openrouter", "gemini"], &mut a.provider);
    i.to("aiModelOverride", &mut a.model_override);
    i.to("openrouterModel", &mut a.openrouter_model);
    i.to("geminiModel", &mut a.gemini_model);
    i.num("aiMaxTokens", 256.0, 64_000.0, &mut a.max_tokens);
    i.to("aiLocalCites", &mut a.local_cites);
    i.to("aiCitePrompt", &mut a.cite_prompt);
    if let Some(list) = i.list("aiCitePromptPresets") {
        a.cite_presets = list.iter().map(|p| (text(p, "name"), text(p, "prompt"))).collect();
    }
    if let Some(n) = i.raw("aiCitePromptActive").and_then(Value::as_i64) {
        a.cite_active = usize::try_from(n).ok();
    }
    a.cite_active = a.cite_active.filter(|n| *n < a.cite_presets.len());
    i.one("translationProvider", &["auto", "mymemory", "anthropic", "google"], &mut a.tr_provider);
    i.to("translationTargetLang", &mut a.tr_target);
    i.to("translationSourceLang", &mut a.tr_source);
    i.not("prependTranslationMarker", &mut a.tr_no_marker);
    i.to("clodEnabled", &mut a.clod_enabled);
    i.to("aiPersonaName", &mut a.persona_name);
    i.one("aiPersonaPronouns", &["he", "she", "they", "it", "custom"], &mut a.pronouns);
    i.to("aiPersonaCustomPronouns", &mut a.custom_pronouns);
    let acts = &mut a.activities;
    i.within("clodActivitiesByTime", |i| {
        for (key, into) in cardmirror_core::clod::PERIODS.into_iter().zip(acts) {
            i.to(key, into);
        }
    });
    if let Some(Value::Object(m)) = i.raw("clodTimePeriods") {
        let hour = |p: &Value, k: &str| p.get(k).and_then(Value::as_u64).filter(|h| *h < 24).map(|h| h as u32);
        let r: Option<Vec<(u32, u32)>> = cardmirror_core::clod::PERIODS.iter().map(|k| m.get(*k).and_then(|p| Some((hour(p, "start")?, hour(p, "end")?)))).collect();
        if let Some(r) = r {
            a.ranges = r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The Electron app's `SETTINGS_DEFAULTS`: every key it has, as of the
    /// version this app matches.
    const DEFAULTS: &str = include_str!("../testdata/electron-settings.json");

    fn defaults() -> Map<String, Value> {
        serde_json::from_str(DEFAULTS).unwrap()
    }

    fn show(s: &Settings) -> Value {
        serde_json::to_value(s).unwrap()
    }

    /// The defaults the app starts with, less what only the clock decides.
    fn fresh() -> Settings {
        let mut s = Settings { outline_max_level: 3, chrome_scale_pct: 100, ..Default::default() };
        s.reading.timer_machine = "m".into();
        s
    }

    #[test]
    fn every_key_is_copied_or_left_on_purpose() {
        let map = defaults();
        let i = In { map: &map, read: Default::default() };
        read(&i, &mut fresh());
        let copied = i.read.into_inner();
        let left: BTreeSet<String> = NOT_COPIED.iter().map(|k| k.0.to_string()).collect();
        let all: BTreeSet<String> = map.keys().cloned().collect();
        let known: BTreeSet<String> = copied.union(&left).cloned().collect();
        assert_eq!(all.difference(&known).collect::<Vec<_>>(), Vec::<&String>::new(), "neither copied nor left");
        assert_eq!(known.difference(&all).collect::<Vec<_>>(), Vec::<&String>::new(), "not a key of that app");
        assert_eq!(copied.intersection(&left).collect::<Vec<_>>(), Vec::<&String>::new(), "both");
    }

    /// Another value for `v`: the choices that aren't plain need naming.
    fn other(key: &str, v: &Value) -> Value {
        let named: Value = serde_json::from_str(r##"{
            "theme": "dark", "docTheme": "dark", "iconSet": "classic", "reduceMotion": "on", "homeTips": "off", "homeTipsDismissed": ["x"],
            "defaultSpeechDocFormat": "cmir", "defaultSaveFormat": "cmir", "sendDocFormat": "cmir", "readDocFormat": "cmir", "markedDocFormat": "cmir", "starredDocFormat": "cmir",
            "sendDocNumbering": "remove", "markedDocNumbering": "remove", "starredDocNumbering": "remove",
            "appTheme": {"colors": [{"h": 20.0, "c": 0.1}], "intensity": 0.5, "grain": 0.0},
            "externalInsertPolicy": "off", "externalAppConsents": [{"id": "a", "decision": "allow", "firstSeen": "1", "lastSeen": "2"}],
            "overrideHighlightSlots": ["#00ff00"], "overrideShadingSlots": ["#00ff00"], "customColorOverrides": {"pmd-c-card-number": "#ff0000"},
            "navLongHeadings": "wrap", "timerProfile": "highSchool", "timerProfiles": {"college": {"speechPresets": [1, 2, 3, 4], "prepMinutes": 7}},
            "timerSpeechPresets": [1, 2, 3, 4], "flowDefaultLayout": "stockIssues", "flowFormat": "pf", "flowTypeface": "mono", "timerFlashSeconds": [9],
            "timerPrepLabel": "text", "findCategoryOrder": ["tag", "heading", "analytic", "undertag", "cite", "other"], "defaultTextStyle": "tag",
            "cardNumberingFormat": "paren", "cardNumberingSubFormat": "paren", "cardNumberingIndent": "card", "cardNumberingSubIndent": "card",
            "customAutocorrects": [{"from": "teh", "to": "the"}], "enterAfterPocket": "tag", "enterAfterHat": "tag", "enterAfterBlock": "tag", "enterAfterTag": "analytic",
            "enterAfterAnalytic": "tag", "enterAfterUndertag": "tag", "customDashStyle": "en", "customDashTrigger": "--", "customDashOtherStyle": "em", "voiceDashStyle": "en",
            "voiceProfiles": {"": {"aliases": {"tag": ["tack"]}, "updatedAt": 1}}, "hoverSelectPreset": "frow", "hoverSelectFRowStart": 5, "hoverSelectCustomKeys": ["F1", "F2", "F3", "F4"],
            "hoverSelectWheel": "on", "hatModeOrder": "alphabetical", "hatModeWheel": "scroll", "hoverSelectGrip": "firm",
            "readers": [{"name": "Sam", "wpm": 300, "layWpm": 180}], "defaultSpeakingMode": "lay", "wordCountOrder": "remaining-doc-container", "wordCountOrderReadMode": "remaining-doc-container",
            "arrangeSpeechSide": "left", "displaySizes": {"normal": 12}, "displayParagraphSpacing": {"tagAfter": 4}, "displayTypography": {"underlineSize": 2},
            "styleAlignments": {"citeParagraph": "justify"}, "maxTextWidthPx": 900, "maxTextWidthAlign": "left", "displayColors": {"zoneDiverged": "#111111"},
            "ribbonTooltipMode": "none", "fileSearchRoots": ["/a"], "fileSearchExclusions": ["/a"], "fileSearchHighestFolders": ["/a"], "fileSearchPreferredFolders": ["/a"],
            "fileSearchFormats": "docx", "fileSearchObjectTypes": ["hat"], "fileSearchOutlineDepth": 2, "fileSearchTiebreak": "alphabetical", "formattingPanelMode": "both",
            "lastHighlightColor": null, "lastShadingColor": null, "lastFontColor": "FF0000", "headingMode": "strict", "pasteCursor": "tag", "versionHistory": "extended",
            "formattingGapClass": "whitespace", "createReferenceDelimiter": "[", "createReferenceHighlightMode": "keep", "condenseWarningDelimiter": "custom",
            "shrinkCustomProtections": [{"pattern": "x", "isRegex": true}], "acronymPatterns": [{"phrase": "ab cd", "chars": [0, 3]}],
            "ribbonKeyOverrides": {"undo": "F8", "redo": ["F9", "Mod-u"], "save": ""}, "ribbonCustomButtons": [{"command": "undo", "icon": "star"}],
            "customStyles": [{"id": "a", "name": "A", "format": {"bold": true}}], "keyboardMacros": [{"id": "a", "key": "F7", "text": "hi", "contentJson": {"x": 1}}],
            "aiProvider": "gemini", "clodActivitiesByTime": {"day": ["napping"]}, "clodTimePeriods": {"morning": {"start": 6, "end": 9}, "day": {"start": 9, "end": 20}, "evening": {"start": 20, "end": 23}, "night": {"start": 23, "end": 6}},
            "aiPersonaPronouns": "they", "aiPersonaCustomPronouns": {"subject": "xe"}, "aiCitePromptPresets": [{"name": "n", "prompt": "p"}],
            "translationProvider": "google", "multiDocLayoutMode": "wide", "quickCardActiveTags": ["a"],
            "pairingPartners": [{"code": "abc", "name": "Kim", "hidden": true}], "pairingGroups": [{"id": "g", "label": "G", "memberCodes": ["abc"]}], "pairingBlockedCodes": ["z"],
            "pairingStarred": {"kind": "group", "ref": "g"}, "pairingReceiveFlash": "off", "cleanProtectedStyles": ["Tag"]
        }"##).unwrap();
        if let Some(n) = named.get(key) {
            return n.clone();
        }
        match v {
            Value::Bool(b) => json!(!b),
            Value::Number(n) => n.as_i64().map_or_else(|| json!(n.as_f64().unwrap() + 1.0), |n| json!(n + 1)),
            Value::String(s) => json!(format!("{s}x")),
            _ => panic!("name another value for {key}"),
        }
    }

    /// Each key on its own changes something here, so none is read and
    /// dropped or put in the wrong shape.
    #[test]
    fn each_copied_key_changes_something() {
        let map = defaults();
        let mut same = Vec::new();
        for (key, v) in &map {
            if NOT_COPIED.iter().any(|k| k.0 == key) {
                continue;
            }
            // These only show with the setting they belong to.
            let with: &[(&str, Value)] = match key.as_str() {
                "sendDocDestination" => &[("sendDocFolder", json!("/f"))],
                "readDocDestination" => &[("readDocFolder", json!("/f"))],
                "markedCardsDestination" => &[("markedCardsFolder", json!("/f"))],
                "starredDocDestination" => &[("starredDocFolder", json!("/f"))],
                "sendDocFolder" => &[("sendDocDestination", json!("fixedFolder"))],
                "readDocFolder" => &[("readDocDestination", json!("fixedFolder"))],
                "markedCardsFolder" => &[("markedCardsDestination", json!("fixedFolder"))],
                "starredDocFolder" => &[("starredDocDestination", json!("fixedFolder"))],
                "pluginsEnabled" => &[("enabledPlugins", json!(["flow"]))],
                "aiCitePromptActive" => &[("aiCitePromptPresets", json!([{"name": "n", "prompt": "p"}]))],
                _ => &[],
            };
            let mut base = map.clone();
            base.extend(with.iter().map(|(k, v)| (k.to_string(), v.clone())));
            let mut a = fresh();
            apply(&base, &mut a);
            let new = if key.ends_with("Destination") { json!("fixedFolder") } else { other(key, v) };
            base.insert(key.clone(), new);
            let mut b = fresh();
            apply(&base, &mut b);
            let (mut a, mut b) = (show(&a), show(&b));
            for v in [&mut a, &mut b] {
                v["reading"]["timer"] = Value::Null;
            }
            if a == b {
                same.push(key.clone());
            }
        }
        assert_eq!(same, Vec::<String>::new());
    }

    /// Someone who changed nothing there finds nothing changed here.
    #[test]
    fn its_defaults_are_ours() {
        let mut s = fresh();
        let before = show(&s);
        apply(&defaults(), &mut s);
        let after = show(&s);
        fn diff(at: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
            match (a, b) {
                (Value::Object(x), Value::Object(y)) => {
                    for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                        diff(&format!("{at}.{k}"), x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out);
                    }
                }
                // Nothing yet stands for the default.
                _ if a.is_null() || *a == json!("") || *a == json!([]) || *a == json!(0) => {}
                _ if a != b => out.push(format!("{at}: {a} -> {b}")),
                _ => {}
            }
        }
        let mut out = Vec::new();
        diff("", &before, &after, &mut out);
        // Pronouns of one's own only count once chosen, and comments start
        // hidden there.
        out.retain(|d| !d.starts_with(".ai.custom_pronouns") && !d.starts_with(".hide_comments"));
        assert_eq!(out, Vec::<String>::new());
    }

    #[test]
    fn odd_values_leave_what_was_there() {
        let mut map = defaults();
        for v in map.values_mut() {
            *v = json!({"odd": [1]});
        }
        let mut s = fresh();
        let before = show(&s);
        apply(&map, &mut s);
        let mut after = show(&s);
        // An empty set of overrides is a set of overrides.
        after["prefs"]["color_overrides"] = before["prefs"]["color_overrides"].clone();
        after["key_overrides"] = before["key_overrides"].clone();
        for k in ["custom_pronouns"] {
            after["ai"][k] = before["ai"][k].clone();
        }
        after["prefs"]["app_theme"] = before["prefs"]["app_theme"].clone();
        assert_eq!(after, before);
    }

    #[test]
    fn keys_people_and_plugins_come_along() {
        let mut map = defaults();
        for (k, v) in [
            ("ribbonKeyOverrides", json!({"undo": "F8", "redo": ["F9", "Mod-u"], "save": ""})),
            ("pairingPartners", json!([{"code": "abc", "name": "Kim"}, {"code": "def", "name": "Lee"}])),
            ("pairingStarred", json!({"kind": "partner", "ref": "def"})),
            ("pluginsEnabled", json!(true)),
            ("enabledPlugins", json!(["flow"])),
            ("sendDocFormat", json!("default")),
            ("defaultSaveFormat", json!("cmir")),
        ] {
            map.insert(k.into(), v);
        }
        let mut s = fresh();
        s.contacts.push(crate::pairing::Contact { name: "Mine".into(), code: "abc".into(), starred: true, hidden: false });
        s.ai.anthropic_key = "k".into();
        s.recent.push("/x.docx".into());
        apply(&map, &mut s);
        assert_eq!(s.key_overrides["undo"], ["F8"]);
        assert_eq!(s.key_overrides["redo"], ["F9", "Mod-u"]);
        assert!(s.key_overrides["save"].is_empty());
        let who: Vec<_> = s.contacts.iter().map(|c| (c.name.as_str(), c.starred)).collect();
        assert_eq!(who, [("Mine", false), ("Lee", true)]);
        assert_eq!(s.plugins_enabled, ["flow"]);
        assert!(s.presets.send_cmir);
        assert_eq!((s.ai.anthropic_key.as_str(), s.recent.len()), ("k", 1), "this app's own stay");
    }
}
