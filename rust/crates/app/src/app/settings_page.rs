//! The Settings dialog's contents, in the desktop app's order: the same tabs,
//! sections and rows, with the desktop's titles and descriptions. Rows for
//! desktop settings this edition doesn't have yet are shown dimmed with a
//! note, so the two dialogs line up row for row.

use eframe::egui::{self, RichText};

use super::App;
use crate::chrome;
use crate::settings_rows as row;

/// Each section and the tab it is on (`settings_tab_of`).
pub(super) const SECTION_TABS: &[(&str, &str)] = &[
    ("Workspace", "General"),
    ("Editor behavior", "General"),
    ("Word counts", "General"),
    ("Find", "General"),
    ("Timer", "General"),
    ("Backup", "General"),
    ("Performance benchmark", "General"),
    ("CardMirror Native", "General"),
    ("About this install", "General"),
    ("New documents", "Files"),
    ("Send / Read / Marked / Starred docs", "Files"),
    ("File search", "Files"),
    ("Theme & chrome", "Appearance"),
    ("Custom ribbon buttons", "Appearance"),
    ("Document typography", "Appearance"),
    ("Formatting panel", "Appearance"),
    ("Nav pane & indicators", "Appearance"),
    ("Card numbering", "Appearance"),
    ("Timer display", "Appearance"),
    ("Typing", "Editing"),
    ("Cites", "Editing"),
    ("New paragraph on Enter", "Editing"),
    ("Custom styles", "Editing"),
    ("Condense", "Editing"),
    ("Paste", "Editing"),
    ("Formatting operations", "Editing"),
    ("Create Reference", "Editing"),
    ("Highlighting", "Editing"),
    ("Standardize exceptions", "Editing"),
    ("Default colors", "Editing"),
    ("Acronym marking", "Editing"),
    ("Insert surfaces", "Editing"),
    ("Translation", "Editing"),
    ("Cards from Logos", "Editing"),
    ("New flows", "Flow"),
    ("Other debate formats", "Flow"),
    ("Look", "Flow"),
    ("Sending cards", "Flow"),
    ("Flow files", "Flow"),
    ("Comments & AI", "Comments & AI"),
    ("Collaboration", "Collaboration"),
    ("Plugins", "Plugins"),
    ("External apps", "Plugins"),
    ("Verbatim Flow", "Plugins"),
    ("Accessibility", "Accessibility"),
    ("Selecting without dragging", "Accessibility"),
    ("Text alignment", "Accessibility"),
    ("Text width", "Accessibility"),
    ("Voice control (experimental)", "Accessibility"),
];

const MANUAL_URL: &str = "https://github.com/BlueCheeseburger/cardmirror/blob/main/MANUAL.md";
const FORK_FEATURES_URL: &str = "https://github.com/BlueCheeseburger/cardmirror/blob/main/FORK_FEATURES.md";
const PRIVACY_URL: &str = "https://github.com/ant981228/cardmirror/blob/main/PRIVACY.md";
const TERMS_URL: &str = "https://github.com/ant981228/cardmirror/blob/main/TERMS.md";

const DOCX_CMIR: [(bool, &str); 2] = [(false, ".docx \u{2014} Verbatim-compatible (default)"), (true, ".cmir \u{2014} CardMirror native, keeps live views/linked copies live")];
const DOC_FORMAT: [(bool, &str); 2] = [(false, ".docx \u{2014} Word / Verbatim-compatible (default)"), (true, ".cmir \u{2014} CardMirror native")];
const NUMBERS: [(bool, &str); 2] = [(false, "Freeze numbers as heading text (default)"), (true, "Remove numbers")];
const LEVELS: [(u8, &str); 4] = [(1, "Pocket"), (2, "Hat"), (3, "Block"), (4, "Tag")];
const SEPARATORS: [(&str, &str); 10] = [("period", "1."), ("paren", "1)"), ("dash", "1 -"), ("colon", "1:"), ("emdash", "1\u{2014}"), ("endash", "1\u{2013}"), ("doublehyphen", "1--"), ("triplehyphen", "1---"), ("bracket", "1]"), ("brackets", "[1]")];
const INDENTS: [(&str, &str); 3] = [("off", "No indent"), ("tag", "Indent the tag"), ("card", "Indent the whole card")];

/// A title-case block under General (Crash dumps, Back up settings).
fn plain_block(ui: &mut egui::Ui, title: &str, desc: &str, add: impl FnOnce(&mut egui::Ui)) {
    if !chrome::settings_query(ui.ctx()).is_empty() {
        return;
    }
    let t = chrome::tokens_ui(ui);
    ui.add_space(12.0);
    ui.label(chrome::bold(title).size(15.2).color(t.text));
    ui.add(egui::Label::new(RichText::new(desc).size(13.6).color(t.text_muted).line_height(Some(19.0))).wrap());
    ui.add_space(6.0);
    ui.horizontal(add);
    ui.add_space(12.0);
    let r = ui.max_rect();
    let col = if ui.visuals().dark_mode { egui::Color32::from_rgb(0x29, 0x29, 0x29) } else { egui::Color32::from_rgb(0xec, 0xec, 0xec) };
    ui.painter().hline(r.x_range(), ui.cursor().min.y, egui::Stroke::new(1.0_f32, col));
    ui.add_space(1.0);
}

/// One of the four preset saves' destination, folder and format rows.
fn preset_rows(ui: &mut egui::Ui, which: &str, folder: &mut String, cmir: &mut bool, numbers: Option<&mut bool>) {
    let (dest, fold, fmt, num) = match which {
        "send" => ("sendDocDestination", "sendDocFolder", "sendDocFormat", "sendDocNumbering"),
        "read" => ("readDocDestination", "readDocFolder", "readDocFormat", ""),
        "marked" => ("markedCardsDestination", "markedCardsFolder", "markedDocFormat", "markedDocNumbering"),
        _ => ("starredDocDestination", "starredDocFolder", "starredDocFormat", "starredDocNumbering"),
    };
    // Rust keeps one value: an empty folder means "beside the document".
    let id = egui::Id::new(("preset-fixed", which));
    let mut fixed = !folder.is_empty() || ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if row::radio(ui, dest, &mut fixed, &[(false, "Same folder as the document (default)"), (true, "Fixed folder (set below)")]) {
        if !fixed {
            folder.clear();
        }
        ui.data_mut(|d| d.insert_temp(id, fixed));
    }
    ui.add_enabled_ui(fixed, |ui| row::folder(ui, fold, folder));
    row::radio(ui, fmt, cmir, &DOC_FORMAT);
    if let Some(n) = numbers {
        row::radio(ui, num, n, &NUMBERS);
    }
}

impl App {
    /// The open tab's sections (or, while searching, every matching row).
    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str), refont: &mut bool) {
        self.settings_general(ui, ctx, show, head);
        self.settings_files(ui, show, head);
        self.settings_appearance(ui, show, head, refont);
        self.settings_editing(ui, show, head);
        self.settings_flow(ui, show, head);
        if show("Comments & AI") {
            chrome::setting_section(ui, "Comments & AI");
            self.settings_comments_ai(ui);
        }
        if show("Collaboration") {
            chrome::setting_section(ui, "Collaboration");
            ui.scope(|ui| self.sharing_settings(ui, ctx));
        }
        if show("Plugins") {
            chrome::setting_section(ui, "Plugins");
            let (t, d) = crate::settings_meta::meta("pluginsEnabled");
            chrome::setting_below(ui, t, Some(d), |ui| self.plugin_settings(ui));
        }
        if show("External apps") {
            head(ui, "External apps");
            row::select(ui, "externalInsertPolicy", &mut self.settings.prefs.external_insert, &[("ask".to_string(), "Ask for each app"), ("open".to_string(), "Allow all (identification optional)"), ("off".to_string(), "Block all")]);
            self.external_apps_editor(ui);
            ui.add_space(10.0);
        }
        if show("Verbatim Flow") {
            head(ui, "Verbatim Flow");
            row::chk(ui, "flowHostOnLaunch", &mut self.settings.flow_host_on_launch);
        }
        self.settings_accessibility(ui, ctx, show, head, refont);
    }

    fn settings_general(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str)) {
        let s = &mut self.settings;
        if show("Workspace") {
            head(ui, "Workspace");
            row::chk_not(ui, "autoApplyDiskChanges", &mut s.no_auto_apply_disk);
            row::chk(ui, "multiDocWorkspace", &mut s.workspace);
            row::block(ui, "arrangeSpeechSide", |ui| {
                ui.selectable_value(&mut s.arrange_speech_left, true, "Speech doc on the left");
                ui.selectable_value(&mut s.arrange_speech_left, false, "Speech doc on the right");
            });
            let mut pct = crate::placement::speech_pct_or_default(s.arrange_speech_pct);
            if row::num(ui, "arrangeSpeechPct", egui::DragValue::new(&mut pct).range(crate::placement::MIN_SPEECH_PCT..=crate::placement::MAX_SPEECH_PCT)).changed() {
                s.arrange_speech_pct = pct;
            }
            row::chk(ui, "newSpeechDocInSpeechSlot", &mut s.prefs.new_speech_in_slot);
            row::chk(ui, "autoMarkSpeechSlotDoc", &mut s.prefs.auto_mark_speech);
            row::chk(ui, "swapOnPaneDrop", &mut s.prefs.swap_on_drop);
            let panes = s.workspace;
            ui.add_enabled_ui(panes, |ui| row::radio(ui, "multiDocLayoutMode", &mut s.wide_layout, &[(false, "Compact \u{2014} all 3 panes side by side"), (true, "Wide-scroll \u{2014} 2 full + edge of 3rd (click to snap)")]));
            row::block(ui, "navMaxLevel", |ui| {
                for (v, l) in LEVELS {
                    ui.selectable_value(&mut s.outline_max_level, v, l);
                }
            });
            row::below(ui, "homeTips", |ui| {
                let p = &mut s.prefs;
                ui.horizontal_wrapped(|ui| {
                    for (v, l, d) in cardmirror_core::tips::AUDIENCES {
                        if ui.selectable_label(p.home_tips == *v, *l).on_hover_text(*d).clicked() {
                            p.home_tips = v.to_string();
                        }
                    }
                });
                ui.add_space(4.0);
                let n = p.home_tips_known.len();
                let label = if n == 0 { "Bring back checked-off tips".to_string() } else { format!("Bring back checked-off tips ({n})") };
                if ui.add_enabled(n > 0, egui::Button::new(label)).on_hover_text("Show the tips you checked off as known again.").on_disabled_hover_text("No tips have been checked off.").clicked() {
                    p.home_tips_known.clear();
                }
            });
            row::chk(ui, "dragInteractions", &mut s.prefs.drag_rearrange);
            row::chk(ui, "navFollowCursor", &mut s.prefs.nav_follow_cursor);
            // Native-only: the Home screen's Last workspace.
            let mut remember = !s.no_last_workspace;
            if chrome::setting_check(ui, &mut remember, "Remember my last workspace", Some("Offer the windows and documents you had open when you last quit, on the Home screen under Last workspace. Save Current Layout keeps a set on purpose.")).changed() {
                s.no_last_workspace = !remember;
            }
        }
        if show("Editor behavior") {
            head(ui, "Editor behavior");
            row::chk(ui, "editorSpellcheck", &mut s.spellcheck);
            let spell = s.spellcheck;
            ui.add_enabled_ui(spell, |ui| row::chk_not(ui, "spellcheckSkipNames", &mut s.spell_check_names));
            row::chk(ui, "jumpToDocTopOnReadModeToggle", &mut s.prefs.read_mode_jump_top);
            let r = &mut s.display.read;
            row::chk(ui, "readModeParagraphIntegrity", &mut r.paragraph_integrity);
            row::chk(ui, "readModeKeepEntireCite", &mut r.keep_entire_cite);
            row::chk(ui, "readModeBoldCites", &mut r.bold_cites);
            row::chk(ui, "readModeShowUndertags", &mut r.show_undertags);
            row::chk(ui, "readModeShowBackground", &mut r.show_background);
            row::chk(ui, "repeatWithModY", &mut s.prefs.repeat_with_redo);
            row::chk(ui, "dragSelectsWholeWords", &mut s.prefs.drag_whole_words);
            let cap = &mut self.pickup_capture;
            row::below(ui, "editorPickupChord", |ui| Self::pickup_editor(ui, &mut s.prefs.pickup_chord, cap));
        }
        if show("Word counts") {
            head(ui, "Word counts");
            let rs = &mut s.reading;
            row::below(ui, "readers", |ui| crate::reading::readers_editor(ui, rs));
            row::block(ui, "defaultSpeakingMode", |ui| {
                ui.selectable_value(&mut rs.default_lay, false, "Flow");
                ui.selectable_value(&mut rs.default_lay, true, "Lay");
            });
            row::chk(ui, "liveDocWordCount", &mut rs.live_doc);
            row::chk(ui, "liveSelectionWordCount", &mut rs.live_selection);
            row::chk(ui, "liveContainerReadTime", &mut rs.live_container);
            row::chk(ui, "liveRemainingReadTime", &mut rs.live_remaining);
            let orders: Vec<(String, &str)> = crate::reading::ORDERS.iter().map(|(k, l)| (k.to_string(), *l)).collect();
            row::below(ui, "wordCountOrder", |ui| {
                ui.horizontal(|ui| {
                    ui.label("While editing");
                    row::combo(ui, "order-edit", &mut rs.order_edit, &orders);
                    ui.add_space(12.0);
                    ui.label("In read mode");
                    row::combo(ui, "order-read", &mut rs.order_read, &orders);
                });
            });
        }
        if show("Find") {
            head(ui, "Find");
            row::chk(ui, "findRememberLastQuery", &mut s.prefs.find_remember);
            let order = &mut s.prefs.find_order;
            row::below(ui, "findCategoryOrder", |ui| {
                let mut swap = None;
                let n = order.len();
                for (k, c) in order.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. {}", k + 1, match c.as_str() { "heading" => "Headings", "tag" => "Tags", "analytic" => "Analytics", "undertag" => "Undertags", "cite" => "Cites", _ => "Everything else" }));
                        if ui.add_enabled(k > 0, egui::Button::new("\u{2191}").small()).on_hover_text("Move up").clicked() {
                            swap = Some((k, k - 1));
                        }
                        if ui.add_enabled(k + 1 < n, egui::Button::new("\u{2193}").small()).on_hover_text("Move down").clicked() {
                            swap = Some((k, k + 1));
                        }
                    });
                }
                if let Some((a, b)) = swap {
                    order.swap(a, b);
                }
            });
        }
        if show("Timer") {
            head(ui, "Timer");
            let rs = &mut s.reading;
            row::block(ui, "timerProfile", |ui| {
                for id in ["highSchool", "college", "pomodoro"] {
                    let label = cardmirror_core::timer::PROFILES.iter().find(|p| p.0 == id).map_or(id, |p| p.1);
                    if ui.selectable_label(rs.timer_profile == id, label).clicked() {
                        rs.apply_profile(id);
                    }
                }
            });
            row::below(ui, "timerProfiles", |ui| crate::reading::timer_durations(ui, rs));
            row::chk(ui, "timerShowFourthPreset", &mut rs.show_fourth_preset);
        }
        if show("Backup") {
            head(ui, "Backup");
            let (hs, usage, confirm) = (&mut self.settings.history, &mut self.history_usage, &mut self.history_confirm_clear);
            row::below(ui, "versionHistory", |ui| crate::history::settings_ui(ui, hs, usage, confirm));
        }
        if show("Performance benchmark") {
            head(ui, "Performance benchmark");
            let desc = "Runs a battery of real in-editor operations on a copy of the currently open document \u{2014} scrolling, jumping between headings, and a short editing sequence \u{2014} and reports frame rate, frame-time percentiles, and latencies. Open your test document first (a large one tells the most); the copy is driven on screen while it runs, and your document isn't touched.";
            let mut run = false;
            chrome::setting_row(ui, "Performance benchmark", Some(desc), |ui| run = ui.button("Run benchmark").clicked());
            if run {
                self.start_benchmark(ctx);
            }
        }
        if show("CardMirror Native") {
            head(ui, "CardMirror Native");
            self.switching_section(ui);
        }
        if show("About this install") {
            head(ui, "About this install");
            if chrome::settings_query(ui.ctx()).is_empty() || "about this install updates check for updates".contains(&chrome::settings_query(ui.ctx())) {
                let t = chrome::tokens_ui(ui);
                ui.add_space(8.0);
                egui::Grid::new("install-info").num_columns(2).spacing([28.0, 6.0]).show(ui, |ui| {
                    let os = if cfg!(target_os = "macos") { "macOS" } else if cfg!(windows) { "Windows" } else { "Linux" };
                    for (k, v) in [("Version", super::APP_VERSION), ("Host", "Native (Rust)"), ("Operating system", os), ("Architecture", std::env::consts::ARCH)] {
                        ui.label(RichText::new(k).size(13.6).color(t.text_muted));
                        ui.label(RichText::new(v).size(13.6).color(t.text));
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
                self.updater.settings_ui(ui, ctx, &mut self.settings.no_auto_update_check, &mut self.settings.update_checks_paused_until);
                ui.add_space(12.0);
                let r = ui.max_rect();
                let col = if ui.visuals().dark_mode { egui::Color32::from_rgb(0x29, 0x29, 0x29) } else { egui::Color32::from_rgb(0xec, 0xec, 0xec) };
                ui.painter().hline(r.x_range(), ui.cursor().min.y, egui::Stroke::new(1.0_f32, col));
                ui.add_space(1.0);
            }
            plain_block(ui, "Crash dumps", "If CardMirror ever crashes, the system saves a diagnostic dump in this folder. Attaching the newest file to a bug report helps pin down the cause \u{2014} nothing is sent anywhere unless you share it yourself.", |ui| {
                if ui.button("Open crash dumps folder").clicked() {
                    if let Some(d) = crate::persist::recovery_dir() {
                        let _ = std::fs::create_dir_all(&d);
                        super::reveal_path(&d);
                    }
                }
            });
            let mut export = false;
            let mut import = false;
            plain_block(ui, "Back up settings", "Save all your settings \u{2014} shortcuts, keyboard macros, appearance, and the rest \u{2014} to a file, or import a file to replace them. Importing overwrites your current settings. Your API keys (Anthropic, OpenRouter, Google Translate) and MyMemory email are never included.", |ui| {
                export = ui.button("Export settings\u{2026}").clicked();
                import = ui.button("Import settings\u{2026}").clicked();
            });
            if export {
                self.export_settings_file(ctx);
            }
            if import {
                self.import_settings_file(ctx);
            }
            if chrome::settings_query(ui.ctx()).is_empty() {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        let links = [("User Manual \u{2197}", MANUAL_URL), ("What This Fork Adds \u{2197}", FORK_FEATURES_URL), ("Privacy Policy \u{2197}", PRIVACY_URL), ("Terms of Use \u{2197}", TERMS_URL)];
                        let w: f32 = 470.0;
                        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                        for (k, (l, u)) in links.iter().enumerate() {
                            if k > 0 {
                                ui.label(RichText::new("\u{b7}").color(chrome::tokens_ui(ui).text_muted));
                            }
                            if ui.add(egui::Label::new(RichText::new(*l).size(13.6).color(chrome::tokens_ui(ui).accent)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(*u));
                            }
                        }
                    });
                });
            }
        }
    }

    fn settings_files(&mut self, ui: &mut egui::Ui, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str)) {
        let s = &mut self.settings;
        if show("New documents") {
            head(ui, "New documents");
            row::chk(ui, "showOnboardingStarter", &mut s.prefs.onboarding_starter);
            row::folder(ui, "defaultSpeechDocFolder", &mut s.speech_folder);
            row::radio(ui, "defaultSpeechDocFormat", &mut s.speech_cmir, &DOCX_CMIR);
            row::below(ui, "speechDocFilenameTemplate", |ui| {
                chrome::settings_text(ui, &mut s.speech_template, "Speech {speech} {date:M-D h-mmA}", false);
            });
            row::select(ui, "defaultSaveFormat", &mut s.prefs.default_format, &[("docx".to_string(), ".docx \u{2014} Word / Verbatim-compatible (default)"), ("cmir".to_string(), ".cmir \u{2014} CardMirror native")]);
            row::select(ui, "defaultTextStyle", &mut s.prefs.default_text_style, &[("pocket".to_string(), "Pocket"), ("hat".to_string(), "Hat"), ("block".to_string(), "Block"), ("tag".to_string(), "Tag"), ("analytic".to_string(), "Analytic (default)"), ("undertag".to_string(), "Undertag"), ("normal".to_string(), "Clear (a plain paragraph)")]);
            row::chk_not(ui, "includeSpeechDocPocket", &mut s.speech_no_pocket);
            // Native-only file settings.
            chrome::setting_check(ui, &mut s.autosave_default, "Turn autosave on for documents I open", Some("Each document you open starts with autosave on. The save button's autosave toggle still turns it off for one document."));
            chrome::setting_row(ui, "Default font written into .docx", Some("The font Word files you save name for their text, so they open in Word looking the way they do here."), |ui| {
                chrome::settings_text(ui, &mut s.export_font, "Calibri", false);
            });
        }
        if show("Send / Read / Marked / Starred docs") {
            head(ui, "Send / Read / Marked / Starred docs");
            let ps = &mut s.presets;
            row::chk(ui, "prefixPresetSaves", &mut ps.use_prefix);
            row::text(ui, "sendDocPrefix", &mut ps.send_prefix, "SEND_");
            row::text(ui, "readDocPrefix", &mut ps.read_prefix, "READ_");
            row::text(ui, "markedDocPrefix", &mut ps.marked_prefix, "MARKED_");
            row::text(ui, "starredDocPrefix", &mut ps.starred_prefix, "STARRED_");
            row::chk(ui, "exportSaveUndo", &mut s.prefs.export_save_undo);
            preset_rows(ui, "send", &mut ps.send_folder, &mut ps.send_cmir, Some(&mut ps.send_remove_numbers));
            preset_rows(ui, "read", &mut ps.read_folder, &mut ps.read_cmir, None);
            preset_rows(ui, "marked", &mut ps.marked_folder, &mut ps.marked_cmir, Some(&mut ps.marked_remove_numbers));
            preset_rows(ui, "starred", &mut ps.starred_folder, &mut ps.starred_cmir, Some(&mut ps.starred_remove_numbers));
        }
        if show("File search") {
            head(ui, "File search");
            row::folder_list(ui, "fileSearchRoots", &mut s.file_search.roots);
            row::folder_list(ui, "fileSearchExclusions", &mut s.file_search.exclusions);
            row::folder_list(ui, "fileSearchHighestFolders", &mut s.file_search_highest);
            row::folder_list(ui, "fileSearchPreferredFolders", &mut s.file_search_preferred);
            let mut words = s.author_attack_words.clone().filter(|w| w != cardmirror_core::authorsearch::PREVIOUS_DEFAULT_ATTACK_WORDS).unwrap_or_else(|| cardmirror_core::authorsearch::DEFAULT_ATTACK_WORDS.to_string());
            if row::text(ui, "authorAttackWords", &mut words, "") {
                s.author_attack_words = (words != cardmirror_core::authorsearch::DEFAULT_ATTACK_WORDS).then_some(words);
            }
            if s.file_search.formats.is_empty() {
                s.file_search.formats = "both".into();
            }
            row::radio(ui, "fileSearchFormats", &mut s.file_search.formats, &[("both".to_string(), "Both .cmir and .docx (default)"), ("cmir".to_string(), ".cmir only"), ("docx".to_string(), ".docx only")]);
            row::below(ui, "fileSearchObjectTypes", |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut kinds = s.file_search_object_types.clone().unwrap_or_else(|| vec!["block".into(), "tag".into()]);
                    let before = kinds.clone();
                    for (k, l) in [("pocket", "Pockets"), ("hat", "Hats"), ("block", "Blocks"), ("tag", "Tags"), ("analytic", "Analytics"), ("cite", "Cites")] {
                        let mut on = kinds.iter().any(|x| x == k);
                        if ui.checkbox(&mut on, l).changed() {
                            kinds.retain(|x| x != k);
                            if on {
                                kinds.push(k.into());
                            }
                        }
                    }
                    if kinds != before {
                        s.file_search_object_types = Some(kinds);
                    }
                });
            });
            let mut depth = s.file_search_outline_depth.unwrap_or(3);
            row::block(ui, "fileSearchOutlineDepth", |ui| {
                for (v, l) in LEVELS {
                    if ui.selectable_value(&mut depth, v, l).changed() {
                        s.file_search_outline_depth = Some(depth);
                    }
                }
            });
            row::radio(ui, "fileSearchTiebreak", &mut s.file_search_alphabetical, &[(false, "Recency \u{2014} most recently edited first"), (true, "Alphabetical \u{2014} by file name")]);
            row::chk(ui, "pinAutoEnabled", &mut self.settings.prefs.pin_auto);
            if let Ok(d) = self.file_index.data.lock() {
                let st = d.status;
                if !d.scope.roots.is_empty() && chrome::settings_query(ui.ctx()).is_empty() {
                    let cards: usize = d.taglines.iter().map(|t| t.record.tags.len()).sum();
                    ui.add_space(8.0);
                    ui.label(RichText::new(if st.running { format!("Indexing\u{2026} {} of {} files", st.indexed, st.files) } else { format!("{} files, {} cards indexed{}", st.files, cardmirror_core::readtime::format_number(cards), if st.capped { " (full: the oldest files are left out)" } else { "" }) }).size(13.6).color(chrome::tokens_ui(ui).text_muted));
                }
            }
        }
    }

    fn settings_appearance(&mut self, ui: &mut egui::Ui, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str), refont: &mut bool) {
        if show("Theme & chrome") {
            head(ui, "Theme & chrome");
            let d = &mut self.settings.display;
            row::block(ui, "theme", |ui| {
                ui.selectable_value(&mut d.theme, "light".to_string(), "Light");
                ui.selectable_value(&mut d.theme, "dark".to_string(), "Dark");
                ui.selectable_value(&mut d.theme, "system".to_string(), "System");
            });
            row::below(ui, "appTheme", |ui| crate::theme_picker::show(ui, &mut self.settings.prefs.app_theme));
            row::segments(ui, "docTheme", &mut d.doc_theme, &[("light".to_string(), "Light"), ("dark".to_string(), "Dark"), ("follow".to_string(), "Follow app theme")]);
            if !cfg!(target_os = "linux") {
                row::chk(ui, "systemTitleBar", &mut self.settings.prefs.system_title_bar);
            }
            row::segments(ui, "iconSet", &mut self.settings.prefs.icon_set, &[("modern".to_string(), "Modern"), ("classic".to_string(), "Classic")]);
            row::chk(ui, "showExtraFormattingButtons", &mut self.settings.prefs.extra_formatting);
            row::select(ui, "ribbonTooltipMode", &mut self.settings.prefs.tooltip_mode, &[("both".to_string(), "Label and shortcut"), ("tooltip".to_string(), "Label only"), ("shortcut".to_string(), "Shortcut only"), ("none".to_string(), "No tooltips")]);
            let d = &mut self.settings.display;
        }
        if show("Custom ribbon buttons") {
            head(ui, "Custom ribbon buttons");
            row::below(ui, "ribbonCustomButtons", |ui| self.ribbon_button_settings(ui));
        }
        if show("Document typography") {
            head(ui, "Document typography");
            let d = &mut self.settings.display;
            row::below(ui, "displaySizes", |ui| {
                egui::Grid::new("style-sizes").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                    for (l, v, lo, hi) in [("Pocket", &mut d.pocket_pt, 12.0, 40.0), ("Hat", &mut d.hat_pt, 10.0, 36.0), ("Block", &mut d.block_pt, 10.0, 30.0), ("Tag", &mut d.tag_pt, 8.0, 24.0), ("Analytic", &mut d.analytic_pt, 8.0, 24.0), ("Cite", &mut d.cite_pt, 8.0, 24.0), ("Undertag", &mut d.undertag_pt, 8.0, 24.0), ("Body", &mut d.body_pt, 6.0, 20.0)] {
                        ui.label(l);
                        ui.add_sized([90.0, 24.0], egui::DragValue::new(v).range(lo..=hi).speed(0.5));
                        ui.end_row();
                    }
                    ui.label("Un-underlined text");
                    ui.add_sized([90.0, 24.0], egui::DragValue::new(&mut d.small_body_ratio).range(0.4..=1.0).speed(0.01));
                    ui.end_row();
                });
            });
            {
                let hide = &mut self.settings.display.hide_read_boxes;
                let ty = &mut self.settings.display.typo;
                row::below(ui, "displayTypography", |ui| {
                    egui::Grid::new("typography").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        let flags: [(&str, &mut bool); 9] = [("Pocket: boxed", &mut ty.pocket_box), ("Hat: double underline", &mut ty.hat_double), ("Cite: underlined", &mut ty.cite_underlined), ("Underline: bold", &mut ty.underline_bold), ("Undertag: italic", &mut ty.undertag_italic), ("Undertag: bold", &mut ty.undertag_bold), ("Emphasis: bold", &mut ty.emphasis_bold), ("Emphasis: italic", &mut ty.emphasis_italic), ("Emphasis: boxed", &mut ty.emphasis_box)];
                        for (k, (label, v)) in flags.into_iter().enumerate() {
                            ui.checkbox(v, label);
                            if k % 2 == 1 {
                                ui.end_row();
                            }
                        }
                        ui.end_row();
                        ui.label("Emphasis box thickness:");
                        ui.add(egui::DragValue::new(&mut ty.emphasis_box_pt).range(0.25..=6.0).speed(0.05).suffix(" pt"));
                        ui.end_row();
                        ui.checkbox(hide, "Hide all emphasis borders in read mode");
                        ui.end_row();
                        ui.label("Pocket box thickness:");
                        ui.add(egui::DragValue::new(&mut ty.pocket_box_pt).range(0.25..=6.0).speed(0.05).suffix(" pt"));
                        ui.end_row();
                        ui.label("Underline thickness:");
                        ui.add(egui::DragValue::new(&mut ty.underline_pt).range(0.0..=6.0).speed(0.05).suffix(" pt")).on_hover_text("0 = the font's own thickness");
                        ui.end_row();
                    });
                });
            }
            let fam = self.font_family.clone();
            let d = &mut self.settings.display;
            row::below(ui, "bodyFont", |ui| {
                if row::font_picker(ui, "bodyFont", &mut d.font, None) {
                    *refont = true;
                }
                let _ = &fam;
            });
            {
                let lh = &mut d.line_heights;
                row::below(ui, "lineHeight", |ui| {
                    egui::Grid::new("line-heights").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        for (label, v) in [("Body", &mut lh.body), ("Cite paragraphs", &mut lh.cite), ("Tags", &mut lh.tag), ("Analytics", &mut lh.analytic), ("Pocket / Hat / Block", &mut lh.heading), ("Undertags", &mut lh.undertag)] {
                            ui.label(label);
                            ui.add(egui::DragValue::new(v).range(0.8..=3.0).speed(0.01).max_decimals(2));
                            ui.end_row();
                        }
                    });
                });
                let sp = &mut d.spacing;
                row::below(ui, "displayParagraphSpacing", |ui| {
                    egui::Grid::new("para-spacing").num_columns(3).spacing([24.0, 6.0]).show(ui, |ui| {
                        ui.label("");
                        ui.label(RichText::new("Before").color(chrome::tokens_ui(ui).text_muted));
                        ui.label(RichText::new("After").color(chrome::tokens_ui(ui).text_muted));
                        ui.end_row();
                        for (label, v) in [("Body", &mut sp.body), ("Cite paragraphs", &mut sp.cite), ("Tags", &mut sp.tag), ("Analytics", &mut sp.analytic), ("Pockets", &mut sp.pocket), ("Hats", &mut sp.hat), ("Blocks", &mut sp.block), ("Undertags", &mut sp.undertag)] {
                            ui.label(label);
                            ui.add(egui::DragValue::new(&mut v.0).range(0.0..=72.0).speed(0.5).suffix(" pt"));
                            ui.add(egui::DragValue::new(&mut v.1).range(0.0..=72.0).speed(0.5).suffix(" pt"));
                            ui.end_row();
                        }
                    });
                });
                let co = &mut d.colors;
                row::below(ui, "displayColors", |ui| {
                    egui::Grid::new("style-colors").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        for (label, v) in [("Analytic", &mut co.analytic), ("Undertag", &mut co.undertag), ("Reading marker", &mut co.reading_marker), ("Linked copy: source updated", &mut co.zone_diverged)] {
                            ui.label(label);
                            row::color_cell(ui, v);
                            ui.end_row();
                        }
                    });
                });
            }
            row::chk(ui, "distinguishShading", &mut d.distinguish_shading);
            row::chk(ui, "markerPill", &mut d.marker_pill);
            row::chk(ui, "markUnreadAfterMarker", &mut d.mark_unread);
            row::chk(ui, "underlineFollowsFontColor", &mut d.underline_follows_color);
        }
        if show("Formatting panel") {
            head(ui, "Formatting panel");
            let pr = &mut self.settings.prefs;
            row::chk(ui, "showCharacterStyles", &mut pr.character_styles);
            row::select(ui, "formattingPanelMode", &mut pr.panel_mode, &[("labels".to_string(), "Show style names"), ("shortcuts".to_string(), "Show keyboard shortcuts"), ("both".to_string(), "Show name \u{b7} shortcut"), ("hidden".to_string(), "Hide the panel")]);
            row::chk(ui, "formattingPanelPreview", &mut pr.panel_preview);
        }
        if show("Nav pane & indicators") {
            head(ui, "Nav pane & indicators");
            let pr = &mut self.settings.prefs;
            row::chk(ui, "formatNavPaneByType", &mut pr.nav_by_type);
            row::num(ui, "navFontScalePct", egui::DragValue::new(&mut pr.nav_font_pct).range(50..=200).suffix(" %"));
            row::segments(ui, "navLongHeadings", &mut self.settings.nav_long, &[(0u8, "Cut off the end"), (1, "Cut off the middle"), (2, "Wrap")]);
            row::chk(ui, "showCitePreview", &mut self.settings.prefs.cite_preview);
            row::chk(ui, "flashcardDueDot", &mut self.settings.prefs.flashcard_dot);
        }
        if show("Card numbering") {
            head(ui, "Card numbering");
            let d = &mut self.settings.display;
            row::chk(ui, "showCardNumbering", &mut d.show_numbering);
            row::chk(ui, "showNumberingButtons", &mut self.settings.prefs.numbering_buttons);
            let subs: Vec<(&str, String)> = SEPARATORS.iter().map(|(k, l)| (*k, l.replace('1', "a"))).collect();
            let subs: Vec<(&str, &str)> = subs.iter().map(|(k, l)| (*k, l.as_str())).collect();
            let mut nf = d.num_format.as_str().to_string();
            let nums: Vec<(String, &str)> = SEPARATORS.iter().map(|(k, l)| (k.to_string(), *l)).collect();
            if row::select(ui, "cardNumberingFormat", &mut nf, &nums) {
                d.num_format = nf;
            }
            let subs: Vec<(String, &str)> = subs.iter().map(|(k, l)| (k.to_string(), *l)).collect();
            row::select(ui, "cardNumberingSubFormat", &mut d.sub_format, &subs);
            row::chk(ui, "cardNumberingSubCapitalized", &mut d.sub_caps);
            row::chk(ui, "cardNumberingSubBold", &mut d.sub_bold);
            {
                let ov = &mut self.settings.prefs.color_overrides;
                row::below(ui, "customColorOverrides:cardNumberColor", |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut d.num_match, "Match heading");
                        if d.num_match {
                            ui.disable();
                        }
                        let mut c = ov.get("pmd-c-card-number").cloned().unwrap_or_else(|| "#1f4e9c".into());
                        if row::color_cell(ui, &mut c) {
                            ov.insert("pmd-c-card-number".into(), c);
                        }
                        if ov.contains_key("pmd-c-card-number") && ui.button("Reset").clicked() {
                            ov.remove("pmd-c-card-number");
                        }
                    });
                });
            }
            let ind: Vec<(String, &str)> = INDENTS.iter().map(|(k, l)| (k.to_string(), *l)).collect();
            row::select(ui, "cardNumberingIndent", &mut d.num_indent, &ind);
            row::select(ui, "cardNumberingSubIndent", &mut d.sub_indent, &ind);
        }
        if show("Timer display") {
            head(ui, "Timer display");
            let rs = &mut self.settings.reading;
            row::block(ui, "timerPrepLabel", |ui| {
                for (k, l) in [("both", "Both"), ("text", "Text only"), ("color", "Color only")] {
                    ui.selectable_value(&mut rs.prep_label, k.to_string(), l);
                }
            });
            row::chk(ui, "timerCompact", &mut self.settings.prefs.timer_compact);
            row::chk(ui, "paceGuides", &mut rs.pace_guides);
            row::chk(ui, "autoScrollWithTimer", &mut rs.auto_scroll_with_timer);
            row::chk(ui, "timerFlashEnabled", &mut rs.flash);
            row::below(ui, "timerFlashSeconds", |ui| {
                let mut txt = rs.flash_secs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
                if chrome::settings_text(ui, &mut txt, "", false).changed() {
                    rs.flash_secs = txt.split([',', ' ']).filter_map(|x| x.trim().parse().ok()).collect();
                }
            });
            row::chk(ui, "timerSoundEnabled", &mut rs.sound);
            let sound = rs.sound;
            ui.add_enabled_ui(sound, |ui| {
                row::row(ui, "timerSoundVolume", |ui| {
                    ui.add(egui::Slider::new(&mut rs.sound_volume, 0.0..=100.0).show_value(true));
                    if ui.button("Test").clicked() {
                        crate::beep::play(crate::beep::Kind::End, rs.sound_volume);
                    }
                })
            });
        }
    }

    fn settings_editing(&mut self, ui: &mut egui::Ui, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str)) {
        if show("Typing") {
            head(ui, "Typing");
            let s = &mut self.settings;
            let ac = &mut s.autocorrect;
            row::chk(ui, "smartQuotes", &mut ac.smart_quotes);
            let sq = ac.smart_quotes;
            ui.add_enabled_ui(sq, |ui| row::chk(ui, "smartQuoteDatesAsApostrophes", &mut ac.quote_years));
            row::chk(ui, "autoLinkUrls", &mut ac.link_urls);
            let styles: [(String, &str); 4] = [("en".into(), "\u{2013} en dash"), ("en-spaced".into(), "\u{2013} en dash (spaced)"), ("em".into(), "\u{2014} em dash"), ("em-spaced".into(), "\u{2014} em dash (spaced)")];
            row::below(ui, "customDashEnabled", |ui| {
                ui.horizontal(|ui| {
                    chrome::checkbox(ui, &mut ac.custom_dash);
                    row::combo(ui, "dash-trigger", &mut ac.dash_trigger, &[("---".to_string(), "---"), ("--".to_string(), "--")]);
                    ui.label("\u{2192}");
                    row::combo(ui, "dash-style", &mut ac.dash_style, &styles);
                });
                ui.horizontal(|ui| {
                    let other = if ac.dash_trigger == "---" { "--" } else { "---" };
                    ui.add_enabled(ac.custom_dash, egui::Checkbox::new(&mut ac.dash_other, format!("Also {other} \u{2192}")));
                    row::combo(ui, "dash-other-style", &mut ac.dash_other_style, &styles);
                });
            });
            row::chk(ui, "autoCapitalizeSentences", &mut ac.auto_capitalize);
            let (from, to) = (&mut s.ac_new_from, &mut s.ac_new_to);
            row::below(ui, "customAutocorrectEnabled", |ui| {
                ui.checkbox(&mut ac.custom_autocorrect, "On");
                let mut remove = None;
                for (k, (f, t)) in ac.entries.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{f} \u{2192} {t}"));
                        if ui.small_button("\u{d7}").clicked() {
                            remove = Some(k);
                        }
                    });
                }
                if let Some(k) = remove {
                    ac.entries.remove(k);
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(from).hint_text("type").desired_width(100.0));
                    ui.label("\u{2192}");
                    ui.add(egui::TextEdit::singleline(to).hint_text("becomes").desired_width(160.0));
                    let f = from.trim().to_string();
                    let dup = ac.entries.iter().any(|(x, _)| *x == f);
                    if ui.add_enabled(!f.is_empty() && !dup, egui::Button::new("Add")).clicked() {
                        ac.entries.push((f, to.clone()));
                        from.clear();
                        to.clear();
                    }
                });
            });
        }
        if show("Cites") {
            head(ui, "Cites");
            row::chk(ui, "copyPreviousCiteNearestOnly", &mut self.settings.colors.cite_nearest_only);
        }
        if show("New paragraph on Enter") {
            head(ui, "New paragraph on Enter");
            {
                let ea = &mut self.settings.prefs.enter_after;
                row::below(ui, "enterAfterPocket", |ui| {
                    let opts: Vec<(String, &str)> = [("normal", "Normal paragraph"), ("pocket", "Pocket"), ("hat", "Hat"), ("block", "Block"), ("tag", "Tag"), ("analytic", "Analytic"), ("undertag", "Undertag")].iter().map(|(v, l)| (v.to_string(), *l)).collect();
                    egui::Grid::new("enter-after").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        for (k, label) in ["After a Pocket", "After a Hat", "After a Block", "After a Tag", "After an Analytic", "After an Undertag"].into_iter().enumerate() {
                            ui.label(label);
                            row::combo(ui, &format!("enter-after-{k}"), &mut ea[k], &opts);
                            ui.end_row();
                        }
                    });
                });
            }
            row::chk(ui, "enterAlwaysAnalytic", &mut self.settings.prefs.enter_analytic);
        }
        if show("Custom styles") {
            head(ui, "Custom styles");
            row::below(ui, "customStyles", |ui| self.custom_styles_settings(ui));
        }
        if show("Condense") {
            head(ui, "Condense");
            let s = &mut self.settings;
            row::chk_not(ui, "paragraphIntegrity", &mut s.integrity_off);
            row::chk_not(ui, "usePilcrows", &mut s.no_pilcrows);
            row::chk(ui, "condenseOnPaste", &mut self.settings.prefs.condense_on_paste);
        }
        if show("Paste") {
            head(ui, "Paste");
            row::chk(ui, "smartPasteConversion", &mut self.settings.prefs.smart_paste);
            row::select(ui, "pasteCursor", &mut self.settings.prefs.paste_cursor, &[("after".to_string(), "End of the pasted content (default)"), ("tag".to_string(), "End of the pasted tag \u{2014} ready to rename it")]);
        }
        if show("Condense") {
            head(ui, "Condense");
            let s = &mut self.settings;
            use cardmirror_core::condense::HeadingMode;
            row::radio(ui, "headingMode", &mut s.heading_mode, &[(HeadingMode::Strict, "Strict \u{2014} don't condense if headings are in the selection"), (HeadingMode::Respect, "Respect \u{2014} keep headings separate, merge the rest (default)"), (HeadingMode::Demolish, "Demolish \u{2014} merge everything, headings included")]);
            if s.warning_delim.is_empty() {
                s.warning_delim = "[".into();
            }
            let opts: Vec<(String, String)> = ["[", "[[", "<", "<<", "{", "{{"].iter().map(|o| {
                let close: String = o.chars().rev().map(|c| match c { '[' => ']', '<' => '>', _ => '}' }).collect();
                (o.to_string(), format!("{o}PARAGRAPH INTEGRITY PAUSES{close}"))
            }).collect();
            let mut opts: Vec<(String, &str)> = opts.iter().map(|(k, l)| (k.clone(), l.as_str())).collect();
            opts.push(("custom".into(), "Custom (must set both):"));
            row::radio_and(ui, "condenseWarningDelimiter", &mut s.warning_delim, &opts, |ui| {
                for (v, hint) in [(&mut s.warning_pause, "replaces [PARAGRAPH INTEGRITY PAUSES]"), (&mut s.warning_resume, "replaces [PARAGRAPH INTEGRITY RESUMES]")] {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(300.0));
                    });
                }
            });
        }
        if show("Formatting operations") {
            head(ui, "Formatting operations");
            let s = &mut self.settings;
            row::chk(ui, "extractUndertagInQuotes", &mut s.undertag_quotes);
            row::chk_not(ui, "autoBridgeFormattingGaps", &mut s.gap_bridge_off);
            row::radio(ui, "formattingGapClass", &mut s.gap_whitespace_only, &[(false, "Whitespace and punctuation"), (true, "Whitespace only")]);
            let mut pt = s.shrink_to_pt.unwrap_or(4.0);
            if row::num(ui, "shrinkToPt", egui::DragValue::new(&mut pt).range(1.0..=20.0).speed(0.5)).changed() {
                s.shrink_to_pt = Some(pt);
            }
            for (key, field, default) in [("shrinkToWarningBefore", &mut s.shrink_to_before, super::SHRINK_TO_BEFORE), ("shrinkToWarningAfter", &mut s.shrink_to_after, super::SHRINK_TO_AFTER)] {
                let mut t = field.clone().unwrap_or_else(|| default.to_string());
                if row::text(ui, key, &mut t, "") {
                    *field = Some(t);
                }
            }
            row::chk(ui, "shrinkRestoresOmissionsToNormal", &mut s.shrink_protects);
            row::below(ui, "shrinkCustomProtections", |ui| {
                let mut remove = None;
                for (k, (pat, is_regex)) in s.shrink_rules.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(pat).hint_text(if *is_regex { "regex source" } else { "literal string" }).desired_width(260.0));
                        ui.checkbox(is_regex, "regex");
                        if *is_regex && !pat.is_empty() && !cardmirror_core::shrink::rule_is_valid(pat) {
                            ui.label(RichText::new("not a valid regex: skipped").small().color(egui::Color32::from_rgb(0xC0, 0x40, 0x30)));
                        }
                        if ui.small_button("Remove").clicked() {
                            remove = Some(k);
                        }
                    });
                }
                if let Some(k) = remove {
                    s.shrink_rules.remove(k);
                }
                if ui.button("+ Add protection").clicked() {
                    s.shrink_rules.push((String::new(), false));
                }
            });
            row::chk_not(ui, "clearFormattingOnNamedStyleToggleOff", &mut s.f9_keeps_formatting);
            row::chk(ui, "clearRemovesHighlighting", &mut s.strip_highlight_on_clear);
        }
        if show("Create Reference") {
            head(ui, "Create Reference");
            use cardmirror_core::cites::RefHighlight;
            let r = &mut self.settings.colors.reference;
            row::chk(ui, "createReferenceIncludeHeading", &mut r.include_heading);
            let on = r.include_heading;
            ui.add_enabled_ui(on, |ui| {
                let delims: Vec<(String, String)> = ["[", "[[", "<", "<<", "{", "{{"].iter().map(|o| {
                    let close: String = o.chars().rev().map(|c| match c { '[' => ']', '<' => '>', _ => '}' }).collect();
                    (o.to_string(), format!("{o}FOR REFERENCE{close}"))
                }).collect();
                let delims: Vec<(String, &str)> = delims.iter().map(|(k, l)| (k.clone(), l.as_str())).collect();
                row::select_below(ui, "createReferenceDelimiter", &mut r.delimiter, &delims);
                row::chk(ui, "createReferenceIncludeCite", &mut r.include_cite);
                row::text(ui, "createReferenceCustomHeading", &mut r.custom_heading, "FOR REFERENCE");
                row::chk(ui, "createReferenceHeadingBold", &mut r.heading_bold);
                row::chk(ui, "createReferenceHeadingItalic", &mut r.heading_italic);
                row::chk(ui, "createReferenceHeadingEmphasized", &mut r.heading_emphasized);
                let emph = r.heading_emphasized;
                ui.add_enabled_ui(!emph, |ui| row::chk(ui, "createReferenceHeadingUnderlined", &mut r.heading_underlined));
            });
            row::chk(ui, "createReferenceShrinks", &mut r.shrink);
            let sh = r.shrink;
            ui.add_enabled_ui(sh, |ui| row::num(ui, "createReferenceShrinkPt", egui::DragValue::new(&mut r.shrink_pt).range(1.0..=10.0).speed(0.5)));
            row::select_below(ui, "createReferenceHighlightMode", &mut r.highlight, &[(RefHighlight::Shading, "Grey background (default)"), (RefHighlight::Convert, "Background of the same color"), (RefHighlight::Keep, "Kept as highlights"), (RefHighlight::Remove, "Removed")]);
            row::chk(ui, "forReferenceUseGray50", &mut r.gray50);
        }
        if show("Highlighting") {
            head(ui, "Highlighting");
            row::chk(ui, "highlightUnderlinedOnly", &mut self.settings.highlight_underlined_only);
        }
        let hl: Vec<(String, String)> = cardmirror_core::colors::HIGHLIGHT_COLORS.iter().map(|(n, _, l)| (n.to_string(), l.to_string())).collect();
        let hl: Vec<(String, &str)> = hl.iter().map(|(k, l)| (k.clone(), l.as_str())).collect();
        let mut sh: Vec<(String, String)> = cardmirror_core::colors::shading_colors().iter().map(|(rgb, l)| (rgb.to_string(), l.to_string())).collect();
        sh.push(("D2D2D2".into(), "Protected Grey".into()));
        let sh: Vec<(String, &str)> = sh.iter().map(|(k, l)| (k.clone(), l.as_str())).collect();
        if show("Standardize exceptions") {
            head(ui, "Standardize exceptions");
            let c = &mut self.settings.colors;
            row::select_below(ui, "standardizeHighlightException", &mut c.highlight_exception, &hl);
            row::select_below(ui, "standardizeShadingException", &mut c.shading_exception, &sh);
        }
        if show("Default colors") {
            head(ui, "Default colors");
            let c = &mut self.settings.colors;
            row::select_below(ui, "defaultHighlightColor", &mut c.default_highlight, &hl);
            row::select_below(ui, "defaultShadingColor", &mut c.default_shading, &sh);
        }
        if show("Acronym marking") {
            head(ui, "Acronym marking");
            row::below(ui, "acronymPatterns", |ui| self.acronym_settings(ui));
        }
        if show("Insert surfaces") {
            head(ui, "Insert surfaces");
            row::chk(ui, "showDropzonePill", &mut self.settings.show_dropzone);
            row::chk(ui, "insertHeadingsAfterSection", &mut self.settings.prefs.insert_after_section);
            row::chk(ui, "showQuickCardButtons", &mut self.settings.prefs.quick_card_buttons);
        }
        if show("Translation") {
            head(ui, "Translation");
            row::below(ui, "translationProvider", |ui| self.translate_settings_ui(ui));
            row::chk_not(ui, "prependTranslationMarker", &mut self.settings.ai.tr_no_marker);
        }
        if show("Cards from Logos") {
            head(ui, "Cards from Logos");
            let pr = &mut self.settings.prefs;
            row::select(ui, "logosImportCondense", &mut pr.logos_condense, &[("none".to_string(), "Off"), ("condenseDefault".to_string(), "Condense"), ("condenseNoIntegrity".to_string(), "Condense (no paragraph integrity)"), ("condenseNoIntegrityWithPilcrows".to_string(), "Condense with pilcrows"), ("condenseWithWarning".to_string(), "Condense with warning")]);
            row::select(ui, "logosImportShrink", &mut pr.logos_shrink, &[("none".to_string(), "Off"), ("shrink".to_string(), "Shrink Card Text"), ("smartShrink".to_string(), "Smart Shrink")]);
            row::select(ui, "logosImportHighlight", &mut pr.logos_highlight, &[("".to_string(), "Use default"), ("yellow".to_string(), "Yellow"), ("cyan".to_string(), "Cyan"), ("green".to_string(), "Green"), ("magenta".to_string(), "Magenta"), ("lightGray".to_string(), "Light gray")]);
        }
    }

    fn settings_flow(&mut self, ui: &mut egui::Ui, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str)) {
        let f = &mut self.settings.flow;
        if show("New flows") {
            head(ui, "New flows");
            row::block(ui, "flowDefaultLayout", |ui| {
                ui.selectable_value(&mut f.stock_issues, false, "Advantages");
                ui.selectable_value(&mut f.stock_issues, true, "Stock issues");
            });
        }
        if show("Other debate formats") {
            head(ui, "Other debate formats");
            row::radio(ui, "flowFormat", &mut f.format, &[("policy".to_string(), "Policy"), ("pf".to_string(), "Public Forum"), ("custom".to_string(), "Custom")]);
            let custom = f.format == "custom";
            ui.add_enabled_ui(custom, |ui| row::text(ui, "flowCustomColumns", &mut f.custom_columns, ""));
        }
        if show("Look") {
            head(ui, "Look");
            row::color(ui, "flowAffColor", &mut f.aff);
            row::color(ui, "flowNegColor", &mut f.neg);
            row::num(ui, "flowFontSize", egui::DragValue::new(&mut f.font_size).range(10..=20));
            row::num(ui, "flowRowHeight", egui::DragValue::new(&mut f.row_height).range(20..=64));
            row::block(ui, "flowTypeface", |ui| {
                ui.selectable_value(&mut f.mono, false, "Sans");
                ui.selectable_value(&mut f.mono, true, "Mono");
            });
            row::chk(ui, "flowRowNumbers", &mut f.row_numbers);
        }
        if show("Sending cards") {
            head(ui, "Sending cards");
            row::chk(ui, "flowSendSectionTitles", &mut f.section_titles);
        }
        if show("Flow files") {
            head(ui, "Files");
            row::chk(ui, "flowAutosave", &mut f.autosave);
        }
    }

    fn settings_comments_ai(&mut self, ui: &mut egui::Ui) {
        use cardmirror_core::llm::{DEFAULT_GEMINI_MODEL, DEFAULT_MODEL, MIN_MAX_TOKENS};
        let s = &mut self.settings;
        row::text(ui, "commentAuthor", &mut s.user_name, "");
        row::text(ui, "commentAuthorInitials", &mut s.user_initials, "");
        let a = &mut s.ai;
        row::chk(ui, "aiFeaturesEnabled", &mut a.enabled);
        let on = a.enabled;
        let mut customize = false;
        ui.add_enabled_ui(on, |ui| {
            if a.provider.is_empty() {
                a.provider = "anthropic".into();
            }
            row::radio(ui, "aiProvider", &mut a.provider, &[("anthropic".to_string(), "Anthropic (api.anthropic.com)"), ("openrouter".to_string(), "OpenRouter (openrouter.ai, OpenAI-compatible)"), ("gemini".to_string(), "Google Gemini (generativelanguage.googleapis.com)")]);
            let p = a.provider.clone();
            ui.add_enabled_ui(p == "anthropic", |ui| {
                row::secret(ui, "anthropicApiKey", &mut a.anthropic_key);
                row::text(ui, "aiModelOverride", &mut a.model_override, DEFAULT_MODEL);
            });
            ui.add_enabled_ui(p == "openrouter", |ui| {
                row::secret(ui, "openrouterApiKey", &mut a.openrouter_key);
                row::text(ui, "openrouterModel", &mut a.openrouter_model, "anthropic/claude-sonnet-4.6");
            });
            ui.add_enabled_ui(p == "gemini", |ui| {
                row::secret(ui, "geminiApiKey", &mut a.gemini_key);
                row::text(ui, "geminiModel", &mut a.gemini_model, DEFAULT_GEMINI_MODEL);
            });
            let mut n = a.max_tokens.max(MIN_MAX_TOKENS);
            if row::num(ui, "aiMaxTokens", egui::DragValue::new(&mut n).range(MIN_MAX_TOKENS..=64000).speed(256.0)).changed() {
                a.max_tokens = n;
            }
            if crate::citemodel::supported() {
                row::chk(ui, "aiLocalCites", &mut a.local_cites);
                let job = &mut self.ai.cite_download;
                row::below(ui, "aiLocalCiteModel", |ui| {
                    ui.horizontal(|ui| {
                        let now = job.as_ref().map(|j| j.lock().unwrap().clone());
                        match now {
                            Some(p) if p.done.is_none() => {
                                let what = if p.verifying { "Checking the download\u{2026}".to_string() } else if p.total_mb == 0 { "Starting\u{2026}".into() } else { format!("Downloading the {}: {} of {} MB", p.part, p.got_mb, p.total_mb) };
                                ui.label(what);
                                ui.add(egui::ProgressBar::new(p.got_mb as f32 / p.total_mb.max(1) as f32).desired_width(180.0));
                                if p.update.is_some() {
                                    ui.label("The model you have keeps working meanwhile.");
                                }
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                            }
                            p if crate::citemodel::ready() => {
                                if crate::citemodel::update_offered() {
                                    if ui.button(format!("Download update (about {} MB)", crate::citemodel::pending_mb())).on_hover_text("A newer local cite model is available. The one you have keeps working until you download it.").clicked() {
                                        *job = Some(crate::citemodel::download(ui.ctx()));
                                    }
                                    if let Some(Err(e)) = p.and_then(|p| p.done) {
                                        ui.label(e);
                                    }
                                } else {
                                    ui.label("Downloaded.");
                                }
                                if ui.button("Delete").on_hover_text("Give the disk space back").clicked() {
                                    crate::citemodel::delete();
                                    *job = None;
                                }
                            }
                            p => {
                                if ui.button(format!("Download ({:.1} GB)", crate::citemodel::pending_mb() as f32 / 1000.0)).clicked() {
                                    *job = Some(crate::citemodel::download(ui.ctx()));
                                }
                                if let Some(Err(e)) = p.and_then(|p| p.done) {
                                    ui.label(e);
                                }
                            }
                        }
                    });
                });
            }
            row::chk(ui, "clodEnabled", &mut a.clod_enabled);
            let clod = a.clod_enabled;
            ui.add_enabled_ui(clod, |ui| {
                row::row(ui, "clodActivitiesByTime", |ui| customize = ui.button("Customize\u{2026}").clicked());
            });
            row::below(ui, "aiCitePrompt", |ui| {
                let mut names: Vec<(Option<usize>, String)> = vec![(None, "Built-in default".to_string())];
                names.extend(a.cite_presets.iter().enumerate().map(|(i, p)| (Some(i), p.0.clone())));
                let names: Vec<(Option<usize>, &str)> = names.iter().map(|(k, l)| (*k, l.as_str())).collect();
                ui.horizontal(|ui| {
                    row::combo(ui, "cite-preset", &mut a.cite_active, &names);
                    if a.cite_presets.len() < cardmirror_core::aicite::MAX_CITE_PROMPT_PRESETS && ui.button("New preset").clicked() {
                        let n = a.cite_presets.len() + 1;
                        a.cite_presets.push((format!("Preset {n}"), a.cite_prompt.clone()));
                        a.cite_active = Some(n - 1);
                    }
                    if let Some(i) = a.cite_active {
                        if ui.button("Delete").clicked() {
                            a.cite_presets.remove(i);
                            a.cite_active = None;
                        }
                    }
                });
                match a.cite_active {
                    Some(i) if i < a.cite_presets.len() => {
                        let (name, text) = &mut a.cite_presets[i];
                        ui.add(egui::TextEdit::singleline(name).hint_text("name").desired_width(240.0));
                        ui.add(egui::TextEdit::multiline(text).desired_rows(3).desired_width(f32::INFINITY));
                    }
                    _ => {
                        ui.add(egui::TextEdit::multiline(&mut a.cite_prompt).hint_text("Empty uses the built-in prompt.").desired_rows(3).desired_width(f32::INFINITY));
                    }
                }
            });
        });
        if customize {
            self.open_clod_customize();
        }
        // The card cutter.
        let s = &mut self.settings;
        {
            let secs = &mut s.prefs.cut_read_secs;
            row::below(ui, "cardCutterReadTimeSec", |ui| {
                ui.horizontal(|ui| {
                    for (v, l) in [(0u32, "Efficient"), (15, "15 s"), (30, "30 s"), (45, "45 s"), (60, "60 s"), (90, "90 s")] {
                        ui.selectable_value(secs, v, l);
                    }
                });
            });
        }
        row::below(ui, "cardCutterEnginePath", |ui| {
            ui.horizontal(|ui| {
                chrome::settings_text(ui, &mut s.card_cutter_engine_path, "cardcutter.global.js", false);
                if ui.button("Choose\u{2026}").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("Select card-cutter engine file").add_filter("JavaScript", &["js"]).pick_file() {
                        s.card_cutter_engine_path = p.display().to_string();
                    }
                }
            });
        });
        row::chk_not(ui, "cardCutterEnabled", &mut s.card_cutter_enabled);
        if s.card_cutter_enabled {
            chrome::setting_row(ui, "Card cutter: Anthropic API key", Some("The key the card cutter uses."), |ui| chrome::settings_text(ui, &mut s.anthropic_api_key, "", true));
            chrome::setting_row(ui, "Card cutter: model", None, |ui| chrome::settings_text(ui, &mut s.ai_model, "claude-sonnet-4-6", false));
            chrome::setting_block(ui, "Card cutter: emphasis", None, |ui| {
                for (k, l) in [("voice", "Voice"), ("independent", "Independent"), ("minimal", "Minimal")] {
                    ui.selectable_value(&mut s.card_cutter_emphasis, k.to_string(), l);
                }
            });
        }
    }

    fn settings_accessibility(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, show: &dyn Fn(&str) -> bool, head: &dyn Fn(&mut egui::Ui, &'static str), refont: &mut bool) {
        let _ = refont;
        if show("Accessibility") {
            chrome::setting_section(ui, "Accessibility");
            let d = &mut self.settings.display;
            let mut pct = (d.zoom * 100.0).round() as u32;
            row::below(ui, "defaultZoomPct", |ui| {
                if ui.add_sized([165.0, 24.0], egui::DragValue::new(&mut pct).range(50..=300).suffix("%")).changed() {
                    d.zoom = pct as f32 / 100.0;
                }
            });
            // Native-only: the whole window's scale.
            let mut chrome_pct = self.settings.chrome_scale_pct;
            if chrome::setting_number(ui, "Chrome scale", Some("Scales the whole window, the interface and the document together. Stacks with zoom: if the document looks too big, lower the zoom to compensate."), egui::DragValue::new(&mut chrome_pct).range(50..=300).speed(10.0).suffix("%")).changed() {
                self.settings.chrome_scale_pct = chrome_pct;
            }
        }
        if show("Text alignment") {
            head(ui, "Text alignment");
            let al = &mut self.settings.display.align;
            row::below(ui, "styleAlignments", |ui| {
                egui::Grid::new("style-align").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                    for (label, v) in [("Tags", &mut al.tag), ("Paragraphs", &mut al.paragraph), ("Card bodies", &mut al.card_body), ("Analytic bodies", &mut al.analytic_body), ("Analytics", &mut al.analytic), ("Undertags", &mut al.undertag), ("Cite paragraphs", &mut al.cite_paragraph)] {
                        ui.label(label);
                        ui.horizontal(|ui| row::align_pick(ui, v));
                        ui.end_row();
                    }
                });
            });
        }
        if show("Text width") {
            head(ui, "Text width");
            let d = &mut self.settings.display;
            row::below(ui, "maxTextWidthPx", |ui| {
                ui.horizontal(|ui| {
                    let mut on = d.max_text_px > 0;
                    let key = ui.id().with("last-cap");
                    if ui.checkbox(&mut on, "Limit to").changed() {
                        let last = ui.data(|m| m.get_temp::<u32>(key)).unwrap_or(900);
                        d.max_text_px = if on { last } else { 0 };
                    }
                    let mut px = if on { d.max_text_px } else { ui.data(|m| m.get_temp::<u32>(key)).unwrap_or(900) };
                    if ui.add_enabled(on, egui::DragValue::new(&mut px).range(400..=3000).suffix(" px")).changed() {
                        d.max_text_px = px;
                    }
                    if on {
                        ui.data_mut(|m| m.insert_temp(key, px));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Column position");
                    ui.add_enabled_ui(d.max_text_px > 0, |ui| {
                        chrome::segmented(ui, |ui| {
                            for (v, l) in [("left", "Left"), ("center", "Center"), ("right", "Right")] {
                                ui.selectable_value(&mut d.text_align, v.to_string(), l);
                            }
                        });
                    });
                });
            });
        }
        if show("Accessibility") {
            chrome::setting_resume(ui, "Accessibility");
            self.accessibility_rows(ui, refont);
        }
        if show("Selecting without dragging") {
            head(ui, "Selecting without dragging");
            self.mode_rows(ui);
        }
        if show("Voice control (experimental)") {
            head(ui, "Voice control (experimental)");
            if let Some(m) = crate::voice::settings_ui(ui, &mut self.settings.voice, &mut self.voice, ctx) {
                self.status = Some((m, ctx.input(|i| i.time) + 6.0));
            }
        }
    }

    /// Settings → General → Back up settings → Export settings…: everything
    /// but the API keys and the MyMemory email, as JSON.
    fn export_settings_file(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new().set_title("Export settings").set_file_name("cardmirror-settings.json").add_filter("JSON", &["json"]).save_file() else { return };
        // A copy through JSON (Settings isn't Clone).
        let Ok(mut s) = serde_json::to_string(&self.settings).and_then(|j| serde_json::from_str::<super::Settings>(&j)) else { return };
        s.anthropic_api_key.clear();
        s.ai.anthropic_key.clear();
        s.ai.openrouter_key.clear();
        s.ai.gemini_key.clear();
        s.ai.google_key.clear();
        s.ai.my_memory_email.clear();
        s.plugin_community = false;
        let msg = match serde_json::to_string_pretty(&s).map_err(|e| e.to_string()).and_then(|j| std::fs::write(&path, j).map_err(|e| e.to_string())) {
            Ok(()) => "Settings exported".to_string(),
            Err(e) => format!("Couldn't export settings: {e}"),
        };
        self.status = Some((msg, ctx.input(|i| i.time) + 6.0));
    }

    /// Import settings…: replace the settings with a file's, keeping this
    /// machine's API keys and MyMemory email.
    fn import_settings_file(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new().set_title("Import settings").add_filter("JSON", &["json"]).pick_file() else { return };
        let msg = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|j| read_settings_file(&j)) {
            Ok(mut s) => {
                let old = &self.settings;
                s.anthropic_api_key = old.anthropic_api_key.clone();
                s.ai.anthropic_key = old.ai.anthropic_key.clone();
                s.ai.openrouter_key = old.ai.openrouter_key.clone();
                s.ai.gemini_key = old.ai.gemini_key.clone();
                s.ai.google_key = old.ai.google_key.clone();
                s.ai.my_memory_email = old.ai.my_memory_email.clone();
                s.recent = old.recent.clone();
                // A shared settings file must not open the plugin installer up.
                s.plugin_community = old.plugin_community;
                self.settings = s;
                self.settings_replaced(ctx);
                "Settings imported".to_string()
            }
            Err(e) => format!("Couldn't import settings: {e}"),
        };
        self.status = Some((msg, ctx.input(|i| i.time) + 6.0));
    }

    /// Settings → Accessibility (the desktop's list, in its order).
    fn accessibility_rows(&mut self, ui: &mut egui::Ui, refont: &mut bool) {
        let d = &mut self.settings.display;
        row::chk(ui, "colorVisionFriendly", &mut d.color_vision);
        row::chk(ui, "annotationShapes", &mut d.annotation_shapes);
        row::chk(ui, "navAnalyticItalics", &mut self.settings.prefs.nav_analytic_italics);
        row::chk(ui, "unboldCites", &mut self.settings.display.unbold_cites);
        let pr = &mut self.settings.prefs;
        row::segments(ui, "reduceMotion", &mut pr.reduce_motion, &[("auto".to_string(), "System"), ("on".to_string(), "On"), ("off".to_string(), "Off")]);
        row::chk(ui, "readerReduceMotion", &mut pr.reader_reduce_motion);
        row::chk(ui, "disableCursorBlink", &mut pr.steady_caret);
        row::chk(ui, "accessibilityTreeEnabled", &mut pr.screen_reader);
        let d = &mut self.settings.display;
        row::chk(ui, "overrideHighlightColor", &mut d.override_highlight);
        let on = d.override_highlight;
        ui.add_enabled_ui(on, |ui| {
            row::below(ui, "overrideHighlightSlots", |ui| row::color_slots(ui, &mut d.highlight_slots, "#ffff00"));
        });
        row::chk(ui, "overrideShadingColor", &mut d.override_shading);
        let on = d.override_shading;
        ui.add_enabled_ui(on, |ui| {
            row::below(ui, "overrideShadingSlots", |ui| row::color_slots(ui, &mut d.shading_slots, "#d2d2d2"));
        });
        row::chk(ui, "showCursorColorNames", &mut self.settings.prefs.cursor_color_names);
        let ov = &mut self.settings.prefs.color_overrides;
        row::below(ui, "customColorOverrides", |ui| {
            egui::Grid::new("color-overrides").num_columns(3).spacing([18.0, 6.0]).show(ui, |ui| {
                for (key, label, dflt) in crate::chrome::OVERRIDABLE {
                    ui.label(*label);
                    let mut c = ov.get(*key).cloned().unwrap_or_else(|| dflt.to_string());
                    if row::color_cell(ui, &mut c) {
                        ov.insert(key.to_string(), c);
                    }
                    if ov.contains_key(*key) {
                        if ui.small_button("Reset").clicked() {
                            ov.remove(*key);
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        });
        let pr = &mut self.settings.prefs;
        row::below(ui, "uiFont", |ui| {
            if row::font_picker(ui, "uiFont", &mut pr.ui_font, Some("System default")) {
                *refont = true;
            }
        });
    }
}

impl App {
    /// A button that takes the next key pressed.
    fn mode_key(&mut self, ui: &mut egui::Ui, k: usize, empty: &str) {
        let p = &self.settings.prefs.modes;
        let now = match k {
            4 => &p.chunk_key,
            5 => &p.drag_key,
            _ => &p.custom[k],
        };
        let listening = self.key_capture == Some(super::KeyTarget::Mode(k));
        let label = if listening { "Press a key\u{2026}".to_string() } else if now.is_empty() { empty.to_string() } else { crate::keymap::display(now) };
        if ui.button(label).on_hover_text("Click, then press a key. Backspace clears it, Esc keeps it.").clicked() {
            self.key_capture = (!listening).then_some(super::KeyTarget::Mode(k));
        }
    }

    /// Settings \u{2192} Accessibility \u{2192} Selecting without dragging.
    fn mode_rows(&mut self, ui: &mut egui::Ui) {
        use super::modes::{slots, HOME_ROW};
        let s = |v: &str| v.to_string();
        const NAMES: [&str; 4] = ["Precision", "Underline", "Emphasis", "Highlight"];
        let mut preset = self.settings.prefs.modes.preset.clone();
        row::segments_and(ui, "hoverSelectPreset", &mut preset, &[(s("homerow"), "Home row"), (s("frow"), "F row"), (s("custom"), "Custom")], |ui, preset| {
            ui.horizontal_wrapped(|ui| match preset.as_str() {
                "custom" => {
                    for (k, n) in NAMES.iter().enumerate() {
                        ui.label(*n);
                        self.mode_key(ui, k, "Not set");
                        ui.add_space(8.0);
                    }
                }
                "frow" => {
                    ui.label("First key");
                    let opts: Vec<(u8, String)> = (2..=9).map(|n| (n, format!("F{n}"))).collect();
                    let opts: Vec<(u8, &str)> = opts.iter().map(|o| (o.0, o.1.as_str())).collect();
                    row::combo(ui, "hover-frow", &mut self.settings.prefs.modes.frow_start, &opts);
                }
                _ => {
                    ui.label("First key");
                    let opts: Vec<(String, &str)> = HOME_ROW[..7].iter().map(|k| (k.0.to_lowercase(), k.0)).collect();
                    row::combo(ui, "hover-home", &mut self.settings.prefs.modes.home_start, &opts);
                }
            });
            let t = chrome::tokens_ui(ui);
            ui.horizontal_wrapped(|ui| {
                let hs = slots(&self.settings.prefs.modes);
                for (h, n) in hs.iter().zip(NAMES) {
                    egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(4).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| ui.label(egui::RichText::new(&h.label).strong().size(12.0)));
                    ui.label(egui::RichText::new(n).color(t.text_secondary).size(12.5));
                    ui.add_space(6.0);
                }
                if hs.iter().any(|h| h.printing) {
                    ui.label(egui::RichText::new("Typing is off while hover select is on.").color(t.text_muted).size(12.5));
                }
            });
        });
        self.settings.prefs.modes.preset = preset;
        let p = &mut self.settings.prefs.modes;
        row::chk(ui, "hoverSelectArmOnOpen", &mut p.arm_on_open);
        row::chk(ui, "hoverSelectKeyDisplay", &mut p.key_display);
        row::segments(ui, "hoverSelectWheel", &mut p.wheel, &[(s("auto"), "Auto"), (s("on"), "On"), (s("off"), "Off")]);
        row::num(ui, "hoverSelectWheelStep", egui::DragValue::new(&mut p.wheel_step).range(40.0..=200.0).speed(1.0).fixed_decimals(0).suffix(" px"));
        row::num(ui, "hoverSelectStackSeconds", egui::DragValue::new(&mut p.stack_seconds).range(0.0..=3.0).speed(0.02).fixed_decimals(1).suffix(" s"));
        row::row(ui, "hoverSelectChunkKey", |ui| self.mode_key(ui, 4, "None"));
        let p = &mut self.settings.prefs.modes;
        row::chk(ui, "hoverSelectNudge", &mut p.nudge);
        row::chk(ui, "hoverSelectStickyEnds", &mut p.sticky_ends);
        row::segments(ui, "hoverSelectGrip", &mut p.grip, &[(s("off"), "Off"), (s("light"), "Light"), (s("firm"), "Firm")]);
        row::chk(ui, "hoverSelectDwell", &mut p.dwell);
        row::num(ui, "hoverSelectDwellSeconds", egui::DragValue::new(&mut p.dwell_seconds).range(0.3..=2.0).speed(0.01).fixed_decimals(1).suffix(" s"));
        row::row(ui, "dragPrecisionKey", |ui| self.mode_key(ui, 5, "None"));
        let p = &mut self.settings.prefs.modes;
        row::chk(ui, "precisionKeyLatches", &mut p.latches);
        row::segments(ui, "hatModeOrder", &mut p.hat_order, &[(s("homerow"), "Home row first"), (s("alphabetical"), "Alphabetical")]);
        row::chk(ui, "hatModeAutoAdvance", &mut p.hat_advance);
        row::chk(ui, "hatModeSentenceTrim", &mut p.hat_trim);
        row::segments(ui, "hatModeWheel", &mut p.hat_wheel, &[(s("window"), "Moves the labels"), (s("scroll"), "Scrolls the page")]);
        row::chk(ui, "dragFreeTally", &mut p.tally);
    }
}

/// An exported settings file. Unknown and missing keys are fine (another
/// version's export), so a file with none of this app's settings would read
/// as all defaults: it is refused instead, with its own message when it is
/// the Electron app's export (`{"version":1,"settings":{…}}`). That app
/// knows ours by its top-level "display" and "prefs", so keep those names.
fn read_settings_file(json: &str) -> Result<super::Settings, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let known = serde_json::to_value(super::Settings::default()).map_err(|e| e.to_string())?;
    let has_ours = v.as_object().is_some_and(|o| o.keys().any(|k| known.get(k).is_some()));
    if !has_ours {
        return Err(if v.get("settings").is_some_and(serde_json::Value::is_object) {
            "this file is from the Electron app, whose settings CardMirror Native can\u{2019}t read. Nothing was changed.".into()
        } else {
            "this isn\u{2019}t a CardMirror Native settings file. Nothing was changed.".into()
        });
    }
    serde_json::from_value::<super::Settings>(v).map(super::Settings::carry_over).map_err(|e| e.to_string())
}

#[cfg(test)]
mod import_tests {
    use super::read_settings_file;

    #[test]
    fn only_this_apps_settings_files_are_read() {
        let mut s = super::super::Settings::default();
        s.user_name = "Sam".into();
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains("\"display\":{") && j.contains("\"prefs\":{"), "the Electron app knows an export by these");
        assert_eq!(read_settings_file(&j).ok().unwrap().user_name, "Sam");
        let err = |j: &str| read_settings_file(j).err().unwrap();
        assert!(err(r#"{"version":1,"settings":{"theme":"dark","navLongHeadings":"wrap"}}"#).contains("Electron app"));
        for j in ["{}", "[]", "3", r#"{"name":"x","dependencies":{}}"#] {
            assert!(err(j).contains("isn\u{2019}t a CardMirror Native"), "{j}");
        }
        assert!(read_settings_file("{oops").is_err());
    }
}
