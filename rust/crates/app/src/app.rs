//! Application shell: tabs, ribbon, outline, find bar, status bar, file
//! dialogs, settings.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cardmirror_core::{export_docx, import_docx, parse_native, serialize_native, Doc, Evidence, ExportOptions, Kind};
use eframe::egui::{self, Color32, Id, Key, KeyboardShortcut, Modifiers, RichText};
use serde::{Deserialize, Serialize};

use crate::display::Display;
use crate::editor::{Editor, RichClipboard};
use crate::fonts;
use windows::window_menu_items;

mod sharing;
mod aiui;
mod aipanels;
mod translate;
mod askai;
mod voiceclean;
mod imageai;
mod clodui;
mod findbar;
mod flowdock;
mod pills;
mod prompts;
mod quickcards;
mod inbox;
mod timershare;
mod settings_page;
mod external;
mod electron_settings;
mod switching;
mod carry;
mod accountui;
mod home;
mod linked;
mod rename;
mod docdrag;
mod downfile;
mod notices;
mod sectiondrag;
mod quit;
mod windows;
mod roundui;
mod modes;
mod modebar;
mod hatmode;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Docx,
    Cmir,
}

impl Format {
    fn of(path: &Path) -> Format {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("cmir") => Format::Cmir,
            _ => Format::Docx,
        }
    }
}

pub struct Tab {
    pub editor: Editor,
    pub path: Option<PathBuf>,
    pub format: Format,
    pub title: String,
    /// Stable id (indices shift when tabs close).
    pub uid: u64,
    pub autosave: bool,
    /// The reading speed (lay or flow) last remembered for its file.
    lay_noted: bool,
    seen_changes: u64,
    last_change: f64,
    saving: bool,
    recovery_changes: u64,
    /// Co-editing session this document is in.
    pub collab: Option<crate::collab::Handle>,
    collab_last_send: f64,
    /// The file as this app last read or wrote it, and what has happened to it since.
    pub disk_base: Option<crate::disk::Baseline>,
    pub disk: crate::disk::State,
    last_poll: f64,
    /// What the flashcard highlights were resolved against.
    learn_key: Option<(u64, u64, Option<String>)>,
    /// The group of windows showing this same document (New Window), what the
    /// group last agreed on, and whether this view leaves saving to another.
    link: Option<u64>,
    link_seen: linked::LinkSeen,
    follower: bool,
    /// Regions AI calls are holding in this document.
    leases: aiui::Leases,
}

impl Tab {
    fn new(editor: Editor, path: Option<PathBuf>, format: Format, title: String, uid: u64, autosave: bool) -> Self {
        Tab { editor, path, format, title, uid, autosave, lay_noted: false, seen_changes: 0, last_change: 0.0, saving: false, recovery_changes: 0, collab: None, collab_last_send: 0.0, disk_base: None, disk: Default::default(), last_poll: 0.0, learn_key: None, link: None, link_seen: (0, false, None), follower: false, leases: Default::default() }
    }
}

impl Tab {
    fn label(&self) -> String {
        format!("{}{}", self.title, if self.editor.dirty { " •" } else { "" })
    }
}

/// The desktop's settings ported in 0.4.0, kept together (each field's key
/// in the Electron app's `settings.ts` is in its comment).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// `externalInsertPolicy`: "ask", "open" or "off".
    pub external_insert: String,
    /// `externalAppConsents`: what was answered for each app.
    pub external_apps: Vec<external::Consent>,
    /// `newSpeechDocInSpeechSlot`, `autoMarkSpeechSlotDoc`, `swapOnPaneDrop`.
    pub new_speech_in_slot: bool,
    pub auto_mark_speech: bool,
    pub swap_on_drop: bool,
    /// `dragInteractions`, `navFollowCursor`.
    pub drag_rearrange: bool,
    pub nav_follow_cursor: bool,
    /// `jumpToDocTopOnReadModeToggle`, `repeatWithModY`, `dragSelectsWholeWords`.
    pub read_mode_jump_top: bool,
    pub repeat_with_redo: bool,
    pub drag_whole_words: bool,
    /// `findRememberLastQuery`, `findCategoryOrder`.
    pub find_remember: bool,
    pub find_order: Vec<String>,
    /// `findLastQuery`, `findResultsExpanded`.
    pub find_last: String,
    pub find_results: bool,
    /// `showOnboardingStarter`, `defaultSaveFormat`, `defaultTextStyle`.
    pub onboarding_starter: bool,
    pub default_format: String,
    pub default_text_style: String,
    /// `exportSaveUndo`, `pinAutoEnabled`.
    pub export_save_undo: bool,
    pub pin_auto: bool,
    /// `iconSet`, `showExtraFormattingButtons`, `ribbonTooltipMode`.
    pub icon_set: String,
    pub extra_formatting: bool,
    pub tooltip_mode: String,
    /// `showCharacterStyles`, `formattingPanelMode`, `formattingPanelPreview`.
    pub character_styles: bool,
    pub panel_mode: String,
    pub panel_preview: bool,
    /// `formatNavPaneByType`, `navFontScalePct`, `navAnalyticItalics`, `showCitePreview`.
    pub nav_by_type: bool,
    pub nav_font_pct: u32,
    pub nav_analytic_italics: bool,
    pub cite_preview: bool,
    /// `flashcardDueDot`, `showNumberingButtons`, `timerCompact`, `showQuickCardButtons`.
    pub flashcard_dot: bool,
    pub numbering_buttons: bool,
    pub timer_compact: bool,
    pub quick_card_buttons: bool,
    /// `enterAfterPocket` … `enterAfterUndertag`: "normal" or a style.
    pub enter_after: [String; 6],
    /// `enterAlwaysAnalytic`, `condenseOnPaste`, `smartPasteConversion`, `pasteCursor`.
    pub enter_analytic: bool,
    pub condense_on_paste: bool,
    pub smart_paste: bool,
    pub paste_cursor: String,
    /// `insertHeadingsAfterSection`.
    pub insert_after_section: bool,
    /// `logosImportCondense`, `logosImportShrink`, `logosImportHighlight`.
    pub logos_condense: String,
    pub logos_shrink: String,
    pub logos_highlight: String,
    /// `cardCutterReadTimeSec`: 0 = Efficient.
    pub cut_read_secs: u32,
    /// `pairingPollSeconds`.
    pub poll_secs: u32,
    /// `reduceMotion` ("auto", "on", "off"), `readerReduceMotion`.
    pub reduce_motion: String,
    pub reader_reduce_motion: bool,
    /// Selecting without dragging: `hoverSelect…`, `hatMode…`,
    /// `dragPrecisionKey`, `precisionKeyLatches`, `dragFreeTally`.
    pub modes: modes::ModePrefs,
    /// `disableCursorBlink`, `accessibilityTreeEnabled`, `showCursorColorNames`.
    pub steady_caret: bool,
    pub screen_reader: bool,
    pub cursor_color_names: bool,
    /// `appTheme`: the frame's own colors.
    pub app_theme: cardmirror_core::app_theme::Theme,
    pub system_title_bar: bool,
    /// `customColorOverrides`: interface token name to "#rrggbb".
    pub color_overrides: std::collections::BTreeMap<String, String>,
    /// `uiFont`: empty = the system's.
    pub ui_font: Option<String>,
    /// `editorPickupChord`: the keys held to drag from the page.
    pub pickup_chord: String,
    /// `homeTips` (an audience), `homeTipsDismissed`, `hasSeenTipsOffer`.
    pub home_tips: String,
    pub home_tips_known: Vec<String>,
    pub seen_tips_offer: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        let n = || "normal".to_string();
        Prefs {
            external_insert: "ask".into(),
            external_apps: Vec::new(),
            new_speech_in_slot: false,
            auto_mark_speech: false,
            swap_on_drop: false,
            drag_rearrange: true,
            nav_follow_cursor: true,
            read_mode_jump_top: false,
            repeat_with_redo: false,
            drag_whole_words: true,
            find_remember: false,
            find_last: String::new(),
            find_results: false,
            find_order: ["heading", "tag", "analytic", "undertag", "cite", "other"].map(String::from).to_vec(),
            onboarding_starter: true,
            default_format: "docx".into(),
            default_text_style: "analytic".into(),
            export_save_undo: false,
            pin_auto: true,
            icon_set: "modern".into(),
            extra_formatting: true,
            tooltip_mode: "both".into(),
            character_styles: true,
            panel_mode: "labels".into(),
            panel_preview: true,
            nav_by_type: true,
            nav_font_pct: 100,
            nav_analytic_italics: false,
            cite_preview: true,
            flashcard_dot: true,
            numbering_buttons: true,
            timer_compact: false,
            quick_card_buttons: false,
            enter_after: [n(), n(), n(), n(), n(), n()],
            enter_analytic: false,
            condense_on_paste: false,
            smart_paste: true,
            paste_cursor: "after".into(),
            insert_after_section: false,
            logos_condense: "none".into(),
            logos_shrink: "shrink".into(),
            logos_highlight: String::new(),
            cut_read_secs: 0,
            poll_secs: 30,
            reduce_motion: "auto".into(),
            reader_reduce_motion: false,
            modes: Default::default(),
            steady_caret: false,
            screen_reader: false,
            cursor_color_names: false,
            color_overrides: Default::default(),
            app_theme: Default::default(),
            system_title_bar: false,
            ui_font: None,
            pickup_chord: cardmirror_core::pickup::DEFAULT.into(),
            home_tips: "cardmirror".into(),
            home_tips_known: Vec::new(),
            seen_tips_offer: false,
        }
    }
}

/// Settings persisted between runs.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub display: Display,
    /// The desktop settings ported in 0.4.0.
    pub prefs: Prefs,
    pub flow: flowdock::FlowSettings,
    pub recent: Vec<PathBuf>,
    pub outline_max_level: u8,
    /// Set once the desktop's defaults (outline depth 3) were applied to
    /// settings saved before they were adopted (missing = false = not yet).
    #[serde(default)]
    pub desktop_defaults: bool,
    /// Outline search: the one heading level searched (0 = all), whether to keep non-matching rows (the desktop hides them by default), and whether text under a heading counts.
    pub nav_search_level: u8,
    pub nav_search_show_all: bool,
    pub nav_search_content: bool,
    /// Long headings in the nav pane: 0 cut off at the end, 1 in the middle,
    /// 2 wrapped (`navLongHeadings`).
    pub nav_long: u8,
    /// Chrome Scale: whole-window UI scale in percent (50 to 300, step 10).
    pub chrome_scale_pct: u32,
    /// New Speech Document: filename template (empty = the default), save as .cmir, folder, and no pocket heading.
    pub speech_template: String,
    pub speech_cmir: bool,
    pub speech_folder: String,
    pub speech_no_pocket: bool,
    pub show_outline: bool,
    pub strip_highlight_on_clear: bool,
    pub export_font: String,
    /// Name and initials written on new comments.
    pub user_name: String,
    pub user_initials: String,
    pub hide_comments: bool,
    /// Autosave starts on for newly opened documents.
    pub autosave_default: bool,
    /// Files whose autosave was turned on or off by hand.
    pub autosave_paths: std::collections::BTreeMap<String, bool>,
    /// Files switched to lay (true) or flow reading speed by hand.
    pub lay_paths: std::collections::BTreeMap<String, bool>,
    /// Shrink leaves omission notes and integrity markers full size.
    pub shrink_protects: bool,
    /// Your own text Shrink leaves full size: (pattern, is a regex)
    /// (`shrinkCustomProtections`).
    pub shrink_rules: Vec<(String, bool)>,
    /// Card menu "Shrink to N pt": the size (None = 4) and the two warning
    /// lines (None = the defaults; empty = no line).
    pub shrink_to_pt: Option<f32>,
    pub shrink_to_before: Option<String>,
    pub shrink_to_after: Option<String>,
    /// F3 merges paragraphs (instead of only cleaning whitespace).
    pub integrity_off: bool,
    /// How a selection's merging condense treats headings, cites and
    /// undertags (`headingMode`).
    pub heading_mode: cardmirror_core::condense::HeadingMode,
    /// Start the Verbatim Flow connection at launch (`flowHostOnLaunch`).
    pub flow_host_on_launch: bool,
    /// Voice control: microphone, auto-sleep, dictation key and the
    /// learned spellings.
    pub voice: crate::voice::VoiceSettings,
    /// Plugins switched on (by id; `file:<path>` for a bundle loaded from a
    /// file) and bundles loaded from files.
    pub plugins_enabled: Vec<String>,
    pub plugin_files: Vec<PathBuf>,
    /// Plugins may be installed from any repository, not only the curated
    /// list. Only `--plugins=community-on` sets it (`pluginCommunityInstalls`).
    pub plugin_community: bool,
    /// Up to 10 ribbon buttons after the comment buttons, each running a
    /// command (`ribbonCustomButtons`).
    pub ribbon_custom: Vec<RibbonButton>,
    /// What 0.4.0 saved for them, (command id, label): only read, then moved
    /// into `ribbon_custom` by `carry_over`.
    #[serde(skip_serializing)]
    pub ribbon_buttons: Vec<(String, String)>,
    /// When F3 merges, it joins with spaces instead of pilcrows.
    pub no_pilcrows: bool,
    /// Condense with warning's marker brackets: "[" "[[" "<" "<<" "{" "{{",
    /// or "custom": the two whole lines after it.
    pub warning_delim: String,
    pub warning_pause: String,
    pub warning_resume: String,
    /// Typing aids.
    pub autocorrect: cardmirror_core::autocorrect::Config,
    #[serde(skip)]
    pub ac_new_from: String,
    #[serde(skip)]
    pub ac_new_to: String,
    /// Three-pane workspace (`multiDocWorkspace`).
    pub workspace: bool,
    /// Multi-doc layout with three documents: wide-scroll (two full panes and the edge of the third) instead of thirds.
    pub wide_layout: bool,
    /// Arrange Windows: the speech doc takes the left side (the desktop's
    /// default is the right) and its share of the width in percent (0 =
    /// never set: 50).
    pub arrange_speech_left: bool,
    pub arrange_speech_pct: u32,
    /// Updates: automatic checks are on unless this is set (the desktop's
    /// `checkForUpdatesOnLaunch`, on by default), and the time (epoch ms)
    /// until which they are paused (`updateChecksPausedUntil`).
    pub no_auto_update_check: bool,
    pub update_checks_paused_until: u64,
    /// "Remember my last workspace" is on unless this is set (the desktop's
    /// `lastWorkspaceEnabled`, on by default).
    pub no_last_workspace: bool,
    /// Collaboration relay (Settings → Collaboration).
    pub relay_url: String,
    pub relay_token: String,
    /// Card cutter (off by default, like the TS app).
    pub card_cutter_enabled: bool,
    pub card_cutter_engine_path: String,
    pub card_cutter_emphasis: String,
    pub anthropic_api_key: String,
    /// Settings → AI.
    pub ai: aiui::AiSettings,
    /// Empty = the TS app's default model.
    pub ai_model: String,
    /// Citation and color tools.
    pub colors: ColorSettings,
    /// Settings → Editing: automatic gap bridging off, and whitespace-only gaps.
    pub gap_bridge_off: bool,
    pub gap_whitespace_only: bool,
    /// Extract Undertag wraps the excerpt in quotes.
    pub undertag_quotes: bool,
    /// Editor spellcheck (off by default), checking names too (off: names skipped).
    pub spellcheck: bool,
    pub spell_check_names: bool,
    /// The personal dictionary.
    pub user_dictionary: Vec<String>,
    /// Read times and the speech / prep timer.
    pub reading: crate::reading::ReadingSettings,
    /// Send / Read / Marked / Starred copies.
    pub presets: PresetSettings,
    /// Show the dropzone pill (off by default, as in the desktop app).
    pub show_dropzone: bool,
    /// Clean's protected styles (`cleanProtectedStyles`).
    pub clean_protected_styles: Vec<String>,
    /// Keep version history (Settings → Files).
    pub history: crate::history::HistorySettings,
    /// Save As: folders saved into, and whether that list is open.
    pub save_locations: crate::save_as::SaveLocations,
    /// Settings → Files → "Show changes saved by someone else" turned OFF
    /// (stored negated so the default, on, needs no migration).
    pub no_auto_apply_disk: bool,
    /// Settings → Files → File search: folders, exclusions, formats.
    pub file_search: cardmirror_core::search::Scope,
    /// File results tie-break alphabetically instead of newest first.
    pub file_search_alphabetical: bool,
    /// Author search's attack words (None = the default list).
    pub author_attack_words: Option<String>,
    /// Search Everything's file results: folders listed first, then folders listed after them (the deepest match wins).
    pub file_search_highest: Vec<String>,
    pub file_search_preferred: Vec<String>,
    /// Files starred in Search Everything, listed first under `f`.
    #[serde(default)]
    pub file_search_pins: Vec<String>,
    /// Searching inside a file (Tab): which kinds are searched (None = block, tag) and how deep the outline opens (None = 3).
    pub file_search_object_types: Option<Vec<String>>,
    pub file_search_outline_depth: Option<u8>,
    /// Settings → Collaboration: card sharing on, the name on cards you
    /// send, and your recipients.
    pub pairing_enabled: bool,
    pub pairing_name: String,
    pub contacts: Vec<crate::pairing::Contact>,
    /// Named sets of recipients (`pairingGroups`): sending to one fans the card
    /// out to every member. The starred group (`pairingStarred`, one of a
    /// recipient or a group) is by id; a starred recipient is `Contact.starred`.
    pub groups: Vec<cardmirror_core::sharing::Group>,
    pub starred_group: Option<String>,
    /// Senders whose cards and invites are hidden (`pairingBlockedCodes`), and
    /// the ledger of recent senders that can still be blocked once their
    /// message is gone.
    pub blocked_codes: Vec<String>,
    /// Quick cards with one of these tags show in search; none = all
    /// (`quickCardActiveTags`).
    pub quick_card_active_tags: Vec<String>,
    pub recent_senders: Vec<cardmirror_core::sharing::RecentSender>,
    /// How the Receive pill flashes when a card arrives (`pairingReceiveFlash`):
    /// "" or "once" (the default), "off", or "repeat" (every 10 s until opened).
    pub receive_flash: String,
    /// Settings → Collaboration: don't show partners' cursors in sessions
    /// (nor broadcast yours). The desktop app's `collabShowCursors`, inverted
    /// so it defaults on.
    pub hide_partner_cursors: bool,
    /// Settings → Keyboard: command id → keys, replacing its defaults (an
    /// empty list = unbound), as the desktop's `ribbonKeyOverrides`.
    pub key_overrides: std::collections::HashMap<String, Vec<String>>,
    /// Settings → Keyboard → Keyboard macros.
    pub keyboard_macros: Vec<crate::keymap::Macro>,
    /// Settings → Editing → Custom styles.
    pub custom_styles: Vec<cardmirror_core::custom_styles::CustomStyle>,
    /// F9 on underlined text leaves direct formatting alone (the desktop's
    /// `clearFormattingOnNamedStyleToggleOff`, inverted so it defaults on).
    pub f9_keeps_formatting: bool,
    /// "Highlight underlined text only" (Settings → Editing).
    pub highlight_underlined_only: bool,
    /// Settings → Editing → Acronym marking.
    pub acronym_patterns: Vec<cardmirror_core::named::AcronymPattern>,
}

/// Color pens and the citation / color tools' options.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct ColorSettings {
    /// The "No highlight" pen is active (F11 and the button strip).
    pub no_highlight: bool,
    /// Background pen (hex); None = "No background color".
    pub shading: Option<String>,
    /// Font color pen (hex); None = Automatic.
    pub font: Option<String>,
    /// Settings → Editing → Default colors.
    pub default_highlight: String,
    pub default_shading: String,
    /// Settings → Editing → Standardize exceptions.
    pub highlight_exception: String,
    pub shading_exception: String,
    /// Copy Previous Cite takes only the nearest cite (`copyPreviousCiteNearestOnly`).
    pub cite_nearest_only: bool,
    pub reference: cardmirror_core::cites::RefOptions,
}

impl Default for ColorSettings {
    fn default() -> Self {
        ColorSettings {
            no_highlight: false,
            shading: Some("C0C0C0".into()),
            font: None,
            default_highlight: "yellow".into(),
            default_shading: "C0C0C0".into(),
            highlight_exception: "yellow".into(),
            shading_exception: "FFFF00".into(),
            cite_nearest_only: true,
            reference: Default::default(),
        }
    }
}

/// Text color that reads on a swatch.
/// The table being edited in its window: which paragraph, the cell last
/// focused, and whether the editing session already took its Undo snapshot.
struct TableWin {
    para: usize,
    cell: (usize, usize),
    snapped: bool,
}

/// The color picker: 0 highlight, 1 background, 2 font.
fn color_grid(ui: &mut egui::Ui, which: u8) -> Option<Option<String>> {
    use cardmirror_core::colors::{shading_colors, HIGHLIGHT_COLORS};
    let list: Vec<(String, Color32, String)> = if which == 1 {
        shading_colors().iter().map(|(rgb, l)| (rgb.to_string(), swatch(rgb), l.to_string())).collect()
    } else {
        HIGHLIGHT_COLORS.iter().map(|(n, rgb, l)| (if which == 0 { n.to_string() } else { rgb.to_string() }, swatch(rgb), l.to_string())).collect()
    };
    crate::dlg::swatches(ui, ["No highlight", "No background color", "Automatic"][which as usize], &list)
}

fn on_swatch(hex: &str) -> Color32 {
    let h = |i: usize| u32::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    if h(0) * 299 + h(2) * 587 + h(4) * 114 > 140_000 { Color32::BLACK } else { Color32::WHITE }
}

fn swatch(hex: &str) -> Color32 {
    crate::display::hex(hex).unwrap_or(Color32::WHITE)
}

pub struct App {
    /// Insert a fetched Logos card at the end of the document (Alt-pick).
    logos_at_end: bool,
    /// The window being drawn (see `windows.rs`): its id and name. Its
    /// documents, layout and find bar are the fields below; the other
    /// windows wait in `others`.
    win_id: u64,
    win_name: Option<String>,
    others: Vec<windows::Win>,
    /// The window that shows the app's dialogs (Settings, Search Everything,
    /// …) and takes voice / plugin actions: the last one focused.
    dialog_win: u64,
    /// The window drawn in the main (root) OS window.
    main_win: u64,
    /// Set during a window's draw when it should close (handled after it).
    close_win: bool,
    /// The Home screen's record (recents, workspaces, last workspace, layout),
    /// what was last written, when, and what each window last reported.
    home_data: cardmirror_core::home::HomeData,
    home_json: String,
    home_saved_at: f64,
    home_sig: String,
    /// Which windows of the last workspace / saved layout are ticked (for the
    /// snapshot, by its time).
    home_last_ticks: (Option<u64>, std::collections::BTreeSet<usize>),
    home_layout_ticks: (Option<u64>, std::collections::BTreeSet<usize>),
    /// The saved sessions the Home screen lists, and when they were read.
    home_sessions: Vec<crate::sessions::SessionRecord>,
    home_sessions_at: f64,
    /// This window shows the Home screen; whether Back / Esc returns to a
    /// document; the tabs it was opened over (it goes when they change).
    home_open: bool,
    /// The line under the app's name, the tip showing (by id), and "Ask me
    /// next time" said to the tips question.
    home_greeting: Option<&'static str>,
    home_tip: Option<String>,
    tips_offer_later: bool,
    /// Settings → Keys held to drag from the page is waiting for a key.
    pickup_capture: bool,
    home_can_return: bool,
    home_tabs: Vec<u64>,
    /// Installing plugins from GitHub (`plugin_install.rs`).
    plugin_installer: crate::plugin_install::PluginInstaller,
    /// Update checks, the chip and the dialog (`update.rs`).
    updater: crate::update::Updater,
    /// The Ctrl-Tab doc switcher over the focused pane (this window's).
    doc_switcher: Option<windows::DocSwitcher>,
    /// Rectangles waiting for a window to leave maximized / minimized.
    pending_bounds: Vec<windows::PendingBounds>,
    /// What the app knows of each window (minimized, last focused), by id.
    win_info: std::collections::HashMap<u64, windows::WinInfo>,
    /// The Name This Window… prompt.
    name_prompt: Option<windows::NamePrompt>,
    /// A document to send to another window once this window's frame is
    /// drawn: (tab uid, target window or None for a new one).
    pending_move: Option<(u64, Option<u64>)>,
    /// A document's name being edited, and one typed but not yet applied.
    renaming: Option<rename::Renaming>,
    rename_ask: Option<(u64, String)>,
    /// A message to read and close (`alertDialog`).
    alert: Option<String>,
    switching: switching::Switching,
    /// Pinching so far, short of a step.
    pinch: f32,
    tabs: Vec<Tab>,
    active: usize,
    /// The speech doc, by tab uid (it may be in another window).
    speech: Option<u64>,
    settings: Settings,
    clipboard: RichClipboard,
    /// Flashcards (the desktop's shared learn-store.json).
    learn: crate::learn::LearnUi,
    /// Give the document keyboard focus at the start of the next frame
    /// (after a menu that would take it back as it closes).
    refocus_editor: bool,
    /// Timer beeps: the last reading, to see alert points crossed.
    beeper: crate::beep::Beeper,
    /// Verbatim Flow (Windows): the bridge once used, and a send waiting on
    /// "overwrite?" (its cells, the cell it would start at).
    flow: Option<crate::flow::Bridge>,
    /// The flow along the bottom of the window.
    flows: flowdock::FlowDock,
    /// A scripted run (`CARDMIRROR_SCRIPT`).
    testdrive: crate::testdrive::TestDrive,
    /// Plugins: the runtime with the enabled ones loaded, what's installed,
    /// load errors by plugin, what they were loaded for, the last timer
    /// state handed to listeners.
    plugins: Option<crate::plugins::Host>,
    /// Other apps sending text in, and their unanswered questions.
    external: external::External,
    plugin_list: Vec<crate::plugins::Installed>,
    plugin_errors: std::collections::HashMap<String, String>,
    plugins_key: Option<(Vec<String>, Vec<PathBuf>)>,
    plugin_timer_last: Option<String>,
    flow_confirm: Option<(Vec<String>, String)>,
    voice: crate::voice::Voice,
    find: findbar::FindBar,
    /// The spellchecker, built the first time spellcheck is on.
    speller: Option<Arc<std::sync::Mutex<cardmirror_core::spell::Speller>>>,
    /// Add Hyperlink dialog: (tab, request, text, address).
    link_dialog: Option<(usize, crate::editor::LinkRequest, String, String)>,
    /// Repair Paragraph Integrity's phrase box.
    repair_text: String,
    repair_focus: bool,
    word_count_open: bool,
    /// Floating picker opened by a command: 0 highlight, 1 background, 2 font color, 3 font size.
    picker: Option<u8>,
    /// New Speech Document's "Which speech?" box, and Select Speech Document's list.
    speech_prompt: Option<String>,
    speech_pick: bool,
    shortcuts_open: bool,
    /// The UI tour: the step showing.
    tour: Option<usize>,
    perf_open: bool,
    perf_sys: Option<(sysinfo::System, f64)>,
    shortcuts_filter: String,
    /// Outline: headings whose contents are folded, the tab and paragraph count they were set against, and the search box.
    outline_folded: std::collections::HashSet<u64>,
    /// Headings opened past the depth shown.
    outline_opened: std::collections::HashSet<u64>,
    outline_seen: (u64, u64),
    outline_query: String,
    outline_search: bool,
    outline_focus: bool,
    /// Keyboard-active match in the outline search, and a request to scroll to it.
    outline_active: usize,
    outline_enter: bool,
    outline_active_moved: bool,
    outline_hits_shown: usize,
    outline_cache: std::collections::HashMap<u64, (u64, String, std::sync::Arc<cardmirror_core::outlinesearch::OutlineSearch>)>,
    /// The table editor window: (paragraph, focused cell, edit session started).
    table_win: Option<TableWin>,
    /// Button ids of the Card / Doc menus, and a menu a command wants opened.
    menu_ids: [Option<egui::Id>; 2],
    /// Cloud-sync service of each open file's folder (looked up once per path).
    cloud_cache: std::collections::HashMap<PathBuf, Option<cardmirror_core::cloud::Provider>>,
    cloud_env: Option<cardmirror_core::cloud::CloudEnv>,
    open_menu: Option<usize>,
    /// The tab Auto-Scroll runs in, and whether the clock ran last frame.
    auto_scroll_tab: Option<usize>,
    timer_was_running: bool,
    /// The folder of the last preset copy, for "Show in folder".
    last_copy_folder: Option<PathBuf>,
    /// The last preset copy itself, for its Undo.
    last_copy_file: Option<PathBuf>,
    /// The last send to the speech doc: (its tab, its change count after).
    sent_undo: Option<(u64, u64)>,
    dropzone: crate::dropzone::Dropzone,
    clean: crate::clean::CleanUi,
    password_prompt: Option<crate::damaged::PasswordPrompt>,
    save_as: Option<crate::save_as::SaveAsDialog>,
    /// The tab the Save As dialog is for.
    save_as_uid: Option<u64>,
    /// The changed-on-disk / conflicted-copy choices, for this tab.
    disk_prompt: Option<u64>,
    palette: crate::palette::Palette,
    sharing: sharing::Sharing,
    round: roundui::RoundUi,
    file_index: crate::file_index::FileIndex,
    /// Open Settings scrolled to this section.
    settings_jump: Option<&'static str>,
    timer_share: timershare::TimerShare,
    pills: pills::Pills,
    /// A quick card about to be unlinked from its file: its id and the question.
    /// Files picked that are already open: (the document, its window when not this one).
    already: std::collections::VecDeque<(u64, Option<u64>)>,
    /// Which document's second view is waiting for a pane.
    slot_ask: Option<linked::SlotAsk>,
    /// The Settings section at the top of the view (lit in its sidebar).
    settings_section: &'static str,
    settings_tab: usize,
    settings_query: String,
    /// The Doc / Card menu buttons' shared width (the wider label's).
    ribbon_menu_w: f32,
    /// Reload From Disk over unsaved edits: waiting for the go-ahead (tab uid).
    confirm_reload: Option<u64>,
    damaged: Vec<crate::damaged::DamagedOffer>,
    compare: crate::compare::CompareUi,
    snapshots: crate::history::Snapshotter,
    versions: crate::history::VersionUi,
    /// Settings → Files: the snapshot disk usage readout, and the clear confirmation.
    history_usage: Option<(u64, usize)>,
    history_confirm_clear: bool,
    status: Option<(String, f64)>,
    show_settings: bool,
    font_family: Option<String>,
    next_id: u64,
    confirm_close: Option<CloseRequest>,
    /// A file just opened belongs to a saved co-editing session: (tab uid, the session).
    rejoin_offer: Option<(u64, crate::sessions::SessionRecord)>,
    allow_close: bool,
    /// Quitting the whole app, and every window has been answered for (`quit`).
    quitting: bool,
    quit_ok: bool,
    /// Reply boxes, by thread id.
    reply_drafts: std::collections::HashMap<String, String>,
    /// Private notes: the turn being edited (note, turn, text, focus), the
    /// reply drafts, and the note just made (its reply box takes focus).
    note_edit: Option<(String, usize, String, bool)>,
    note_drafts: std::collections::HashMap<String, String>,
    note_focus: Option<String>,
    /// Comment being written or edited: (thread, comment, text, focus).
    editing_comment: Option<(String, String, String, bool)>,
    jobs: crate::persist::Jobs,
    qc: crate::quick_cards::Store,
    /// Add Quick Card dialog: (name, tags, note, content, error).
    qc_add: Option<prompts::QcAdd>,
    /// The ribbon's tag pop-up: where it hangs, and its filter.
    qc_tags: Option<(egui::Pos2, String)>,
    qc_manage: bool,
    qc_man: quickcards::Manage,
    /// Card cutter launch panel: (intent, read-time cap in seconds).
    cut_panel: Option<(String, String)>,
    ai: aiui::AiState,
    panels: aipanels::Panels,
    account: accountui::Account,
    cut_tx: std::sync::mpsc::Sender<crate::cutter::CutEvent>,
    cut_rx: std::sync::mpsc::Receiver<crate::cutter::CutEvent>,
    /// Running cut: (job, tab uid, card, stage).
    cut_running: Option<(u64, u64, crate::cutter::Focused, String)>,
    /// Linked-copy heading picker.
    zone_pick: Option<ZonePick>,
    zone_anchor: Option<AnchorAsk>,
    qc_file_pick: Option<QcFilePick>,
    qc_add_link: Option<QcPendingLink>,
    /// When linked copies are next checked against their sources: (tab
    /// changes seen, due, next idle check). `checkAllZoneDivergence` runs soon
    /// after edits (in-document copies) and every ten quiet minutes.
    zone_check: (usize, u64, Option<std::time::Instant>, std::time::Instant),
    /// Workspace: which of the three slots each tab (by uid) lives in, the
    /// document showing in each slot, and the focused slot.
    slot_of: std::collections::HashMap<u64, usize>,
    slot_active: [Option<u64>; 3],
    focused_slot: usize,
    /// Panes hidden with Hide Slot, and the slot Expand has filled the
    /// workspace with.
    slot_hidden: [bool; 3],
    slot_expanded: Option<usize>,
    /// The performance benchmark, from its start until its results close.
    bench: Option<crate::bench::Bench>,
    /// Arrange Windows in the three-pane workspace.
    arranged: Option<windows::ArrangedSplit>,
    /// Wide-scroll layout: the first of the two full panes (0 or 1).
    wide_first: usize,
    /// The outline's selected headings (paragraph indexes) in one document
    /// (tab uid), and the last one clicked (the Shift-click anchor).
    outline_sel: Vec<usize>,
    /// The same headings by `heading_key`, the last being the anchor's: how they are found after an edit.
    outline_sel_keys: Vec<u64>,
    /// Sections being dragged (`app/sectiondrag.rs`).
    sdrag: Option<sectiondrag::SectionDrag>,
    /// A document being dragged by its title bar, and where the panes are drawn.
    ddrag: Option<docdrag::DocDrag>,
    whats_new: crate::whatsnew::WhatsNew,
    /// A recent file that is gone: asking where it is now.
    lost_recent: Option<String>,
    pane_rects: [Option<egui::Rect>; 3],
    /// The status bar's notices; its chip was just clicked; a bottom notice with a button.
    notices: notices::Notices,
    notices_opened: bool,
    toast: Option<notices::Toast>,
    /// Downfile and Compare windows, and the dialog that opens one.
    downfiles: Vec<downfile::Window>,
    downfile_pick: Option<downfile::Pick>,
    /// Testing: draw the Downfile window in the main one.
    downfile_here: bool,
    outline_sel_uid: u64,
    /// The other documents' selections and folds in the outline, by document.
    outline_stash: std::collections::HashMap<u64, OutlineFolds>,
    /// The heading the outline last scrolled to for the cursor.
    outline_followed: Option<(u64, usize)>,
    /// The last plain click in the outline: document, heading, when.
    outline_clicked: Option<(u64, usize, f64)>,
    /// Tabs already looked at for `autoMarkSpeechSlotDoc`.
    seen_tabs: std::collections::HashSet<u64>,
    /// The last command run, for Redo's repeat.
    last_command: Option<String>,
    /// When the warm file list was last refreshed.
    warm_at: f64,
    /// Panes whose outline section is closed.
    slot_nav_hidden: [bool; 3],
    outline_anchor: Option<usize>,
    /// Join dialog text (code or link), and whether the share dialog is open.
    collab_join: Option<String>,
    collab_share_open: bool,
    /// The session was full: (tab uid, view link) to offer "Watch instead".
    watch_offer: Option<(u64, String)>,
    /// The Join dialog is asking a host how to forget a saved session.
    forget_ask: Option<String>,
    /// Settings → Keyboard: the next key press binds to this.
    key_capture: Option<KeyTarget>,
    /// Hover select and hat mode.
    modes: modes::Modes,
    key_filter: String,
    /// A note under the keyboard list ("Took Ctrl+X from …").
    key_note: Option<String>,
    /// The formatted-macro editor: (macro id, its editor).
    macro_editor: Option<(String, Editor)>,
    kbmap: crate::kbmap::KeyboardMap,
    /// The macOS menu bar.
    #[cfg(target_os = "macos")]
    menu_bar: Option<crate::menu::MenuBar>,
    /// The armed paintbrush: Some(false) highlight, Some(true) background.
    paintbrush: Option<bool>,
    /// Settings → Editing → Custom styles: "Edit as JSON" (text, error).
    styles_json: Option<(String, Option<String>)>,
    recoverable: Vec<crate::persist::Recovered>,
    last_recovery_tick: f64,
    /// Recovery copies are due this frame (every window's tabs).
    recovery_due: bool,
}

/// One document's selection and folds in the outline.
#[derive(Default)]
struct OutlineFolds {
    sel: Vec<usize>,
    anchor: Option<usize>,
    sel_keys: Vec<u64>,
    folded: std::collections::HashSet<u64>,
    opened: std::collections::HashSet<u64>,
    seen: (u64, u64),
}

enum OutlineAct {
    Jump(usize, usize),
    /// Star or unstar a heading (Starred Doc).
    Star(usize, usize),
    /// Cut, copy, delete or alphabetize the selected (or clicked) sections.
    Edit(usize, OutlineEdit, Vec<usize>),
    /// A Doc or Card menu command run over the clicked heading(s) and what is under them.
    Run(usize, Vec<usize>, &'static str),
    /// Card menu: Export as New File… for those sections.
    Export(usize, Vec<usize>),
}

#[derive(Clone, Copy, PartialEq)]
enum OutlineEdit {
    Select,
    Cut,
    Copy,
    Delete,
    Alphabetize,
}

/// Which preset copy to save.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Preset {
    Send,
    Read,
    Marked,
    Starred,
}

impl Preset {
    fn name(self) -> &'static str {
        match self {
            Preset::Send => "Send doc",
            Preset::Read => "Read doc",
            Preset::Marked => "Marked cards",
            Preset::Starred => "Starred doc",
        }
    }
}

/// Where a preset copy goes and what it looks like (Settings → Files).
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct PresetSettings {
    /// "Prefix preset saves".
    pub use_prefix: bool,
    pub send_prefix: String,
    pub read_prefix: String,
    pub marked_prefix: String,
    pub starred_prefix: String,
    /// A fixed folder per preset; empty = the source file's folder.
    pub send_folder: String,
    pub read_folder: String,
    pub marked_folder: String,
    pub starred_folder: String,
    /// .cmir instead of the default .docx.
    pub send_cmir: bool,
    pub read_cmir: bool,
    pub marked_cmir: bool,
    pub starred_cmir: bool,
    /// Remove card numbers instead of freezing them as text.
    pub send_remove_numbers: bool,
    pub marked_remove_numbers: bool,
    pub starred_remove_numbers: bool,
}

impl Default for PresetSettings {
    fn default() -> Self {
        PresetSettings {
            use_prefix: true,
            send_prefix: "SEND_".into(),
            read_prefix: "READ_".into(),
            marked_prefix: "MARKED_".into(),
            starred_prefix: "STARRED_".into(),
            send_folder: String::new(),
            read_folder: String::new(),
            marked_folder: String::new(),
            starred_folder: String::new(),
            send_cmir: false,
            read_cmir: false,
            marked_cmir: false,
            starred_cmir: false,
            send_remove_numbers: false,
            marked_remove_numbers: false,
            starred_remove_numbers: false,
        }
    }
}

/// A Word source waiting for the user's OK to write its heading anchor.
struct AnchorAsk {
    heading: String,
    path: PathBuf,
    bytes: Vec<u8>,
    error: Option<String>,
    then: AnchorThen,
}

/// What happens once the Word file has its anchor (or the user declines).
enum AnchorThen {
    Zone { source: Doc, sref: String, base: &'static str, abs: String, name: String, live: bool },
    /// A quick card from the file, saved with the anchored id (or none).
    Card(Box<crate::quick_cards::QuickCard>),
}

/// "Add Quick Card from File": the file and header picked, waiting for a name.
struct QcFilePick {
    /// The header chosen in Search Everything (its paragraph).
    chosen: Option<usize>,
    source: Doc,
    path: PathBuf,
    filter: String,
    src_paras: Vec<(usize, u32)>,
    bytes: Vec<u8>,
}

/// The link a quick card being added will carry, and what a Word source needs.
struct QcPendingLink {
    link: crate::quick_cards::Link,
    /// (file bytes, source paragraph index, heading text) of a Word source.
    docx: Option<(Vec<u8>, u32, String)>,
}

struct ZonePick {
    /// The header chosen in Search Everything (its paragraph).
    chosen: Option<usize>,
    source: Doc,
    /// For a Word source: where each paragraph came from, and the file's bytes.
    src_paras: Vec<(usize, u32)>,
    bytes: Vec<u8>,
    /// None = this document.
    path: Option<PathBuf>,
    filter: String,
    /// Live View: a read-only mirror instead of an editable copy.
    live: bool,
}

#[derive(Clone, Copy)]
enum CloseRequest {
    Tab(usize),
    Window,
    /// A co-edited tab: keep the session or leave it.
    Session(usize),
}

const SETTINGS_KEY: &str = "cardmirror-settings";

impl App {
    pub fn new(cc: &eframe::CreationContext, files: Vec<PathBuf>, plugins_cmd: Option<String>) -> Self {
        crate::round::load();
        let saved_settings = load_settings(cc.storage);
        let mut whats_new = crate::whatsnew::WhatsNew::default();
        whats_new.seen = cc.storage.and_then(|s| s.get_string(crate::whatsnew::SEEN_KEY));
        if crate::update::active() && !crate::testdrive::on() {
            whats_new.start(saved_settings.is_some(), &cc.egui_ctx);
        }
        let mut settings: Settings =
            saved_settings.unwrap_or_else(|| Settings {
                outline_max_level: 3,
                desktop_defaults: true,
                chrome_scale_pct: 100,
                show_outline: true,
                export_font: "Calibri".into(),
                ..Default::default()
            });
        if settings.outline_max_level == 0 {
            settings.outline_max_level = 4;
        }
        if settings.export_font.is_empty() {
            settings.export_font = "Calibri".into();
        }
        if !settings.desktop_defaults {
            // The desktop's navigation depth is 3; 4 was this edition's old default.
            if settings.outline_max_level == 4 {
                settings.outline_max_level = 3;
            }
            settings.desktop_defaults = true;
        }
        if settings.relay_url.is_empty() {
            settings.relay_url = "https://scouting-assistant.up.railway.app/relay".into();
        }
        if settings.card_cutter_emphasis.is_empty() {
            settings.card_cutter_emphasis = "voice".into();
        }
        let mut switching = switching::Switching::default();
        let came = switching.start(&mut settings);
        let mut plugins_said = None;
        if let Some(cmd) = plugins_cmd {
            let (to, said) = crate::plugin_install::community_command(&cmd, settings.plugin_community);
            settings.plugin_community = to.unwrap_or(settings.plugin_community);
            println!("{said}");
            plugins_said = Some(said);
        }
        crate::plugin_install::set_community(settings.plugin_community);
        let loaded = fonts::load(settings.display.font.as_deref(), settings.prefs.ui_font.as_deref());
        cc.egui_ctx.options_mut(|o| {
            o.input_options.zoom_modifier = egui::Modifiers::CTRL;
            // One pixel of the wheel counts as one pixel of a pinch.
            o.input_options.scroll_zoom_speed = 1.0 / 100.0;
        });
        cc.egui_ctx.set_fonts(loaded.defs);
        settings.display.dark = theme_is_dark(&settings.display.theme, &cc.egui_ctx);
        apply_theme(&cc.egui_ctx, settings.display.dark);

        let (cut_tx, cut_rx) = std::sync::mpsc::channel();
        let mut app = App {
            switching,
            logos_at_end: false,
            win_id: 0,
            win_name: None,
            others: Vec::new(),
            dialog_win: 0,
            main_win: 0,
            close_win: false,
            pending_move: None,
            renaming: None,
            rename_ask: None,
            alert: None,
            pinch: 0.0,
            doc_switcher: None,
            updater: Default::default(),
            plugin_installer: Default::default(),
            home_data: Default::default(),
            home_json: String::new(),
            home_saved_at: 0.0,
            home_sig: String::new(),
            home_last_ticks: (None, Default::default()),
            home_layout_ticks: (None, Default::default()),
            home_sessions: Vec::new(),
            home_sessions_at: -10.0,
            home_open: false,
            home_greeting: None,
            home_tip: None,
            tips_offer_later: crate::testdrive::on(),
            pickup_capture: false,
            home_can_return: false,
            home_tabs: Vec::new(),
            pending_bounds: Vec::new(),
            win_info: Default::default(),
            name_prompt: None,
            tabs: Vec::new(),
            active: 0,
            speech: None,
            settings,
            clipboard: RichClipboard::default(),
            learn: crate::learn::LearnUi::load(),
            refocus_editor: false,
            beeper: Default::default(),
            flow: None,
            flows: flowdock::FlowDock::load(),
            testdrive: crate::testdrive::TestDrive::from_env(),
            plugins: None,
            external: Default::default(),
            plugin_list: Vec::new(),
            plugin_errors: Default::default(),
            plugins_key: None,
            plugin_timer_last: None,
            flow_confirm: None,
            voice: Default::default(),
            find: Default::default(),
            speller: None,
            link_dialog: None,
            repair_text: String::new(),
            repair_focus: false,
            word_count_open: false,
            picker: None,
            speech_prompt: None,
            speech_pick: false,
            shortcuts_open: false,
            tour: None,
            perf_open: false,
            perf_sys: None,
            shortcuts_filter: String::new(),
            outline_folded: Default::default(),
            outline_opened: Default::default(),
            outline_seen: (0, 0),
            outline_query: String::new(),
            outline_search: false,
            outline_focus: false,
            outline_active: 0,
            outline_enter: false,
            outline_active_moved: false,
            outline_hits_shown: 0,
            outline_cache: Default::default(),
            table_win: None,
            menu_ids: [None; 2],
            cloud_cache: Default::default(),
            cloud_env: None,
            open_menu: None,
            auto_scroll_tab: None,
            timer_was_running: false,
            last_copy_folder: None,
            last_copy_file: None,
            sent_undo: None,
            dropzone: Default::default(),
            clean: Default::default(),
            password_prompt: None,
            save_as: None,
            save_as_uid: None,
            disk_prompt: None,
            palette: Default::default(),
            sharing: Default::default(),
            round: Default::default(),
            file_index: Default::default(),
            settings_jump: None,
            timer_share: Default::default(),
            pills: Default::default(),
            already: Default::default(),
            slot_ask: None,
            settings_section: "Appearance",
            settings_tab: 0,
            settings_query: String::new(),
            ribbon_menu_w: 0.0,
            confirm_reload: None,
            damaged: Vec::new(),
            compare: Default::default(),
            snapshots: Default::default(),
            versions: Default::default(),
            history_usage: None,
            history_confirm_clear: false,
            // Settings that didn't read last launch: say so once.
            status: SETTINGS_TROUBLE.lock().ok().filter(|t| !t.is_empty()).map(|t| {
                (format!("Some settings couldn't be read and went back to their defaults: {}. The old settings were kept in settings-damaged.ron.", t.join(", ")), f64::MAX)
            }).or_else(|| plugins_said.map(|t| (t.to_string(), f64::MAX))),
            show_settings: false,
            font_family: loaded.family,
            next_id: 0,
            confirm_close: None,
            rejoin_offer: None,
            allow_close: false,
            quitting: false,
            quit_ok: false,
            reply_drafts: Default::default(),
            note_edit: None,
            note_drafts: Default::default(),
            note_focus: None,
            editing_comment: None,
            jobs: Default::default(),
            qc: crate::quick_cards::Store::load(),
            qc_add: None,
            qc_tags: None,
            qc_manage: false,
            qc_man: Default::default(),
            cut_panel: None,
            ai: Default::default(),
            panels: Default::default(),
            account: Default::default(),
            cut_tx,
            cut_rx,
            cut_running: None,
            zone_pick: None,
            zone_anchor: None,
            qc_file_pick: None,
            qc_add_link: None,
            zone_check: (usize::MAX, 0, None, std::time::Instant::now() + std::time::Duration::from_secs(600)),
            slot_of: Default::default(),
            slot_active: [None; 3],
            focused_slot: 0,
            slot_hidden: [false; 3],
            slot_expanded: None,
            bench: None,
            arranged: None,
            wide_first: 0,
            outline_sel: Vec::new(),
            outline_sel_keys: Vec::new(),
            sdrag: None,
            ddrag: None,
            whats_new,
            lost_recent: None,
            pane_rects: [None; 3],
            notices: Default::default(),
            notices_opened: false,
            toast: None,
            downfiles: Vec::new(),
            downfile_pick: None,
            downfile_here: false,
            outline_sel_uid: 0,
            outline_stash: Default::default(),
            outline_followed: None,
            outline_clicked: None,
            seen_tabs: Default::default(),
            last_command: None,
            warm_at: 0.0,
            slot_nav_hidden: [false; 3],
            outline_anchor: None,
            collab_join: None,
            collab_share_open: false,
            watch_offer: None,
            forget_ask: None,
            key_capture: None,
            modes: Default::default(),
            key_filter: String::new(),
            key_note: None,
            macro_editor: None,
            kbmap: Default::default(),
            #[cfg(target_os = "macos")]
            menu_bar: None,
            paintbrush: None,
            styles_json: None,
            recoverable: crate::persist::find_recoverable(),
            last_recovery_tick: 0.0,
            recovery_due: false,
        };
        // Groups keep a label, a unique id and only recipients that still exist.
        {
            let known: Vec<String> = app.settings.contacts.iter().map(|c| c.code.clone()).collect();
            let mut n = 0u32;
            let stamp = crate::reading::now_ms();
            let groups = std::mem::take(&mut app.settings.groups);
            app.settings.groups = cardmirror_core::sharing::sanitize_groups(groups, &known, &mut || {
                n += 1;
                format!("grp-{stamp:x}-{n}")
            });
            if let Some(id) = &app.settings.starred_group {
                if !app.settings.groups.iter().any(|g| &g.id == id) {
                    app.settings.starred_group = None;
                }
            }
        }
        // Dialogs open centered each launch, as the desktop's do (egui would
        // otherwise reopen them where they were last left).
        cc.egui_ctx.memory_mut(|m| m.reset_areas());
        #[cfg(target_os = "macos")]
        {
            quit::mac::install(&cc.egui_ctx);
        }
        // The previous session's record becomes the last workspace.
        app.load_home();
        // Coming from the Electron app: its lists, its flow and its windows.
        let came = app.switched_in(came, &cc.egui_ctx);
        #[cfg(target_os = "macos")]
        {
            app.menu_bar = crate::menu::MenuBar::install(&cc.egui_ctx, &app.settings.key_overrides, &app.settings.recent);
        }
        crate::launch::listen(&cc.egui_ctx);
        for f in came.into_iter().chain(files).chain(crate::launch::take().0) {
            if is_flow_file(&f) {
                app.open_flow_path(&f);
            } else {
                app.open_path(&f);
            }
        }
        // Testing hook: CARDMIRROR_DOWNFILE="canon|mine" opens Downfile on them.
        if let Some(pair) = std::env::var_os("CARDMIRROR_DOWNFILE") {
            if let Some((a, b)) = pair.to_string_lossy().split_once('|') {
                app.open_downfile(a.into(), b.into(), false);
            }
        }
        // Testing hook: CARDMIRROR_COMPARE="first|second" opens Compare on them.
        if let Some(pair) = std::env::var_os("CARDMIRROR_COMPARE") {
            let pair = pair.to_string_lossy().into_owned();
            if let Some((a, b)) = pair.split_once('|') {
                app.compare.compare_paths(a.into(), b.into());
            }
        }
        if app.tabs.is_empty() {
            // Launched with no document: land on the Home screen.
            app.new_tab();
            app.show_home(false);
        }
        // Testing hook: CARDMIRROR_OPEN opens one screen at launch, for
        // screenshot comparisons with the desktop app: "settings" or
        // "settings:<Tab>", "wordcount", "flashcards", "quickcards", "compare",
        // "clean", "history", "autoscroll", "reference:<n>", "newflow", "flow:<path>".
        if let Some(what) = std::env::var_os("CARDMIRROR_OPEN") {
            let what = what.to_string_lossy().into_owned();
            let (screen, arg) = what.split_once(':').unwrap_or((what.as_str(), ""));
            match screen {
                "settings" => {
                    app.show_settings = true;
                    if let Some(i) = SETTINGS_TABS.iter().position(|t| t.eq_ignore_ascii_case(arg)) {
                        app.settings_tab = i;
                    }
                    if let Some(q) = arg.strip_prefix('?') {
                        app.settings_query = q.to_string();
                    }
                }
                "switching" => app.show_switching(arg),
                "wordcount" => app.word_count_open = true,
                "flashcards" => app.learn.manage_open = true,
                "quickcards" => app.qc_manage = true,
                "compare" => app.compare.open = true,
                "clean" => app.clean.open = true,
                "history" => app.exec("recoverPreviousVersion", &cc.egui_ctx),
                "newflow" => app.new_flow(),
                "flow" => app.open_flow_path(Path::new(arg)),
                "autoscroll" => app.exec("toggleAutoScroll", &cc.egui_ctx),
                // "reference:<n>": Create Reference on the body of the n-th
                // card that has a cite, with the excerpt put right below it.
                "reference" => {
                    use cardmirror_core::Kind;
                    let n: usize = arg.parse().unwrap_or(0);
                    let opts = app.settings.colors.reference.clone();
                    if let Some(t) = app.tabs.last_mut() {
                        let ed = &mut t.editor;
                        let heads: Vec<usize> = (0..ed.doc.paras.len()).filter(|&i| ed.doc.paras[i].kind == Kind::Tag).collect();
                        let mut seen = 0;
                        for h in heads {
                            let r: Vec<usize> = ed.doc.card_range(h).collect();
                            if r.len() < 3 {
                                continue;
                            }
                            if seen < n {
                                seen += 1;
                                continue;
                            }
                            let (from, to) = (r[2], *r.last().unwrap());
                            ed.sel = cardmirror_core::Selection { anchor: cardmirror_core::Pos::new(from, 0), head: cardmirror_core::Pos::new(to, ed.doc.paras[to].len()) };
                            if let Some(c) = ed.create_reference(&opts, &app.settings.display) {
                                let at = to + 1;
                                ed.doc.paras.splice(at..at, c.paras);
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        app
    }

    fn fresh_id(&mut self) -> Id {
        self.next_id += 1;
        Id::new(("editor", self.next_id))
    }

    fn new_tab(&mut self) {
        let id = self.fresh_id();
        let n = self.tabs.len() + 1;
        let uid = self.next_id;
        let autosave = self.settings.autosave_default;
        let format = if self.settings.prefs.default_format == "cmir" { Format::Cmir } else { Format::Docx };
        self.tabs.push(Tab::new(Editor::new(self.new_doc_body(), id), None, format, format!("Untitled {n}"), uid, autosave));
        self.active = self.tabs.len() - 1;
    }

    /// What a fresh document holds (`makeNewDocBody`): the welcome starter,
    /// or one empty line in the default text style.
    fn new_doc_body(&self) -> Doc {
        if self.settings.prefs.onboarding_starter {
            if let Ok(f) = parse_native(include_bytes!("../assets/welcome.cmir")) {
                return f.doc;
            }
        }
        Doc::new(vec![cardmirror_core::Para::text_para(self.default_kind(), "")])
    }

    /// `defaultTextStyle` as a paragraph kind.
    fn default_kind(&self) -> Kind {
        match self.settings.prefs.default_text_style.as_str() {
            "pocket" => Kind::Pocket,
            "hat" => Kind::Hat,
            "block" => Kind::Block,
            "tag" => Kind::Tag,
            "analytic" => Kind::Analytic,
            "undertag" => Kind::Undertag,
            _ => Kind::Normal,
        }
    }

    /// Pinching, or Ctrl and the wheel: 10% for each 40 px of it, as in
    /// Chromium, where a pinch counts as 100 times the log of its scale.
    fn zoom_gesture(&mut self, ctx: &egui::Context) {
        let d = ctx.input(|i| i.zoom_delta());
        if d <= 0.0 || d == 1.0 {
            return;
        }
        self.pinch += 100.0 * d.ln();
        while self.pinch.abs() >= 40.0 {
            self.exec(if self.pinch > 0.0 { "zoomIn" } else { "zoomOut" }, ctx);
            self.pinch -= 40.0 * self.pinch.signum();
        }
    }

    fn say(&mut self, msg: impl Into<String>, ctx: &egui::Context) {
        self.status = Some((msg.into(), ctx.input(|i| i.time) + 6.0));
    }

    fn open_path(&mut self, path: &Path) {
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.active = i;
            return;
        }
        if self.downfile_has(path, None) {
            return;
        }
        self.open_path_inner(path);
        // A file saved from a live session must not be edited outside it.
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(path)) {
            if let Some(rec) = t.editor.doc.doc_id.as_deref().and_then(crate::sessions::for_doc_id) {
                let live = self.tabs.iter().any(|x| x.collab.as_ref().is_some_and(|h| h.room == rec.room));
                if !live && self.rejoin_offer.is_none() {
                    self.rejoin_offer = Some((t.uid, rec));
                }
            }
        }
        // A file with flashcards: remember where it is now (`adoptDocId`).
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(path)) {
            if let Some(id) = t.editor.doc.doc_id.clone() {
                let p = path.to_string_lossy().into_owned();
                let st = &self.learn.store;
                if st.anchors_for_doc(&id).next().is_some() && st.doc(&id).and_then(|d| d.known_paths.first()) != Some(&p) {
                    let (name, format) = (t.title.clone(), if t.format == Format::Docx { "docx" } else { "cmir" });
                    self.learn.mutate(|s| s.register_doc(&id, Some(&p), &name, Some(format)));
                }
            }
        }
    }

    fn open_path_inner(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.problem("Couldn't open a file", format!("Couldn't open {}: {e}", path.display()));
                return;
            }
        };
        let format = Format::of(path);
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // A password-protected Word file (or an old binary Office file) is an
        // OLE compound file, not a zip.
        if let Some(kind) = cardmirror_core::decrypt::classify(&bytes) {
            match kind {
                Ok(()) => self.password_prompt = Some(crate::damaged::PasswordPrompt::new(path.to_path_buf(), bytes)),
                Err(msg) => self.problem("Couldn't open a file", format!("Couldn't open {title}: {msg}")),
            }
            return;
        }
        let (doc, notice) = match format {
            Format::Cmir => match parse_native(&bytes) {
                Ok(f) => {
                    // Content the reader couldn't place would be lost by saving
                    // onto this file: offer a repaired copy instead.
                    if !f.report.whole() {
                        self.damaged.push(crate::damaged::DamagedOffer::new(title, f.doc, f.report));
                        return;
                    }
                    (f.doc, String::new())
                }
                Err(e) => {
                    self.problem("Couldn't open a file", format!("Couldn't open {}: {e}", path.display()));
                    return;
                }
            },
            Format::Docx => match import_docx(&bytes) {
                Ok((doc, r)) => {
                    let mut notes = Vec::new();
                    if r.images_dropped > 0 {
                        notes.push(format!("{} image(s) not imported", r.images_dropped));
                    }
                    if r.comments_dropped > 0 {
                        notes.push(format!("{} comment(s) not imported", r.comments_dropped));
                    }
                    (doc, notes.join("; "))
                }
                Err(e) => {
                    self.problem("Couldn't open a file", format!("Couldn't open {}: {e}", path.display()));
                    return;
                }
            },
        };
        self.open_doc(path, format, doc, notice);
    }

    /// Open a read document in a tab for `path` (the end of `open_path`).
    fn open_doc(&mut self, path: &Path, format: Format, doc: cardmirror_core::Doc, notice: String) {
        // Replace a pristine untitled tab instead of stacking a new one.
        let reuse = self.tabs.len() == 1
            && self.tabs[0].path.is_none()
            && !self.tabs[0].editor.dirty
            && self.tabs[0].editor.doc.plain_text().is_empty();
        let id = self.fresh_id();
        let uid = self.next_id;
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut tab = Tab::new(Editor::new(doc, id), Some(path.to_path_buf()), format, title, uid, self.autosave_for(path));
        tab.disk_base = std::fs::read(path).ok().and_then(|b| crate::disk::baseline_of(path, &b));
        if reuse {
            self.tabs[0] = tab;
            self.active = 0;
        } else {
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
        }
        self.settings.recent.retain(|p| p != path);
        self.settings.recent.insert(0, path.to_path_buf());
        self.settings.recent.truncate(12);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.record_opened(path, &name, format);
        if !self.tabs[self.active].editor.doc.zones.is_empty() {
            self.check_zones(self.active);
        }
        self.status = if notice.is_empty() {
            None
        } else {
            Some((format!("Opened with notes: {notice}"), f64::MAX))
        };
    }

    /// Whether a file opens with autosave on: as last set for it, else the setting.
    fn autosave_for(&self, path: &Path) -> bool {
        self.settings.autosave_paths.get(&*path.to_string_lossy()).copied().unwrap_or(self.settings.autosave_default)
    }

    /// Autosave turned on or off by hand; remembered for the file.
    fn set_autosave(&mut self, i: usize, on: bool) {
        self.tabs[i].autosave = on;
        if let Some(p) = &self.tabs[i].path {
            self.settings.autosave_paths.insert(p.to_string_lossy().into_owned(), on);
        }
    }

    /// `into`: the pane whose Open was used, which is not asked about.
    fn open_dialog(&mut self, into: Option<usize>) {
        let mut d = rfd::FileDialog::new().add_filter("Documents", &["docx", "cmir"]).add_filter("Word", &["docx"]).add_filter("CardMirror", &["cmir"]);
        if let Some(dir) = self.tabs.get(self.active).and_then(|t| t.path.as_ref()).and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(files) = d.pick_files() {
            for f in files {
                match into {
                    Some(_) => self.open_path(&f),
                    None => self.open_picked(&f),
                }
            }
        }
    }

    fn save(&mut self, idx: usize, save_as: bool, ctx: &egui::Context) -> bool {
        let tab = &self.tabs[idx];
        let path = match (&tab.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let stem = tab.title.trim_end_matches(".docx").trim_end_matches(".cmir").to_string();
                let mut d = rfd::FileDialog::new()
                    .add_filter("Word document", &["docx"])
                    .add_filter("CardMirror document", &["cmir"])
                    .set_file_name(format!("{stem}.docx"));
                if let Some(dir) = tab.path.as_deref().and_then(crate::disk::nearest_existing_dir) {
                    d = d.set_directory(dir);
                }
                match d.save_file() {
                    Some(p) => {
                        if p.extension().is_none() {
                            p.with_extension("docx")
                        } else {
                            p
                        }
                    }
                    None => return false,
                }
            }
        };
        self.save_to(idx, path, ctx)
    }

    /// Save, or (for Save As and a document that has no file yet) open the
    /// Save As dialog.
    fn request_save(&mut self, idx: usize, save_as: bool, _ctx: &egui::Context) {
        if !save_as && self.tabs[idx].path.is_some() {
            self.save(idx, false, _ctx);
            return;
        }
        let tab = &self.tabs[idx];
        let doc = &tab.editor.doc;
        self.save_as = Some(crate::save_as::SaveAsDialog::new(
            tab.uid,
            &tab.title,
            tab.format,
            cardmirror_core::export::count_marked(doc),
            cardmirror_core::export::count_starred(doc),
        ));
    }

    /// Carry out what the Save As dialog decided.
    fn perform_save_as(&mut self, c: crate::save_as::Choice, ctx: &egui::Context) {
        use crate::save_as::{unique_path, Mode, Numbering};
        use cardmirror_core::export::{self, Numbers};
        let Some(idx) = self.tabs.iter().position(|t| Some(t.uid) == self.save_as_uid) else { return };
        let tab = &self.tabs[idx];
        let doc = &tab.editor.doc;
        match c.mode {
            Mode::Marked if export::count_marked(doc) == 0 => return self.say("No cards are marked — mark one with Ctrl+Alt+D first.", ctx),
            Mode::Starred if export::count_starred(doc) == 0 => return self.say("Nothing is starred — right-click a heading in the outline to star it.", ctx),
            _ => {}
        }
        // Where: a remembered folder (a taken name gets " (1)"), else the file dialog.
        let target = match &c.dest_dir {
            Some(d) => {
                let own = d.join(&c.filename);
                if tab.path.as_deref() == Some(own.as_path()) { own } else { unique_path(d, &c.filename) }
            }
            None => {
                let (label, ext) = if c.format == Format::Cmir { ("CardMirror document", "cmir") } else { ("Word document", "docx") };
                let mut d = rfd::FileDialog::new().add_filter(label, &[ext]).set_file_name(&c.filename);
                // Beside the file, or as close to it as still exists (it may have moved).
                if let Some(dir) = tab.path.as_ref().and_then(|p| p.parent()).and_then(crate::disk::nearest_existing_dir) {
                    d = d.set_directory(dir);
                }
                match d.save_file() {
                    Some(p) if p.extension().is_none() => p.with_extension(ext),
                    Some(p) => p,
                    None => return,
                }
            }
        };
        let folder = target.parent().map(Path::to_path_buf).unwrap_or_default();
        let folder_name = folder.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string());
        let file_name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if c.is_full_save() {
            // The document saved under a new name is a new document: it adopts
            // the file, and gets its own id (the original keeps its own).
            self.tabs[idx].editor.doc.doc_id = Some(cardmirror_core::new_heading_id());
            if !self.save_to(idx, target, ctx) {
                return;
            }
        } else {
            // A copy made from the document: the document itself (its file,
            // dirty state, id) is untouched, and the copy carries no id.
            let display = self.settings.display.clone();
            let glyph = |l: &cardmirror_core::NumLabel| display.number_text(l);
            let mode = match c.numbering {
                Numbering::Keep => Numbers::Keep,
                Numbering::Freeze => Numbers::Freeze,
                Numbering::Remove => Numbers::Remove,
            };
            let base = export::apply_numbering(doc, mode, &glyph);
            let mut out = match c.mode {
                Mode::Read => export::read_doc(&base, true),
                Mode::Marked => export::marked_doc(&base),
                Mode::Starred => export::starred_doc(&base),
                _ => export::send_doc(&base, c.comments, c.analytics, c.undertags),
            };
            if matches!(c.mode, Mode::Marked | Mode::Starred) && !c.comments {
                out = export::send_doc(&out, false, true, true);
            }
            if let Some(id) = doc.doc_id.as_deref() {
                let ai = if c.ai_threads { self.learn.store.ai_threads_for_doc(id) } else { Vec::new() };
                let notes = if c.notes { self.learn.store.notes_for_doc(id) } else { Vec::new() };
                let threads = ai.iter().map(|t| (&t.anchor, &t.comments[..])).chain(notes.iter().map(|n| (&n.anchor, &n.comments[..])));
                cardmirror_core::learn::bake_threads(&mut out, threads);
            }
            // `bakesUnreadRedOnSave`: only the copies for others, only to Word.
            if self.settings.display.mark_unread && c.format == Format::Docx && matches!(c.mode, Mode::Send | Mode::Read | Mode::Marked) {
                out.bake_unread_red();
            }
            let out = cardmirror_core::Doc { doc_id: None, ..out };
            let bytes = if c.format == Format::Cmir {
                serialize_native(&out, APP_VERSION)
            } else {
                export_docx(&out, &ExportOptions { default_font: self.settings.export_font.clone() })
            };
            if let Err(e) = crate::persist::write_atomic(&target, &bytes) {
                self.problem("Save problem", format!("Couldn't save: {e}"));
                return;
            }
        }
        self.settings.save_locations.record(&folder.to_string_lossy());
        self.record_export(&folder.join(&file_name));
        self.last_copy_folder = Some(folder.clone());
        self.last_copy_file = Some(folder.join(&file_name));
        self.say(format!("Saved to {folder_name}: {file_name}"), ctx);
    }

    /// Write tab `idx` to `path` (in the format its extension says) and
    /// make that its file.
    fn save_to(&mut self, idx: usize, path: PathBuf, ctx: &egui::Context) -> bool {
        self.save_to_inner(idx, path, false, ctx)
    }

    /// `force`: write over a file that changed on disk (Keep my changes).
    fn save_to_inner(&mut self, idx: usize, path: PathBuf, force: bool, ctx: &egui::Context) -> bool {
        use crate::disk::{self, OnDisk};
        let mut path = path;
        let mut kept_copy_of = None;
        // Onto its own file: never overwrite someone else's version, never
        // recreate a file that was moved or deleted.
        if self.tabs[idx].path.as_deref() == Some(path.as_path()) && !force {
            match disk::check(&path, self.tabs[idx].disk_base.as_ref()) {
                OnDisk::Same => {}
                OnDisk::Changed => {
                    kept_copy_of = Some(path.clone());
                    path = disk::conflicted_copy_path(&path, &disk::copy_user_name(&self.settings.user_name), &disk::today());
                }
                OnDisk::Missing => {
                    let name = self.tabs[idx].title.clone();
                    let uid = self.tabs[idx].uid;
                    let body = format!("“{name}” was moved or deleted, so it wasn't saved there. Use Save As to put it somewhere new.");
                    self.notice(notices::Level::Error, "Save problem", &body, "autosave", Some(("Save As…", notices::Act::SaveAs(uid))));
                    self.request_save(idx, true, ctx);
                    return false;
                }
            }
        }
        let format = Format::of(&path);
        let tab = &mut self.tabs[idx];
        // The document's identity (version history, Learn) is minted on the
        // first save, in either format (a .docx carries it as a custom property).
        if tab.editor.doc.doc_id.is_none() {
            tab.editor.doc.doc_id = Some(cardmirror_core::new_heading_id());
        }
        let bytes = match format {
            Format::Docx => export_docx(&tab.editor.doc, &ExportOptions { default_font: self.settings.export_font.clone() }),
            Format::Cmir => serialize_native(&tab.editor.doc, APP_VERSION),
        };
        // A version snapshot before the write lands, so a save that fails or
        // hangs still leaves a recoverable version.
        self.snapshots.maybe_snapshot(&self.settings.history, &tab.editor.doc, cardmirror_core::history::Trigger::Manual);
        // Write to a temp file and rename, so a crash mid-save can't
        // truncate the original.
        let res = crate::persist::write_atomic(&path, &bytes);
        match res {
            Ok(()) => {
                tab.disk_base = crate::disk::baseline_of(&path, &bytes);
                tab.disk = match kept_copy_of {
                    Some(original) => crate::disk::State::KeptCopy { original },
                    None => crate::disk::State::Local,
                };
                tab.path = Some(path.clone());
                tab.format = format;
                tab.title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                tab.editor.dirty = false;
                crate::persist::clear_recovery(tab.uid);
                let title = tab.title.clone();
                self.record_saved(&path, &title, format, false);
                self.say(format!("Saved {title}"), ctx);
                true
            }
            Err(e) => {
                self.problem("Save problem", format!("Couldn't save: {e}"));
                false
            }
        }
    }

    fn close_tab(&mut self, i: usize) {
        crate::persist::clear_recovery(self.tabs[i].uid);
        let uid = self.tabs.remove(i).uid;
        if self.speech == Some(uid) {
            self.speech = None;
        }
        if self.tabs.is_empty() {
            // The last document closed: back to the Home screen.
            self.new_tab();
            self.show_home(false);
        }
        self.active = self.active.min(self.tabs.len() - 1);
    }

    /// Run benchmark: on a copy of the document in front, in its own tab.
    fn start_benchmark(&mut self, ctx: &egui::Context) {
        if self.bench.is_some() {
            return;
        }
        if self.home_open || self.flows.focused(self.win_id) {
            self.say("Open a document first, then run the benchmark.", ctx);
            return;
        }
        self.show_settings = false;
        let back = self.tabs[self.active].uid;
        let doc = Doc { doc_id: None, ..self.tabs[self.active].editor.doc.clone() };
        let id = self.fresh_id();
        let uid = self.next_id;
        self.bench = Some(crate::bench::Bench::new(&doc, self.win_id, uid, back));
        let mut tab = Tab::new(Editor::new(doc, id), None, Format::Cmir, "Benchmark".into(), uid, false);
        // Never saved, and no recovery copy of it.
        tab.follower = true;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    fn bench_tick(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.bench.take_if(|b| b.win == self.win_id) else { return };
        // Closed, or left for another document: the run is over.
        let Some(i) = self.tab_index(b.uid) else { return };
        if self.active != i && !b.done() {
            self.close_tab(i);
            return;
        }
        if b.done() {
            let answer = crate::bench::results_dialog(ctx, &b.results);
            if answer != crate::bench::Answer::Open {
                self.close_tab(i);
                self.active = self.tab_index(b.back).unwrap_or(self.active);
                if answer == crate::bench::Answer::Again {
                    self.start_benchmark(ctx);
                    ctx.request_repaint();
                }
                return;
            }
        } else {
            let shrink = (self.settings.display.body_pt, self.settings.shrink_protects);
            b.tick(&mut self.tabs[i].editor, std::time::Instant::now(), shrink);
            let still = match self.settings.prefs.reduce_motion.as_str() {
                "on" => true,
                "off" => false,
                _ => crate::chrome::os_reduce_motion(),
            };
            b.chip(ctx, still);
            ctx.request_repaint();
        }
        self.tabs[i].editor.dirty = false;
        self.bench = Some(b);
    }

    fn request_close_tab(&mut self, i: usize) {
        if self.tabs[i].collab.is_some() {
            self.confirm_close = Some(CloseRequest::Session(i));
        } else if self.tabs[i].editor.dirty && !self.has_peer_elsewhere(&self.tabs[i]) {
            self.confirm_close = Some(CloseRequest::Tab(i));
        } else {
            self.close_tab(i);
        }
    }

    fn insert_image_file(&mut self, path: &Path, ctx: &egui::Context) {
        match Self::read_picture(path) {
            Ok(img) => self.tabs[self.active].editor.insert_image(img),
            Err(e) => self.say(e, ctx),
        }
    }

    /// Picture files dropped on the window: where the pointer is, or at the
    /// cursor when that isn't in a document.
    fn drop_pictures(&mut self, files: &[PathBuf], ctx: &egui::Context) {
        let (images, errors): (Vec<_>, Vec<_>) = files.iter().map(|p| Self::read_picture(p)).partition(Result::is_ok);
        if let Some(Err(e)) = errors.into_iter().next() {
            self.say(e, ctx);
        }
        let images: Vec<_> = images.into_iter().flatten().collect();
        let pass = ctx.cumulative_pass_nr();
        let over = crate::os::pointer(ctx).and_then(|at| {
            let k = self.tabs.iter().position(|t| t.editor.drawn.is_some_and(|(r, p)| p + 2 >= pass && r.contains(at)))?;
            Some((k, self.tabs[k].editor.pos_at_screen(at, &self.settings.display)))
        });
        let (k, at) = over.unwrap_or_else(|| (self.active, self.tabs[self.active].editor.sel.to()));
        if self.tabs[k].editor.locked() {
            return self.say("That document can't be edited right now", ctx);
        }
        self.focus_uid(self.tabs[k].uid);
        self.tabs[k].editor.insert_images_at(at, images);
        self.tabs[k].editor.request_focus = true;
    }

    pub(crate) fn read_picture(path: &Path) -> Result<cardmirror_core::Image, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ct = cardmirror_core::Image::content_type_for(&name).ok_or(format!("Couldn\u{2019}t read \u{201c}{name}\u{201d} as an image."))?;
        let data = std::fs::read(path).map_err(|e| format!("Couldn\u{2019}t read \u{201c}{name}\u{201d}: {e}"))?;
        Ok(crate::editor::pictures::from_bytes(data, ct))
    }

    pub(crate) fn pick_picture() -> Option<PathBuf> {
        rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff"]).pick_file()
    }

    /// Autosave (5 s after the last edit, like the TS app) and recovery
    /// copies (every 20 s while unsaved), both off the UI thread.
    /// Read a document from its file for a reload (the formats `open_path`
    /// handles; a password-protected or damaged file has to be reopened).
    fn read_doc_file(path: &Path, format: Format) -> Result<(cardmirror_core::Doc, Vec<u8>), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if cardmirror_core::decrypt::is_compound_file(&bytes) {
            return Err("it's password-protected; open it again to enter the password".into());
        }
        let doc = match format {
            Format::Cmir => {
                let f = parse_native(&bytes).map_err(|e| e.to_string())?;
                if !f.report.dropped.is_empty() {
                    return Err("it can't be read in full; open it again to repair it".into());
                }
                if !f.report.whole() {
                    return Err("it has formatting this version of CardMirror Native doesn't know".into());
                }
                f.doc
            }
            Format::Docx => import_docx(&bytes).map_err(|e| e.to_string())?.0,
        };
        Ok((doc, bytes))
    }

    /// Replace tab `idx`'s document with its file (Keep their changes,
    /// Reload From Disk, a clean document following a change).
    fn reload_tab(&mut self, idx: usize) -> Result<(), String> {
        let tab = &self.tabs[idx];
        let Some(path) = tab.path.clone() else { return Err("this document has no file to reload".into()) };
        let (mut doc, bytes) = Self::read_doc_file(&path, tab.format)?;
        let tab = &mut self.tabs[idx];
        // The window's id for the document survives a reload of the same file.
        if doc.doc_id.is_none() {
            doc.doc_id = tab.editor.doc.doc_id.clone();
        }
        tab.editor.reload_from_disk(doc);
        tab.disk_base = crate::disk::baseline_of(&path, &bytes);
        tab.disk = crate::disk::State::Local;
        tab.seen_changes = tab.editor.changes;
        crate::persist::clear_recovery(tab.uid);
        Ok(())
    }

    /// The stat-only poll, and clean documents taking a change saved elsewhere.
    fn watch_disk(&mut self, now: f64) {
        use crate::disk::{State, POLL_SECS, RETRY_SECS, SETTLE_SECS};
        let auto = !self.settings.no_auto_apply_disk;
        let busy = self.settings.reading.timer.visible && self.settings.reading.timer.popped_out;
        for k in 0..self.tabs.len() {
            let tab = &mut self.tabs[k];
            let (Some(path), Some(base)) = (tab.path.clone(), tab.disk_base.clone()) else { continue };
            if tab.follower {
                continue;
            }
            if !tab.saving && now - tab.last_poll >= POLL_SECS {
                tab.last_poll = now;
                if !matches!(tab.disk, State::Changed { .. }) && path.exists() && base.stat_differs(&path) {
                    tab.disk = State::Changed { since: now, apply_at: auto.then_some(now + SETTLE_SECS) };
                }
            }
            let State::Changed { since, apply_at: Some(at) } = tab.disk.clone() else { continue };
            if now < at {
                continue;
            }
            // Waits while read mode or the timer pop-out is up; never touches
            // a document with unsaved edits, linked copies or a co-editing session.
            if tab.editor.read_mode || busy {
                tab.disk = State::Changed { since, apply_at: Some(now + RETRY_SECS) };
                continue;
            }
            if !auto || tab.editor.dirty || !tab.editor.doc.zones.is_empty() || tab.collab.is_some() {
                tab.disk = State::Changed { since, apply_at: None };
                continue;
            }
            // Only the timestamp moved (a sync client's touch): nothing to take.
            if let Ok(bytes) = std::fs::read(&path) {
                if cardmirror_core::history::sha256_hex(&bytes) == base.hash {
                    tab.disk_base = crate::disk::baseline_of(&path, &bytes);
                    tab.disk = State::Local;
                    continue;
                }
            }
            if self.reload_tab(k).is_err() {
                self.tabs[k].disk = State::Changed { since, apply_at: None };
            }
        }
    }

    /// The changed-on-disk pill's choices (`resolveBadgeClick`).
    fn disk_prompt_window(&mut self, ctx: &egui::Context) {
        use crate::disk::State;
        let Some(uid) = self.disk_prompt else { return };
        let Some(idx) = self.tabs.iter().position(|t| t.uid == uid) else {
            self.disk_prompt = None;
            return;
        };
        let tab = &self.tabs[idx];
        let state = tab.disk.clone();
        let name = tab.title.clone();
        let hosting = tab.collab.is_some();
        let dirty = tab.editor.dirty;
        #[derive(PartialEq)]
        enum Pick {
            Close,
            Compare,
            Theirs,
            Mine,
            Both,
            Original,
            CompareOriginal,
            Reveal,
        }
        let mut cards: Vec<(Pick, &str, String)> = Vec::new();
        let (question, detail) = match &state {
            State::Changed { .. } => {
                cards.push((Pick::Compare, "See what changed", "Compare their version on disk with yours, line by line. Nothing changes.".into()));
                if !hosting {
                    cards.push((Pick::Theirs, "Keep their changes", format!("Load their changes from disk. {}", if dirty { "Discards your unsaved changes." } else { "You have no unsaved changes." })));
                }
                cards.push((Pick::Mine, "Keep my changes", "Overwrite their changes with your version.".into()));
                cards.push((Pick::Both, "Keep both", "Saves a conflicted copy in the same folder.".into()));
                (
                    format!("“{name}” was changed by another device or program while you were editing it."),
                    if hosting { "Keeping their changes is unavailable while you host a co-editing session — end the session first." } else { "" },
                )
            }
            State::KeptCopy { original } => {
                let o = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                cards.push((Pick::Original, "Open the original", "In another tab, alongside this copy.".into()));
                cards.push((Pick::CompareOriginal, "Compare with the original", "See the differences line by line, or merge the two into a new file. Nothing changes.".into()));
                cards.push((Pick::Reveal, "Reveal in folder", "Show both files in your file manager.".into()));
                (format!("You are editing a conflicted copy of “{o}”."), "")
            }
            State::Local => {
                self.disk_prompt = None;
                return;
            }
        };
        let shown: Vec<(&str, &str)> = cards.iter().map(|(_, t, d)| (*t, d.as_str())).collect();
        let pick = match crate::chrome::ask(ctx, "disk", &question, detail, &shown, "Cancel") {
            None => return,
            Some(None) => Pick::Close,
            Some(Some(i)) => cards.swap_remove(i).0,
        };
        self.disk_prompt = None;
        let path = self.tabs[idx].path.clone().unwrap_or_default();
        let live = self.tabs[idx].editor.doc.clone();
        let compare_with = |this: &mut App, file: &Path, other_label: String, mine_label: String| match Self::read_doc_file(file, Format::of(file)) {
            Ok((doc, _)) => this.compare.compare_docs((other_label, file.to_path_buf(), doc), (mine_label, path.clone(), live.clone())),
            Err(e) => this.status = Some((format!("Couldn't read {}: {e}", file.display()), f64::MAX)),
        };
        match pick {
            Pick::Compare => compare_with(self, &path, format!("{name} (on disk)"), format!("{name} (your version)")),
            Pick::Theirs => {
                if let Err(e) = self.reload_tab(idx) {
                    self.notice(notices::Level::Error, "Reload problem", &format!("Couldn't read {name}: {e}"), "reload", None);
                }
            }
            Pick::Mine => {
                self.save_to_inner(idx, path, true, ctx);
            }
            Pick::Both => {
                self.save_to(idx, path, ctx);
            }
            Pick::Original => {
                if let State::KeptCopy { original } = state {
                    self.open_path(&original);
                }
            }
            Pick::CompareOriginal => {
                if let State::KeptCopy { original } = &state {
                    let o = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    compare_with(self, original, format!("{o} (original)"), format!("{name} (this copy)"));
                }
            }
            Pick::Reveal => {
                if let Some(d) = path.parent() {
                    ctx.open_url(egui::OpenUrl::new_tab(format!("file://{}", d.display())));
                }
            }
            Pick::Close => {}
        }
    }

    /// Reload From Disk: the document as its file has it.
    fn reload_from_disk_cmd(&mut self, ctx: &egui::Context) {
        let idx = self.active;
        let tab = &self.tabs[idx];
        if tab.path.is_none() {
            return self.say("This document hasn't been saved, so there's no file to reload.", ctx);
        }
        if tab.collab.is_some() {
            return self.say("End the co-editing session before reloading this document.", ctx);
        }
        if tab.editor.dirty {
            self.confirm_reload = Some(tab.uid);
            return;
        }
        self.do_reload(idx, ctx);
    }

    fn do_reload(&mut self, idx: usize, ctx: &egui::Context) {
        let name = self.tabs[idx].title.clone();
        match self.reload_tab(idx) {
            Ok(()) => self.say(format!("Reloaded {name} from disk."), ctx),
            Err(e) => self.notice(notices::Level::Error, "Reload problem", &format!("Couldn't read {name}: {e}"), "reload", None),
        }
    }

    fn confirm_reload_window(&mut self, ctx: &egui::Context) {
        let Some(uid) = self.confirm_reload else { return };
        let Some(idx) = self.tabs.iter().position(|t| t.uid == uid) else {
            self.confirm_reload = None;
            return;
        };
        let question = format!("Reload “{}” from disk?", self.tabs[idx].title);
        let go = crate::chrome::confirm(ctx, "confirm-reload", &question, "Your unsaved changes will be lost.", "Reload", "Cancel");
        if let Some(g) = go {
            self.confirm_reload = None;
            if g {
                self.do_reload(idx, ctx);
            }
        }
    }

    fn background_saves(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.watch_disk(now);
        self.schedule_saves(now, self.recovery_due, ctx);
        if self.recovery_due {
            self.downfile_recovery();
        }
    }

    /// Finished background saves, for tabs in any window.
    fn job_results(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let scope = self.settings.file_search.clone();
        self.file_index.ensure(&scope, now, false, ctx);
        while let Ok(r) = self.jobs.rx.try_recv() {
            let mut failed = None;
            let mut saved = None;
            let Some(tab) = self.tab_by_uid_mut(r.tab_uid) else { continue };
            if let Some((p, base, copy)) = r.saved {
                tab.disk_base = base;
                if copy {
                    if let Some(original) = tab.path.replace(p.clone()) {
                        tab.disk = crate::disk::State::KeptCopy { original };
                    }
                    tab.title = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                } else if matches!(tab.disk, crate::disk::State::Changed { .. }) {
                    tab.disk = crate::disk::State::Local;
                }
            }
            match (r.kind, r.result) {
                (crate::persist::JobKind::Autosave, Ok(())) => {
                    tab.saving = false;
                    saved = tab.path.clone().map(|p| (p, tab.title.clone(), tab.format));
                    if tab.editor.changes == r.changes {
                        tab.editor.dirty = false;
                        crate::persist::clear_recovery(tab.uid);
                    }
                }
                (crate::persist::JobKind::Autosave, Err(e)) => {
                    tab.saving = false;
                    tab.autosave = false;
                    // Save As is offered where it is the way out: the file is gone.
                    let gone = tab.path.as_ref().is_some_and(|p| !p.exists());
                    let why = if gone { "it no longer exists at its saved location. Use Save As to pick a new one.".to_string() } else { e.to_string() };
                    failed = Some((format!("Autosave failed for \u{201c}{}\u{201d}, so it's off for this document: {why}", tab.title), gone.then_some(("Save As\u{2026}", notices::Act::SaveAs(tab.uid)))));
                }
                (crate::persist::JobKind::Recovery, _) => {}
            }
            if let Some((p, title, format)) = saved {
                self.record_saved(&p, &title, format, true);
            }
            if let Some((msg, act)) = failed {
                self.notice(notices::Level::Error, "Autosave problem", &msg, "autosave", act);
            }
        }
    }

    /// Autosaves and recovery copies due for the drawn window's tabs.
    fn schedule_saves(&mut self, now: f64, recovery_due: bool, ctx: &egui::Context) {
        for tab in &mut self.tabs {
            if tab.editor.changes != tab.seen_changes {
                tab.seen_changes = tab.editor.changes;
                tab.last_change = now;
            }
            if !tab.follower && tab.autosave && tab.editor.dirty && !tab.saving && now - tab.last_change > 5.0 {
                if let Some(path) = tab.path.clone() {
                    tab.saving = true;
                    self.snapshots.maybe_snapshot(&self.settings.history, &tab.editor.doc, cardmirror_core::history::Trigger::Auto);
                    let font = self.settings.export_font.clone();
                    let user = crate::disk::copy_user_name(&self.settings.user_name);
                    self.jobs.autosave(tab.uid, tab.editor.changes, tab.editor.doc.clone(), path, tab.format, font, tab.disk_base.clone(), user, ctx.clone());
                }
            }
            if !tab.follower && recovery_due && tab.editor.dirty && tab.recovery_changes != tab.editor.changes {
                tab.recovery_changes = tab.editor.changes;
                self.jobs.recovery(tab.uid, tab.editor.changes, tab.editor.doc.clone(), tab.path.clone(), tab.title.clone());
            }
        }
        if self.tabs.iter().any(|t| t.editor.dirty) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn open_qc_add(&mut self, ctx: &egui::Context) {
        let e = &mut self.tabs[self.active].editor;
        let paras = e.capture();
        if paras.is_empty() || paras.iter().all(|p| p.is_empty() && p.kind != Kind::Raw) {
            self.say("Select something, or put the cursor in a card or section, to make a quick card.", ctx);
            return;
        }
        self.qc_add = Some(prompts::QcAdd::new(e.heading_text(), paras));
    }

    /// The tags whose quick cards Search Everything offers.
    fn toggle_qc_tags(&mut self, ctx: &egui::Context) {
        if self.qc_tags.is_some() {
            return self.close_active_tags(ctx);
        }
        self.qc.refresh();
        let at = ctx.data(|d| d.get_temp::<egui::Pos2>(egui::Id::new("qc-tag-button"))).unwrap_or_else(|| ctx.screen_rect().center_top() + egui::vec2(-120.0, 90.0));
        self.qc_tags = Some((at, String::new()));
    }

    /// "Add Quick Card from File": pick the file, then a header in it.
    fn pick_qc_file(&mut self, ctx: &egui::Context) {
        self.open_palette(ctx);
        self.palette.show_pick(crate::palette::Pick::QuickCard);
    }

    fn qc_file_pick_ui(&mut self, ctx: &egui::Context) {
        let Some(pick) = self.qc_file_pick.as_mut() else { return };
        let mut open = true;
        let mut chosen: Option<usize> = pick.chosen;
        let file = pick.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if chosen.is_none() {
            (chosen, open) = crate::dlg::bulk(ctx, "qc-file-pick", &format!("Quick card from {file}"), 480.0, |ui| {
                crate::dlg::blurb(ui, "Choose the header. The quick card points at it and inserts whatever is under it at the time.");
                crate::dlg::heading_picker(ui, &pick.source, &mut pick.filter, |_| true)
            });
        }
        if let Some(h) = chosen {
            let pick = self.qc_file_pick.take().unwrap();
            let paras = crate::quick_cards::section_with_heading(&pick.source, h);
            let hp = &pick.source.paras[h];
            let text = hp.text().trim().to_string();
            let link = crate::quick_cards::Link {
                path: pick.path.to_string_lossy().into_owned(),
                file_name: pick.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                heading_id: hp.id.clone().unwrap_or_default(),
                heading_text: text.clone(),
                heading_type: crate::quick_cards::kind_name(hp.kind).to_string(),
                stamp: None,
            };
            let is_docx = pick.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
            let docx = is_docx.then(|| pick.src_paras.iter().find(|(i, _)| *i == h).map(|&(_, n)| (pick.bytes.clone(), n, text.clone()))).flatten();
            // A Word header that can't be anchored has no permanent id: find it by text.
            let mut link = link;
            if is_docx && docx.is_none() {
                link.heading_id.clear();
            }
            self.qc.refresh();
            self.qc_add = Some(prompts::QcAdd::new(text, paras));
            self.qc_add_link = Some(QcPendingLink { link, docx });
        } else if !open {
            self.qc_file_pick = None;
        }
    }

    fn quick_card_windows(&mut self, ctx: &egui::Context) {
        use crate::quick_cards::QuickCard;
        // ---- Add ----
        if self.qc_add_ui(ctx) {
            if let Some(add) = self.qc_add.as_mut() {
                // A tag still being typed counts.
                let typed = std::mem::take(&mut add.typing);
                add.commit(&typed);
                let (name, t) = (add.name.clone(), add.tags.clone());
                if name.trim().is_empty() {
                    add.error = Some("Give the quick card a name.".into());
                } else if self.qc.is_duplicate(&name, &t, None) {
                    add.error = Some(if t.is_empty() {
                        format!("A quick card named “{}” (no tags) already exists — add a tag to keep both.", name.trim())
                    } else {
                        format!("A quick card named “{}” with those tags already exists.", name.trim())
                    });
                } else {
                    let src = self.tabs[self.active].path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut card = QuickCard::new(&name, t, &add.paras, &src, "");
                    let label = card.name.clone();
                    if let Some(pl) = self.qc_add_link.take() {
                        card.source_name = String::new();
                        card.set_link(&pl.link);
                        self.qc_add = None;
                        // A Word file has no permanent header ids: give this header one.
                        let anchored = pl.docx.as_ref().map(|(bytes, src, text)| cardmirror_core::anchor_docx::ensure_heading_anchor(bytes, *src, &pl.link.heading_id, text));
                        let mut keep = Some(card);
                        match anchored {
                            Some(Ok(a)) if a.added => {
                                self.zone_anchor = Some(AnchorAsk { heading: a.heading_id, path: PathBuf::from(&pl.link.path), bytes: a.bytes, error: None, then: AnchorThen::Card(Box::new(keep.take().unwrap())) });
                            }
                            Some(other) => {
                                let id = other.map(|a| a.heading_id).unwrap_or_default();
                                let mut c = keep.take().unwrap();
                                if let Some(mut l) = c.link() {
                                    l.heading_id = id;
                                    c.set_link(&l);
                                }
                                keep = Some(c);
                            }
                            None => {}
                        }
                        if let Some(c) = keep {
                            self.qc.update(|cards| cards.push(c));
                            self.status = Some((format!("Added quick card \"{label}\""), ctx.input(|i| i.time) + 4.0));
                        }
                    } else {
                        self.qc.update(|cards| cards.push(card));
                        self.qc_add = None;
                        self.status = Some((format!("Added quick card \"{label}\""), ctx.input(|i| i.time) + 4.0));
                    }
                }
            }
        }
        self.qc_file_pick_ui(ctx);
        self.active_tags_popup(ctx);
        self.manage_quick_cards(ctx);
    }

    fn open_cut_panel(&mut self, ctx: &egui::Context) {
        if self.cut_running.is_some() {
            self.say("A card is already being cut.", ctx);
            return;
        }
        // `cardCutterReadTimeSec`: the read length the panel opens with (0 = Efficient).
        let secs = self.settings.prefs.cut_read_secs;
        self.cut_panel = Some((String::new(), if secs == 0 { String::new() } else { secs.to_string() }));
    }

    fn start_cut(&mut self, intent: String, read_secs: Option<u32>, ctx: &egui::Context) {
        if crate::round::active() {
            return self.say(cardmirror_core::round_mode::AI_MESSAGE, ctx);
        }
        let cfg = self.ai_config();
        if cfg.active_key().is_empty() {
            self.say("Set an API key in Settings to use the card cutter.", ctx);
            return;
        }
        let path = if self.settings.card_cutter_engine_path.trim().is_empty() {
            // Same place the Electron app looks: {userData}/plugins/cardcutter.global.js.
            crate::shared::electron_dir().map(|d| d.join("plugins").join("cardcutter.global.js"))
        } else {
            Some(PathBuf::from(self.settings.card_cutter_engine_path.trim()))
        };
        let Some(src) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) else {
            self.say("Card-cutter engine not loaded. Pick the engine file in Settings → Card cutter.", ctx);
            return;
        };
        let tab = &self.tabs[self.active];
        let Some(f) = crate::cutter::focused_card(&tab.editor.doc, tab.editor.sel.head.para) else {
            self.say("Put the cursor in a card with body text first.", ctx);
            return;
        };
        if f.has_highlight {
            self.say("This card is already highlighted.", ctx);
            return;
        }
        // Words read per minute for the read-time cap (TS `readerWpm` default).
        let wpm = 280.0;
        let opts = crate::cutter::CutOptions {
            target_words: read_secs.map(|s| ((s as f64 * wpm / 60.0).round() as u32).max(15)),
            emphasis_style: self.settings.card_cutter_emphasis.clone(),
            role: "block".into(),
            context: {
                let start = f.body.first().map_or(tab.editor.sel.head.para, |&b| b).min(tab.editor.doc.paras.len() - 1);
                let start = (0..=start).rev().find(|&i| matches!(tab.editor.doc.paras[i].kind, Kind::Tag | Kind::Analytic)).unwrap_or(start);
                let notes = tab.editor.doc.doc_id.as_deref().map(|d| self.learn.store.notes_for_doc(d)).unwrap_or_default();
                Some(crate::cutter::build_context(&tab.editor.doc, start, &f.card.section, &notes)).filter(|c| !c.is_empty())
            },
            intent: (!intent.trim().is_empty()).then(|| intent.trim().to_string()),
            // Anthropic keeps the engine's own default; the other providers use the model set in Settings → AI.
            model: if cfg.provider == cardmirror_core::llm::Provider::Anthropic && self.settings.ai_model.trim().is_empty() && self.settings.ai.model_override.trim().is_empty() {
                "claude-sonnet-4-6".into()
            } else {
                cfg.resolve_model()
            },
        };
        self.next_id += 1;
        let job = self.next_id;
        self.cut_running = Some((job, tab.uid, f.clone(), "starting".into()));
        crate::cutter::spawn_cut(job, src, f, opts, crate::cutter::via(cfg), self.cut_tx.clone(), ctx.clone());
    }

    fn card_cutter(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.cut_rx.try_recv() {
            match ev {
                crate::cutter::CutEvent::Stage(job, s) => {
                    if let Some(r) = self.cut_running.as_mut().filter(|r| r.0 == job) {
                        r.3 = crate::cutter::stage_label(&s).to_string();
                    }
                }
                crate::cutter::CutEvent::Done(job, res) => {
                    let Some((j, uid, f, _)) = self.cut_running.take() else { continue };
                    if j != job {
                        continue;
                    }
                    let Some(tab) = self.tabs.iter_mut().find(|t| t.uid == uid) else { continue };
                    match res {
                        Ok(r) => {
                            let layers: Option<Vec<&str>> = f.has_underline.then(|| if f.has_emphasis { vec!["hl"] } else { vec!["em", "hl"] });
                            let color = crate::cutter::highlight_color(&tab.editor.doc, &self.settings.display.highlight);
                            let ok = tab.editor.apply_cut(&f, &r.spans, layers.as_deref(), &color);
                            for w in &r.warnings {
                                eprintln!("[cardcutter] {w}");
                            }
                            let msg = if !ok {
                                "The card changed while cutting, so the cut wasn't applied.".to_string()
                            } else if f.has_underline {
                                format!("Card highlighted ({} words read). Ctrl+Z to undo.", r.read_words)
                            } else {
                                format!("Card cut ({} words read). Ctrl+Z to undo.", r.read_words)
                            };
                            self.say(msg, ctx);
                        }
                        Err(e) => self.problem("Card cut failed", e.to_string()),
                    }
                }
            }
        }
        if let Some((_, _, f, stage)) = &self.cut_running {
            let label: String = f.card.tag.chars().take(40).collect();
            let t = crate::chrome::tokens(ctx);
            egui::Area::new(Id::new("cut-pill")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0]).show(ctx, |ui| {
                egui::Frame::new().fill(t.bg).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(18).shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(60) }).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(15.0).color(t.accent));
                        ui.label(RichText::new(format!("Card cutter is {stage}… ({label})")).size(13.6).color(t.text));
                    });
                });
            });
        }
        if let Some((intent, secs)) = self.cut_panel.as_mut() {
            let open;
            let mut go = false;
            ((), open) = crate::dlg::form(ctx, "cut-card", "Cut Card", 440.0, |ui| {
                crate::dlg::label(ui, "What is this cut for? (optional)");
                crate::dlg::area(ui, intent, "e.g. 1AC impact card, read the warrant", 2);
                crate::dlg::label(ui, "Read time cap (seconds, optional)");
                crate::dlg::input(ui, secs, "No cap", 120.0);
                ui.add_space(4.0);
                go = crate::dlg::primary(ui, "Cut card", true, true).clicked();
            });
            if go {
                let (i, s) = (intent.clone(), secs.trim().parse::<u32>().ok());
                self.cut_panel = None;
                self.start_cut(i, s, ctx);
            } else if !open {
                self.cut_panel = None;
            }
        }
    }

    fn pick_zone_source(&mut self, ctx: &egui::Context, from_file: bool) {
        if self.tabs[self.active].path.is_none() && from_file {
            self.say("Save this document first: a linked copy stores where its source is relative to it.", ctx);
            return;
        }
        if !from_file {
            let source = self.tabs[self.active].editor.doc.clone();
            self.zone_pick = Some(ZonePick { source, src_paras: Vec::new(), bytes: Vec::new(), path: None, filter: String::new(), live: false, chosen: None });
            return;
        }
        self.open_palette(ctx);
        self.palette.show_pick(crate::palette::Pick::LinkedCopy);
    }

    /// A linked-copy source file: its document, where its paragraphs came from
    /// (Word only) and its bytes.
    fn read_source(p: &std::path::Path) -> Result<(Doc, Vec<(usize, u32)>, Vec<u8>), String> {
        crate::quick_cards::read_doc_file(p)
    }

    /// Read a zone's source: this document, or its .cmir file.
    fn zone_source(&self, tab: usize, z: &cardmirror_core::Zone) -> Result<(Doc, Option<String>), String> {
        if z.in_doc() {
            return Ok((self.tabs[tab].editor.doc.clone(), None));
        }
        let path = cardmirror_core::zones::resolve_source(self.tabs[tab].path.as_deref(), z, &self.settings.file_search.roots).ok_or("the source file wasn't found")?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        // An open tab's live copy wins over the file on disk.
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(path.as_path())) {
            return Ok((t.editor.doc.clone(), name));
        }
        Ok((Self::read_source(&path)?.0, name))
    }

    /// Divergence / missing-source check for every linked copy in a tab
    /// (`checkAllZoneDivergence`).
    fn check_zones(&mut self, tab: usize) {
        self.check_zones_scoped(tab, false);
    }

    /// `in_doc_only`: re-read just the copies of this document (cheap, run
    /// after edits); other copies keep their last verdict.
    fn check_zones_scoped(&mut self, tab: usize, in_doc_only: bool) {
        let zones = self.tabs[tab].editor.doc.zones.clone();
        let mut status = if in_doc_only { self.tabs[tab].editor.zone_status.clone() } else { std::collections::HashMap::new() };
        for z in &zones {
            if in_doc_only && !z.in_doc() {
                continue;
            }
            let st = match self.zone_source(tab, z) {
                Ok((src, _)) => match src.extract_section(&z.source_heading_id) {
                    Some((sec, _, _)) => crate::editor::ZoneStatus { diverged: self.tabs[tab].editor.doc.zone_diverged(z.id, &sec), missing: false },
                    None => crate::editor::ZoneStatus { diverged: false, missing: true },
                },
                Err(_) => crate::editor::ZoneStatus { diverged: false, missing: true },
            };
            status.insert(z.id, st);
        }
        self.tabs[tab].editor.zone_status = status;
    }

    fn refresh_zone(&mut self, id: u32, ctx: &egui::Context) {
        let tab = self.active;
        let Some(z) = self.tabs[tab].editor.doc.zone(id).cloned() else { return };
        match self.zone_source(tab, &z) {
            Ok((src, name)) => {
                if let Err(e) = self.tabs[tab].editor.refresh_zone(id, &src, name.as_deref()) {
                    self.say(format!("Couldn't refresh: {e}"), ctx);
                } else {
                    self.say("Linked copy refreshed. Ctrl+Z to undo.", ctx);
                }
            }
            Err(e) => self.say(format!("Couldn't refresh: {e}"), ctx),
        }
    }

    fn refresh_all_zones(&mut self, ctx: &egui::Context) {
        let ids: Vec<u32> = self.tabs[self.active].editor.doc.zones.iter().map(|z| z.id).collect();
        let (mut ok, mut failed) = (0, 0);
        for id in ids {
            let Some(z) = self.tabs[self.active].editor.doc.zone(id).cloned() else { continue };
            match self.zone_source(self.active, &z) {
                Ok((src, name)) if self.tabs[self.active].editor.refresh_zone(id, &src, name.as_deref()).is_ok() => ok += 1,
                _ => failed += 1,
            }
        }
        self.say(format!("Refreshed {ok} linked cop{}{}", if ok == 1 { "y" } else { "ies" }, if failed > 0 { format!(", {failed} couldn't be refreshed") } else { String::new() }), ctx);
    }

    fn zone_windows(&mut self, ctx: &egui::Context) {
        // Header buttons clicked in the editor.
        if let Some(act) = self.tabs[self.active].editor.zone_action.take() {
            match act {
                crate::editor::ZoneAction::Refresh(id) => {
                    let edited = self.tabs[self.active].editor.doc.zone_edited(id);
                    self.refresh_zone(id, ctx);
                    if edited {
                        self.say("Linked copy refreshed; your local edits were replaced (Ctrl+Z brings them back).", ctx);
                    }
                }
                crate::editor::ZoneAction::Detach(id) => self.tabs[self.active].editor.detach_zone(id),
                crate::editor::ZoneAction::Delete(id) => self.tabs[self.active].editor.delete_zone(id),
                crate::editor::ZoneAction::CheckUpdates(id) => {
                    self.check_zones(self.active);
                    let st = self.tabs[self.active].editor.zone_status.get(&id).copied().unwrap_or_default();
                    self.say(if st.missing { "The source file wasn\u{2019}t found." } else if st.diverged { "The source has new content. Refresh to update." } else { "Up to date with the source." }, ctx);
                }
                crate::editor::ZoneAction::RePick(id) => {
                    if let Some(f) = rfd::FileDialog::new().add_filter("Documents", &["docx", "cmir"]).pick_file() {
                        let e = &mut self.tabs[self.active].editor;
                        if let Some(z) = e.doc.zones.iter_mut().find(|z| z.id == id) {
                            z.source_abs = f.to_string_lossy().into_owned();
                            z.source_ref = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        }
                        e.dirty = true;
                        self.refresh_zone(id, ctx);
                    }
                }
                crate::editor::ZoneAction::OpenSource(id) => {
                    let Some(z) = self.tabs[self.active].editor.doc.zone(id).cloned() else { return };
                    if z.in_doc() {
                        let e = &mut self.tabs[self.active].editor;
                        if let Some(h) = e.doc.paras.iter().position(|p| p.id.as_deref() == Some(z.source_heading_id.as_str())) {
                            e.jump_to(h);
                        }
                    } else if let Some(p) = cardmirror_core::zones::resolve_source(self.tabs[self.active].path.as_deref(), &z, &self.settings.file_search.roots) {
                        self.open_path(&p);
                        let e = &mut self.tabs[self.active].editor;
                        if let Some(h) = e.doc.paras.iter().position(|p| p.id.as_deref() == Some(z.source_heading_id.as_str())) {
                            e.jump_to(h);
                        }
                    } else {
                        self.say("The source file wasn't found.", ctx);
                    }
                }
            }
        }
        self.anchor_ask_ui(ctx);
        // Heading picker.
        let Some(pick) = self.zone_pick.as_mut() else { return };
        let mut open = true;
        let mut chosen: Option<String> = pick.chosen.and_then(|p| pick.source.paras.get(p)).and_then(|p| p.id.clone());
        let title = match &pick.path {
            Some(p) => format!("Linked copy from {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            None => "Linked copy from this document".to_string(),
        };
        if chosen.is_none() {
            let (at, o) = crate::dlg::bulk(ctx, "zone-pick", &title, 480.0, |ui| {
                crate::dlg::blurb(ui, "Choose the section to copy. It stays linked: refresh it when the source changes.");
                crate::dlg::heading_picker(ui, &pick.source, &mut pick.filter, |p| pick.source.paras[p].id.is_some())
            });
            open = o;
            chosen = at.and_then(|p| pick.source.paras[p].id.clone());
        }
        if let Some(h) = chosen {
            let pick = self.zone_pick.take().unwrap();
            let doc_path = self.tabs[self.active].path.clone();
            let roots = self.settings.file_search.roots.clone();
            let (sref, base, abs, name) = match &pick.path {
                None => (cardmirror_core::SELF_SOURCE_REF.to_string(), "doc", String::new(), String::new()),
                Some(p) => {
                    // Root-relative when both files are under one File search folder.
                    let rel = doc_path.as_ref().and_then(|d| cardmirror_core::zones::choose_source_ref(&d.to_string_lossy(), &p.to_string_lossy(), &roots));
                    match rel {
                        Some((r, b)) => (r, b, p.to_string_lossy().into_owned(), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                        None => {
                            self.say("The source is on another drive, so it can't be linked relative to this document.", ctx);
                            return;
                        }
                    }
                }
            };
            // A Word source can only refresh if the heading carries a bookmark.
            if let Some(path) = pick.path.clone().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"))) {
                let Some(si) = pick.source.paras.iter().position(|p| p.id.as_deref() == Some(h.as_str())) else { return };
                let Some(&(_, src)) = pick.src_paras.iter().find(|(i, _)| *i == si) else {
                    self.say("This Word heading can't be tracked for live updates. Save the source as .cmir.", ctx);
                    return;
                };
                match cardmirror_core::anchor_docx::ensure_heading_anchor(&pick.bytes, src, &h, &pick.source.paras[si].text()) {
                    Err(e) => {
                        self.say(e.to_string(), ctx);
                        return;
                    }
                    Ok(a) if a.added => {
                        self.zone_anchor = Some(AnchorAsk { heading: a.heading_id, path, bytes: a.bytes, error: None, then: AnchorThen::Zone { source: pick.source, sref, base, abs, name, live: pick.live } });
                        return;
                    }
                    Ok(_) => {}
                }
            }
            self.finish_zone_insert(&pick.source, &h, &sref, base, &abs, &name, pick.live, ctx);
        } else if !open {
            self.zone_pick = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_zone_insert(&mut self, source: &Doc, h: &str, sref: &str, base: &str, abs: &str, name: &str, live: bool, ctx: &egui::Context) {
        if let Err(e) = self.tabs[self.active].editor.insert_zone(source, h, sref, base, abs, name, live) {
            self.say(format!("Couldn't insert the linked copy: {e}"), ctx);
        }
    }

    /// "Add a live-update anchor to this Word file?" and the write.
    fn anchor_ask_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.zone_anchor.as_mut() else { return };
        let file = ask.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (mut go, mut cancel) = (false, false);
        let msg = "This writes a small bookmark to the Word file so this section can be refreshed later. Nothing else in the file changes.";
        let msg = match &ask.error {
            Some(e) => format!("{msg}\n\n{e}"),
            None => msg.to_string(),
        };
        match crate::chrome::confirm(ctx, "zone-anchor", &format!("Add a live-update anchor to \u{201c}{file}\u{201d}?"), &msg, if ask.error.is_some() { "Retry" } else { "Add anchor" }, "Cancel") {
            Some(true) => go = true,
            Some(false) => cancel = true,
            None => {}
        }
        if cancel {
            let a = self.zone_anchor.take().unwrap();
            match a.then {
                AnchorThen::Zone { .. } => self.say("Linked copy not created. The Word file was left unchanged.", ctx),
                // The card still saves; it finds the header by its text.
                AnchorThen::Card(mut card) => {
                    if let Some(mut l) = card.link() {
                        l.heading_id.clear();
                        card.set_link(&l);
                    }
                    let name = card.name.clone();
                    self.qc.update(|cards| cards.push(*card));
                    self.say(format!("Saved quick card \"{name}\". The Word file was left unchanged, so it will find the header by its text."), ctx);
                }
            }
        } else if go {
            let ask = self.zone_anchor.as_mut().unwrap();
            match crate::persist::write_atomic(&ask.path, &ask.bytes) {
                Ok(()) => {
                    let a = self.zone_anchor.take().unwrap();
                    match a.then {
                        AnchorThen::Zone { source, sref, base, abs, name, live } => self.finish_zone_insert(&source, &a.heading, &sref, base, &abs, &name, live, ctx),
                        AnchorThen::Card(mut card) => {
                            if let Some(mut l) = card.link() {
                                l.heading_id = a.heading.clone();
                                card.set_link(&l);
                            }
                            let name = card.name.clone();
                            self.qc.update(|cards| cards.push(*card));
                            self.say(format!("Saved quick card \"{name}\"."), ctx);
                        }
                    }
                }
                Err(_) => ask.error = Some("Couldn't write to the Word file. It may be read-only or open in Word. Close it there and retry.".into()),
            }
        }
    }

    // ---------- multi-pane workspace (src/editor/multi-pane-shell.ts) ----------

    /// Keep slot bookkeeping consistent: every tab has a slot (new ones go to
    /// the focused slot), each slot shows one of its own documents, and the
    /// active tab is the focused slot's document.
    fn sync_slots(&mut self) {
        let live: Vec<u64> = self.tabs.iter().map(|t| t.uid).collect();
        self.slot_of.retain(|u, _| live.contains(u));
        let active_uid = self.tabs[self.active].uid;
        for t in &self.tabs {
            self.slot_of.entry(t.uid).or_insert(self.focused_slot);
        }
        // Whatever became active (opened, recovered, picked) shows in its slot.
        let s = self.slot_of[&active_uid];
        self.slot_active[s] = Some(active_uid);
        self.focused_slot = s;
        for slot in 0..3 {
            let ok = self.slot_active[slot].is_some_and(|u| self.slot_of.get(&u) == Some(&slot));
            if !ok {
                self.slot_active[slot] = self.tabs.iter().rev().find(|t| self.slot_of.get(&t.uid) == Some(&slot)).map(|t| t.uid);
            }
        }
    }

    fn tab_index(&self, uid: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    fn focus_uid(&mut self, uid: u64) {
        if let Some(i) = self.tab_index(uid) {
            self.active = i;
            let s = self.slot_of.get(&uid).copied().unwrap_or(self.focused_slot);
            self.focused_slot = s;
            self.slot_active[s] = Some(uid);
        }
    }

    /// Slots that hold at least one document, in order.
    fn active_slots(&self) -> Vec<usize> {
        let held: Vec<usize> = (0..3).filter(|s| self.slot_active[*s].is_some()).collect();
        // Expanded: just that pane (`applyExpandedState`).
        if let Some(e) = self.slot_expanded.filter(|e| held.contains(e)) {
            return vec![e];
        }
        // A pane hidden with Hide Slot stays out until it is focused or revealed.
        let shown: Vec<usize> = held.iter().copied().filter(|s| !self.slot_hidden[*s]).collect();
        if shown.is_empty() { held } else { shown }
    }

    /// `focusSlotN`: focus slot `idx` if it holds a document. A hidden slot
    /// comes back; with another slot expanded, the expansion moves to it.
    fn focus_slot_index(&mut self, idx: usize) {
        if self.slot_active[idx].is_none() {
            return;
        }
        self.slot_hidden[idx] = false;
        if self.slot_expanded.is_some_and(|e| e != idx) {
            self.slot_expanded = Some(idx);
        }
        if let Some(u) = self.slot_active[idx] {
            self.focus_uid(u);
            if let Some(i) = self.tab_index(u) {
                self.tabs[i].editor.request_focus = true;
            }
        }
    }

    /// `sendDocToSlotN`: move the focused slot's visible document to slot `idx`.
    fn send_doc_to_slot(&mut self, idx: usize) {
        if self.focused_slot == idx {
            return;
        }
        let Some(uid) = self.slot_active[self.focused_slot] else { return };
        self.slot_of.insert(uid, idx);
        self.slot_active[idx] = Some(uid);
        self.slot_hidden[idx] = false;
        self.focus_uid(uid);
        self.sync_slots();
        if let Some(i) = self.tab_index(uid) {
            self.tabs[i].editor.request_focus = true;
        }
    }

    /// `hideSlot`: hide the focused pane (not the only one showing).
    fn hide_focused_slot(&mut self, ctx: &egui::Context) {
        let f = self.focused_slot;
        if self.slot_active[f].is_none() || self.slot_hidden[f] {
            return;
        }
        self.slot_expanded = None;
        let others: Vec<usize> = (0..3).filter(|s| *s != f && self.slot_active[*s].is_some() && !self.slot_hidden[*s]).collect();
        let Some(&next) = others.first() else {
            self.say("Can't hide the only slot that's showing.", ctx);
            return;
        };
        self.slot_hidden[f] = true;
        self.focus_slot_index(next);
    }

    /// `toggleSlotExpand`: fill the workspace with the focused pane, or restore.
    fn toggle_slot_expand(&mut self) {
        if self.slot_expanded.is_some() {
            self.slot_expanded = None;
        } else if self.slot_active[self.focused_slot].is_some() {
            self.slot_expanded = Some(self.focused_slot);
        }
    }

    fn workspace_panes(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let slots = self.active_slots();
        self.pane_rects = [None; 3];
        // Empty panes open a little while a document is dragged.
        let gaps = self.drag_gaps();
        let now = ui.input(|i| i.time);
        let n = slots.len().max(1);
        let display = self.settings.display.clone();
        let gap_w = docdrag::gap_width(ui.available_width());
        let total_w = ui.available_width() - gap_w * gaps.len() as f32;
        let h = ui.available_height();
        let gap = 0.0;
        let wide = n == 3 && self.settings.wide_layout;
        // Wide-scroll: two full panes, and a sliver of the third at one edge.
        let peek = 48.0_f32.min(total_w * 0.1);
        if wide {
            let f = slots.iter().position(|s| *s == self.focused_slot).unwrap_or(0);
            if f < self.wide_first {
                self.wide_first = f;
            } else if f > self.wide_first + 1 {
                self.wide_first = f - 1;
            }
        }
        let pane_w = if wide { (total_w - peek - 2.0 * gap) / 2.0 } else { (total_w - gap * (n as f32 - 1.0)) / n as f32 };
        // An arranged split lasts while exactly its two slots are showing.
        self.arranged = self.arranged.filter(|a| a.fits(&slots));
        let shares = self.arranged.map(|a| a.shares(&slots));
        let top = ui.min_rect().top();
        let left = ui.min_rect().left();
        let view = ui.max_rect();
        let mut focus: Option<u64> = None;
        let (mut open_in, mut new_in): (Option<usize>, Option<usize>) = (None, None);
        let tk = crate::chrome::tokens_ui(ui);
        for (k, &slot) in slots.iter().enumerate() {
            let x = if wide {
                // The panes slide so the two full ones are wide_first and the next; the other peeks in at an edge.
                let lead = if self.wide_first == 1 { peek + gap } else { 0.0 };
                left + lead + (k as f32 - self.wide_first as f32) * (pane_w + gap)
            } else {
                left + k as f32 * (pane_w + gap)
            };
            let (x, pane_w) = match shares {
                Some([first, _]) if k == 0 => (left, (total_w * first).round()),
                Some([first, _]) => (left + (total_w * first).round(), total_w - (total_w * first).round()),
                None => (x, pane_w),
            };
            let x = x + gap_w * gaps.iter().filter(|g| **g < slot).count() as f32;
            let rect = egui::Rect::from_min_size(egui::pos2(x, top), egui::vec2(pane_w, h));
            self.pane_rects[slot] = Some(rect.intersect(view));
            let focused = slot == self.focused_slot;
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("pane", slot)));
            child.set_clip_rect(rect.intersect(view));
            // A hairline after every pane but the last.
            let inner = if k + 1 < n {
                child.painter().vline(rect.max.x - 0.5, rect.y_range(), egui::Stroke::new(1.0_f32, tk.border_soft));
                rect.with_max_x(rect.max.x - 1.0)
            } else {
                rect
            };
            let Some(i) = self.slot_active[slot].and_then(|u| self.tab_index(u)) else { continue };
            let ed_rect = egui::Rect::from_min_max(inner.min + egui::vec2(0.0, 26.0), inner.max - egui::vec2(0.0, 22.8));
            child.painter().rect_filled(ed_rect, 0.0, display.palette().page);
            let mut ed_ui = child.new_child(egui::UiBuilder::new().max_rect(ed_rect).id_salt(("pane-ed", slot)));
            ed_ui.set_clip_rect(ed_rect.intersect(view));
            let tab = &mut self.tabs[i];
            tab.editor.show_comments = !self.settings.hide_comments;
            tab.editor.ui(&mut ed_ui, &display, &mut self.clipboard);
            if ed_ui.memory(|m| m.focused()).is_some_and(|f| tab.editor.owns_focus(f)) && !focused {
                focus = Some(tab.uid);
            }
            // The footer: word count, read times, + New and + Open file.
            let foot = egui::Rect::from_min_max(egui::pos2(inner.min.x, ed_rect.max.y), inner.max);
            child.painter().rect_filled(foot, 0.0, tk.surface);
            child.painter().hline(foot.x_range(), foot.min.y + 0.5, egui::Stroke::new(1.0_f32, tk.border_soft));
            let small = egui::FontId::new(11.52, egui::FontFamily::Name(fonts::UI_DIGITS.into()));
            let mid = foot.center().y + 0.5;
            let mut x = foot.max.x - 6.4;
            for (label, tip, w) in [("+ Open file", "Open a file into this slot", 70.8), ("+ New", "New blank doc into this slot", 47.8)] {
                let b = egui::Rect::from_min_max(egui::pos2(x - w, mid - 7.8), egui::pos2(x, mid + 7.8));
                let resp = child.interact(b, egui::Id::new(("pane-foot", self.win_id, slot, label)), egui::Sense::click());
                child.painter().rect(b, 3.0, if resp.hovered() { tk.hover } else { Color32::TRANSPARENT }, egui::Stroke::new(1.0_f32, tk.border_soft), egui::StrokeKind::Inside);
                child.painter().text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.52), tk.text);
                if resp.on_hover_text(tip).clicked() {
                    *(if label == "+ New" { &mut new_in } else { &mut open_in }) = Some(slot);
                }
                x -= w + 6.4;
            }
            let b = egui::Rect::from_min_size(egui::pos2(foot.min.x + 6.4, mid - 8.4), egui::vec2(16.8, 16.8));
            let resp = child.interact(b, egui::Id::new(("pane-wc", self.win_id, slot)), egui::Sense::click());
            child.painter().rect(b, 3.0, if resp.hovered() { tk.hover } else { tk.bg }, egui::Stroke::new(1.0_f32, tk.border), egui::StrokeKind::Inside);
            child.painter().text(b.center(), egui::Align2::CENTER_CENTER, "Σ", egui::FontId::proportional(11.52), tk.text);
            if resp.on_hover_text("Word Count Selection").clicked() {
                focus = Some(self.tabs[i].uid);
                self.word_count_open = true;
            }
            if self.tabs[i].path.is_some() {
                // A little room more for its words when the file changed on disk.
                let w = if matches!(self.tabs[i].disk, crate::disk::State::Local) { 26.0 } else { 96.0 };
                let mut b_ui = child.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(x - w, foot.min.y + 1.0), egui::pos2(x, foot.max.y))).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt(("pane-badge", slot)));
                self.file_badge(&mut b_ui, now, i);
                x -= w + 6.4;
            }
            let text = egui::Rect::from_min_max(egui::pos2(b.max.x + 6.4, foot.min.y + 1.0), egui::pos2(x, foot.max.y));
            if text.width() > 10.0 {
                let mut f_ui = child.new_child(egui::UiBuilder::new().max_rect(text).layout(egui::Layout::left_to_right(egui::Align::Center)));
                f_ui.style_mut().override_font_id = Some(small);
                f_ui.visuals_mut().widgets.noninteractive.fg_stroke.color = tk.text_muted;
                let rs = self.settings.reading.clone();
                rs.readout_ui(&mut f_ui, &mut self.tabs[i].editor, "Selection");
            }
            // Last: a button in it can close the document.
            self.title_bar(&mut child, inner.with_max_y(inner.min.y + 26.0), i, Some(slot));
        }
        for (k, &g) in gaps.iter().enumerate() {
            let before: f32 = slots.iter().enumerate().filter(|(_, s)| **s < g).map(|(k, _)| match shares {
                Some(s) => (total_w * s[k]).round(),
                None => pane_w,
            }).sum();
            let r = egui::Rect::from_min_size(egui::pos2(left + before + gap_w * k as f32, top), egui::vec2(gap_w, h));
            ui.painter().rect_filled(r, 0.0, crate::chrome::mix(tk.accent, tk.surface, 0.05));
            self.pane_rects[g] = Some(r);
        }
        if let Some(uid) = focus {
            self.focus_uid(uid);
        }
        if let Some(slot) = new_in {
            self.focused_slot = slot;
            self.new_tab();
            let uid = self.tabs[self.active].uid;
            self.slot_of.insert(uid, slot);
            self.focus_uid(uid);
        }
        if let Some(slot) = open_in {
            self.focused_slot = slot;
            let before = self.tabs.len();
            self.open_dialog(Some(slot));
            // New tabs land in the pane whose Open was used.
            for t in &self.tabs[before..] {
                self.slot_of.insert(t.uid, slot);
            }
            let _ = ctx;
        }
    }

    // ---------- co-editing ----------

    fn relay(&mut self, token_override: Option<&str>) -> crate::collab::Relay {
        let (url, token, routing) = self.relay_creds();
        match token_override {
            Some(t) => crate::collab::Relay::new(&url, t),
            None => crate::collab::Relay::new(&url, &token).with_routing(routing),
        }
    }

    fn start_session(&mut self, ctx: &egui::Context) {
        if self.relay_creds().1.is_empty() {
            self.say("Set the relay token or connect your account in Settings → Collaboration to start a session.", ctx);
            return;
        }
        let relay = self.relay(None);
        let tab = &self.tabs[self.active];
        let pm = cardmirror_core::collab::pm_doc_json(&tab.editor.doc);
        let title = tab.title.clone();
        match crate::collab::host(relay, pm, &tab.editor.doc.threads, tab.editor.changes, &title, ctx.clone()) {
            Ok(mut h) => {
                h.threads_base = self.tabs[self.active].editor.doc.threads.clone();
                self.tabs[self.active].collab = Some(h);
                self.collab_share_open = true;
            }
            Err(e) => self.problem("Couldn't start a session", e.to_string()),
        }
    }

    fn join_session(&mut self, input: &str, ctx: &egui::Context) {
        if cardmirror_core::flowdoc::ops::is_flow_code(input) {
            return self.join_shared_flow(Some(input));
        }
        let Some(code) = crate::collab::decode(input) else {
            self.say("That isn't a CardMirror session code or join link.", ctx);
            return;
        };
        let relay = if code.view {
            // A spectator authenticates with the room's view pass and
            // nothing else (own credentials would be an editor seat). A view
            // link carries one; for a pasted view code, mint one.
            let pass = code.guest_pass.clone().or_else(|| self.relay(None).fetch_view_pass(&code.room));
            match pass {
                Some(p) => self.relay(Some(&p)),
                None => {
                    self.say("Couldn't get a viewer pass for this session. Ask for a fresh view link.", ctx);
                    return;
                }
            }
        } else if !self.relay_creds().1.is_empty() {
            // Own credentials outrank a guest pass.
            self.relay(None)
        } else {
            self.relay(code.guest_pass.as_deref())
        };
        let own = self.relay_creds().1;
        match crate::collab::join(relay, &code, &own, "", ctx.clone()) {
            Ok((mut h, pm, threads)) => {
                let mut doc = cardmirror_core::collab::doc_from_pm_json(&pm);
                doc.threads = threads.clone();
                h.threads_base = threads;
                let id = self.fresh_id();
                let uid = self.next_id;
                let mut ed = Editor::new(doc, id);
                ed.read_only = code.view;
                let mut t = Tab::new(ed, None, Format::Docx, "Shared session".into(), uid, false);
                t.collab = Some(h);
                self.tabs.push(t);
                self.active = self.tabs.len() - 1;
                self.say(if code.view { "Watching: you see every edit live, but can't change the document." } else { "Joined the session." }, ctx);
            }
            Err(e) => self.problem("Couldn't join the session", e.to_string()),
        }
    }

    fn leave_session(&mut self, tab: usize, end_room: bool) {
        if let Some(h) = self.tabs[tab].collab.take() {
            self.tabs[tab].editor.remote_cursors.clear();
            self.tabs[tab].editor.follow = None;
            // The copy stays and becomes an ordinary document.
            if h.spectator {
                self.tabs[tab].editor.read_only = false;
            }
            // A guest who leaves can come back for a week while it runs.
            if !end_room {
                let title = self.tabs[tab].title.clone();
                crate::sessions::remember_left(crate::sessions::LeftSession { share_code: h.share_code.clone(), join_link: h.join_link.clone(), title, host: h.host, left_at: crate::sessions::now_ms() });
            }
            let _ = h.tx.send(crate::collab::ToWorker::Leave { end_room, keep: false });
        }
    }

    /// Rejoin a saved session (its document, offline edits and all).
    fn rejoin_saved(&mut self, rec: &crate::sessions::SessionRecord, ctx: &egui::Context) {
        if let Some(i) = self.tabs.iter().position(|t| t.collab.as_ref().is_some_and(|h| h.room == rec.room)) {
            self.active = i;
            return;
        }
        let relay = self.relay(rec.pass.as_deref());
        match crate::collab::resume(relay, rec, ctx.clone()) {
            Ok((mut h, pm, threads)) => {
                let mut doc = cardmirror_core::collab::doc_from_pm_json(&pm);
                doc.threads = threads.clone();
                h.threads_base = threads;
                let id = self.fresh_id();
                let uid = self.next_id;
                let mut ed = Editor::new(doc, id);
                ed.read_only = rec.spectator;
                let title = if rec.title.is_empty() { "Shared session".to_string() } else { rec.title.clone() };
                let mut t = Tab::new(ed, None, Format::Docx, title, uid, false);
                t.collab = Some(h);
                self.tabs.push(t);
                self.active = self.tabs.len() - 1;
                self.say("Rejoined the session.", ctx);
            }
            Err(e) if e.contains("ended") => {
                crate::sessions::delete(&rec.room);
                self.say("That session has ended; your copy can't rejoin it.", ctx);
            }
            Err(e) => self.problem("Couldn't rejoin the session", e.to_string()),
        }
    }

    /// Stream local edits out (at most every 300 ms) and take merged remote
    /// documents in while the user isn't mid-edit.
    fn collab_sync(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let mut notices = Vec::new();
        let (mut declared, mut edited): (Vec<(u64, String, Vec<(String, String)>)>, Vec<(u64, Vec<(String, String)>, _, String)>) = Default::default();
        let who = cardmirror_core::round_mode::encode_declaration(&self.sharing.keys.own_routing_id(), &self.settings.pairing_name);
        let hue = cardmirror_core::usercolor::hue_for_code(&self.sharing.keys.own_code());
        let front = ctx.input(|i| i.focused);
        let active = self.active;
        let mut offer = None;
        for (k, t) in self.tabs.iter_mut().enumerate() {
            let presence = (!self.settings.hide_partner_cursors, self.settings.pairing_name.trim().to_string(), hue, !(front && k == active));
            let Some(h) = t.collab.as_mut() else { continue };
            if !h.doc_id_noted {
                if let Some(id) = &t.editor.doc.doc_id {
                    crate::sessions::note_doc_id(&h.room, id);
                    h.doc_id_noted = true;
                }
            }
            if !h.spectator && !std::mem::replace(&mut h.declared, true) {
                let _ = h.tx.send(crate::collab::ToWorker::Declare(who.clone()));
            }
            if let Some(name) = t.editor.follow_stopped.take() {
                notices.push(format!("Stopped following {name}."));
            }
            let mut ended = None;
            let mut full: Option<Option<String>> = None;
            if h.presence_cfg.as_ref() != Some(&presence) {
                h.presence_cfg = Some(presence.clone());
                h.sent_sel = None;
                let _ = h.tx.send(crate::collab::ToWorker::Presence { show: presence.0, name: presence.1.clone(), hue: presence.2, away: presence.3 });
            }
            while let Ok(m) = h.rx.try_recv() {
                match m {
                    crate::collab::FromWorker::Peers(p) => {
                        t.editor.remote_cursors = p
                            .iter()
                            .filter_map(|q| Some(crate::editor::RemoteCaret { peer: q.peer.clone(), name: q.name.clone(), color: crate::editor::hsl(q.hue, 0.7, 0.45), anchor: q.anchor?, head: q.head? }))
                            .collect();
                        if let Some((_, name)) = t.editor.follow.take_if(|(who, _)| !p.iter().any(|q| q.peer == *who)) {
                            notices.push(format!("Stopped following {name}: they left the session."));
                        }
                        h.peers = p;
                    }
                    crate::collab::FromWorker::Leases(l) => {
                        t.editor.partner_leases = l.iter().flat_map(|ad| ad.ranges.iter().map(|(a, b, label)| (*a, *b, format!("\u{2726} {}'s {label}", if ad.name.is_empty() { "Partner" } else { &ad.name })))).collect();
                        h.lease_ads = l;
                    }
                    crate::collab::FromWorker::Watchers(n) => h.watchers = n,
                    crate::collab::FromWorker::Threads(room) => {
                        // Taken unless the editor has a comment change not sent yet
                        // (it goes out next, and the merge comes back).
                        if t.editor.doc.threads == h.threads_base {
                            if t.editor.doc.threads != room {
                                t.editor.doc.threads = room.clone();
                                t.editor.dirty = true;
                            }
                            h.threads_base = room;
                        }
                    }
                    crate::collab::FromWorker::ViewPass(p) => h.view_pass = Some(p),
                    crate::collab::FromWorker::Full(p) => {
                        full = Some(p.map(|p| crate::collab::join_link(&h.view_code(), Some(&p))));
                    }
                    crate::collab::FromWorker::Who(all) => declared.push((t.uid, h.me.0.clone(), all)),
                    crate::collab::FromWorker::Remote(n, pm, by) => {
                        for p in by {
                            if !h.edited_by.contains(&p) {
                                h.edited_by.push(p);
                            }
                        }
                        if n == t.editor.changes {
                            let doc = cardmirror_core::collab::doc_from_pm_json(&pm);
                            let by = std::mem::take(&mut h.edited_by);
                            if crate::round::active() && !by.is_empty() {
                                let c = cardmirror_core::round_mode::describe_change(&t.editor.doc, &doc);
                                let place = cardmirror_core::round_mode::heading_above(&doc, c.para);
                                let by = by.into_iter().map(|p| (h.peers.iter().find(|q| q.peer == p).map_or(String::new(), |q| q.name.clone()), p)).map(|(n, p)| (p, n)).collect();
                                edited.push((t.uid, by, c, place));
                            }
                            t.editor.apply_remote(doc);
                        } else {
                            // We typed since; the next send merges and comes back.
                            h.sent = u64::MAX;
                        }
                    }
                    crate::collab::FromWorker::Undone { n, pm, notice } => {
                        if n == t.editor.changes {
                            t.editor.apply_remote(cardmirror_core::collab::doc_from_pm_json(&pm));
                            h.sent = t.editor.changes;
                        }
                        if let Some(m) = notice {
                            notices.push(m);
                        }
                    }
                    crate::collab::FromWorker::Status(s) => h.status = s,
                    crate::collab::FromWorker::Error(e) => notices.push(e),
                    crate::collab::FromWorker::Ended(e) => ended = Some(e),
                }
            }
            if let Some(f) = full {
                t.collab = None;
                t.editor.remote_cursors.clear();
                t.editor.follow = None;
                match f {
                    Some(link) => offer = Some((t.uid, link)),
                    None => notices.push("That session is full. A seat opens when someone leaves.".into()),
                }
                continue;
            }
            if let Some(e) = ended {
                if h.spectator {
                    t.editor.read_only = false;
                }
                t.collab = None;
                t.editor.remote_cursors.clear();
                t.editor.follow = None;
                notices.push(format!("The session ended: {e}"));
                continue;
            }
            if t.editor.changes != h.sent && now - t.collab_last_send > 0.3 {
                h.sent = t.editor.changes;
                t.collab_last_send = now;
                let _ = h.tx.send(crate::collab::ToWorker::Local(t.editor.changes, cardmirror_core::collab::pm_doc_json(&t.editor.doc)));
            }
            // Comment threads: their own three-way sync (collab-comments.ts).
            if !h.spectator && t.editor.doc.threads != h.threads_base {
                let now = t.editor.doc.threads.clone();
                let base = std::mem::replace(&mut h.threads_base, now.clone());
                let _ = h.tx.send(crate::collab::ToWorker::Threads { base, now });
            }
            // Our caret, once the worker has the document it refers to (the
            // worker throttles what goes out).
            let sel = (t.editor.sel.anchor, t.editor.sel.head);
            if presence.0 && h.sent == t.editor.changes && h.sent_sel != Some(sel) {
                h.sent_sel = Some(sel);
                let _ = h.tx.send(crate::collab::ToWorker::Cursor(sel.0, sel.1));
            }
        }
        for (uid, own, all) in declared {
            self.round_declared(uid, &own, &all);
        }
        for (uid, by, change, place) in edited {
            self.round_edited(uid, &by, change, place);
        }
        for n in notices {
            if n.starts_with("Stopped following ") {
                self.say(n, ctx);
                continue;
            }
            self.notice(notices::Level::Warning, "Shared session", &n, &format!("collab:{n}"), None);
        }
        if offer.is_some() {
            self.watch_offer = offer;
        }
        if self.tabs.iter().any(|t| t.collab.is_some()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn collab_windows(&mut self, ctx: &egui::Context) {
        self.watch_offer_window(ctx);
        if self.collab_join.is_some() {
            let saved = crate::sessions::list();
            let left = crate::sessions::left();
            let open;
            let mut go = false;
            let mut rejoin: Option<crate::sessions::SessionRecord> = None;
            let mut join_link: Option<String> = None;
            let mut forget_left: Option<String> = None;
            let mut forget: Option<(String, bool)> = None; // (room, end for everyone)
            let asking = self.forget_ask.clone();
            let input = self.collab_join.as_mut().unwrap();
            ((), open) = crate::dlg::form(ctx, "join-session", "Join or rejoin a session", 520.0, |ui| {
                use crate::dlg;
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 31.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    go = dlg::primary(ui, "Join", !input.trim().is_empty(), false).clicked();
                    let r = dlg::input(ui, input, "Paste a share code or invite link", f32::INFINITY);
                    if ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    go |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !input.trim().is_empty();
                });
                if !saved.is_empty() || !left.is_empty() {
                    dlg::label(ui, "Recent sessions");
                }
                ui.spacing_mut().item_spacing.y = 6.0;
                for rec in &saved {
                    let role = if rec.spectator { "WATCHING" } else if rec.host { "HOST" } else { "JOINED" };
                    let (r, f) = dlg::session_row(ui, &rec.room, role, &rec.title, &format!("saved {}", ago(rec.saved_at)));
                    if r {
                        rejoin = Some(rec.clone());
                    }
                    if f {
                        if rec.host {
                            self.forget_ask = Some(rec.room.clone());
                        } else {
                            forget = Some((rec.room.clone(), false));
                        }
                    }
                    if asking.as_deref() == Some(rec.room.as_str()) {
                        dlg::blurb(ui, "You host this session. End it for everyone, or only forget your copy?");
                        ui.horizontal(|ui| {
                            if dlg::btn(ui, "End for everyone").clicked() {
                                forget = Some((rec.room.clone(), true));
                            }
                            if dlg::btn(ui, "Just forget my copy").clicked() {
                                forget = Some((rec.room.clone(), false));
                            }
                        });
                    }
                }
                for l in left.iter().filter(|l| !saved.iter().any(|r| r.share_code == l.share_code)) {
                    let (r, f) = dlg::session_row(ui, &l.share_code, "JOINED", &l.title, &format!("left {}", ago(l.left_at)));
                    if r {
                        join_link = Some(l.join_link.clone());
                    }
                    if f {
                        forget_left = Some(l.share_code.clone());
                    }
                }
            });
            if let Some(code) = forget_left {
                crate::sessions::forget_left(&code);
            }
            if let Some((room, end)) = forget {
                if end {
                    if let Some(rec) = saved.iter().find(|r| r.room == room) {
                        let _ = self.relay(rec.pass.as_deref()).delete_room(&room);
                    }
                }
                crate::sessions::delete(&room);
                self.forget_ask = None;
            }
            if go {
                let s = self.collab_join.take().unwrap_or_default();
                self.join_session(&s, ctx);
            } else if let Some(rec) = rejoin {
                self.collab_join = None;
                self.rejoin_saved(&rec, ctx);
            } else if let Some(link) = join_link {
                self.collab_join = None;
                self.join_session(&link, ctx);
            } else if !open {
                self.collab_join = None;
                self.forget_ask = None;
            }
        }
        if self.collab_share_open {
            let Some(h) = self.tabs[self.active].collab.as_ref() else {
                self.collab_share_open = false;
                return;
            };
            let (code, link) = (h.share_code.clone(), h.join_link.clone());
            let (spectator, view_code, view_link, view_known) = (h.spectator, h.view_code(), h.view_link(), h.view_pass.is_some());
            if !view_known && !h.view_asked {
                let _ = h.tx.send(crate::collab::ToWorker::FetchViewPass);
                if let Some(h) = self.tabs[self.active].collab.as_mut() {
                    h.view_asked = true;
                }
            }
            let ((), open) = crate::dlg::bulk(ctx, "invite", "Invite to this session", 520.0, |ui| {
                use crate::dlg;
                dlg::text(ui, if spectator { "You're watching. Send this link (or the code) to others who should watch; they can't edit either." } else { "Send this link (or the code) to the people you're working with. Anyone with it can edit, so share it privately." });
                dlg::copy_row(ui, &link, "Copy link");
                dlg::copy_row(ui, &code, "Copy code");
                if !spectator {
                    ui.add_space(6.0);
                    dlg::label(ui, "Spectators");
                    dlg::blurb(ui, "Whoever joins with these watches every edit live, without editing.");
                    match &view_link {
                        Some(l) => dlg::copy_row(ui, l, "Copy view link"),
                        None if !view_known => dlg::blurb(ui, "Getting a view link…"),
                        None => dlg::blurb(ui, "This relay doesn't hand out view links; the view code still works for anyone with their own relay access."),
                    }
                    dlg::copy_row(ui, &view_code, "Copy view code");
                }
            });
            self.collab_share_open = open;
        }
    }

    /// "This session is full": offer to watch instead.
    fn watch_offer_window(&mut self, ctx: &egui::Context) {
        let Some((uid, link)) = self.watch_offer.clone() else { return };
        let answer = crate::chrome::confirm(ctx, "watch-offer", "This session is full", "All editing seats are taken. You can watch instead: you'll see every edit live, without editing. A seat opens when someone leaves.", "Watch instead", "Not now");
        if answer == Some(true) {
            self.watch_offer = None;
            // The copy that never connected gives way to the watching one.
            if let Some(i) = self.tabs.iter().position(|t| t.uid == uid && t.collab.is_none()) {
                if self.tabs.len() > 1 {
                    self.tabs.remove(i);
                    self.active = self.active.min(self.tabs.len() - 1);
                }
            }
            self.join_session(&link, ctx);
        } else if answer.is_some() {
            self.watch_offer = None;
        }
    }

    fn author(&self) -> (String, String) {
        let name = if self.settings.user_name.trim().is_empty() { "CardMirror user".to_string() } else { self.settings.user_name.trim().to_string() };
        let initials = if self.settings.user_initials.trim().is_empty() {
            name.split_whitespace().filter_map(|w| w.chars().next()).collect::<String>().to_uppercase()
        } else {
            self.settings.user_initials.trim().to_string()
        };
        (name, initials)
    }

    /// The tab's document id (made if it has none) with what the learn store
    /// keeps about it: (id, path, name, format).
    fn learn_doc(&mut self) -> (String, Option<String>, String, &'static str) {
        let t = &mut self.tabs[self.active];
        if t.editor.doc.doc_id.is_none() {
            t.editor.doc.doc_id = Some(cardmirror_core::new_heading_id());
        }
        let format = match t.format {
            Format::Cmir => "cmir",
            Format::Docx => "docx",
        };
        (t.editor.doc.doc_id.clone().unwrap_or_default(), t.path.as_ref().map(|p| p.to_string_lossy().into_owned()), t.title.clone(), format)
    }

    /// Add Note to Selection / Use Selection as Cutter Context: a private note
    /// in the local annotation layer, anchored to the selection, never written
    /// into the document. The cutter-context kind ships its text with every cut.
    fn add_note(&mut self, cutter: bool, ctx: &egui::Context) {
        let e = &self.tabs[self.active].editor;
        if e.sel.is_empty() {
            self.say(if cutter { "Select the text the cutter should use as context." } else { "Select text or an image to add a note." }, ctx);
            return;
        }
        let flat = cardmirror_core::learn::flatten(&e.doc);
        let anchor = cardmirror_core::learn::build_anchor(&flat, e.sel.from(), e.sel.to());
        let (doc_id, path, name, format) = self.learn_doc();
        let note = cardmirror_core::learn::Note {
            note_id: cardmirror_core::new_heading_id(),
            doc_id: doc_id.clone(),
            comments: Vec::new(),
            anchor: Some(anchor),
            created_at: crate::learn::now_iso(),
            kind: cutter.then(|| "cutter-section".to_string()),
        };
        self.note_focus = Some(note.note_id.clone());
        self.learn.mutate(|s| {
            s.add_note(&note);
            s.register_doc(&doc_id, path.as_deref(), &name, Some(format));
        });
        // The id goes into the file now so the note finds it again on reload.
        if let Some(p) = path {
            self.stamp_doc_id(Path::new(&p), &doc_id);
        }
        self.settings.hide_comments = false;
    }

    /// Edit File Cutting Guidance: the file's one anchorless note, made on
    /// first use, that the cutter reads with every cut.
    fn open_guidance(&mut self, _ctx: &egui::Context) {
        let (doc_id, path, name, format) = self.learn_doc();
        let existing = self.learn.store.cutter_guidance(&doc_id);
        let id = match existing {
            Some(n) => n.note_id,
            None => {
                let note = cardmirror_core::learn::Note {
                    note_id: cardmirror_core::new_heading_id(),
                    doc_id: doc_id.clone(),
                    comments: Vec::new(),
                    anchor: None,
                    created_at: crate::learn::now_iso(),
                    kind: Some("cutter-guidance".into()),
                };
                let id = note.note_id.clone();
                self.learn.mutate(|s| {
                    s.add_note(&note);
                    s.register_doc(&doc_id, path.as_deref(), &name, Some(format));
                });
                if let Some(p) = path {
                    self.stamp_doc_id(Path::new(&p), &doc_id);
                }
                id
            }
        };
        self.note_focus = Some(id);
        self.settings.hide_comments = false;
    }

    /// The private notes of this document, in the comments panel.
    fn notes_section(&mut self, ui: &mut egui::Ui) {
        let Some(doc_id) = self.tabs[self.active].editor.doc.doc_id.clone() else { return };
        let notes = self.learn.store.notes_for_doc(&doc_id);
        if notes.is_empty() {
            return;
        }
        enum NAct {
            Go(String),
            Delete(String),
            Reply(String),
            Edit(String, usize, String),
            Remove(String, usize),
            Commit,
        }
        let (name, _) = self.author();
        let mut acts: Vec<NAct> = Vec::new();
        let green = egui::Color32::from_rgb(0x2E, 0xA0, 0x43);
        let focus = self.note_focus.clone();
        egui::CollapsingHeader::new(RichText::new(format!("Private notes ({})", notes.len())).strong()).default_open(true).show(ui, |ui| {
            ui.label(RichText::new("Only on this computer: they are never saved into the document.").small().weak());
            egui::ScrollArea::vertical().id_salt("notes").max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
                for n in &notes {
                    let title = if n.is_guidance() { "Cutting guidance for this file" } else if n.is_section() { "Cutter context" } else { "Private note" };
                    egui::Frame::group(ui.style()).fill(green.gamma_multiply(0.10)).stroke(egui::Stroke::new(1.0, green.gamma_multiply(0.6))).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(title).strong());
                            if n.anchor.is_some() && ui.small_button("Go to").clicked() {
                                acts.push(NAct::Go(n.note_id.clone()));
                            }
                        });
                        for (k, c) in n.comments.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&c.author).strong().small());
                                ui.label(RichText::new(c.at.get(..10).unwrap_or(&c.at)).small().weak());
                                if c.ai == Some(true) {
                                    ui.label(RichText::new("AI").small());
                                }
                            });
                            let editing = matches!(&self.note_edit, Some((en, ek, _, _)) if *en == n.note_id && *ek == k);
                            if editing {
                                let (_, _, buf, f) = self.note_edit.as_mut().unwrap();
                                let r = ui.add(egui::TextEdit::multiline(buf).desired_rows(2).desired_width(f32::INFINITY));
                                if *f {
                                    r.request_focus();
                                    *f = false;
                                }
                                if ui.small_button("Done").clicked() || (r.lost_focus() && !ui.input(|i| i.pointer.any_pressed())) {
                                    acts.push(NAct::Commit);
                                }
                            } else {
                                let l = ui.add(egui::Label::new(if c.text.is_empty() { "(empty)" } else { c.text.as_str() }).sense(egui::Sense::click()));
                                if l.double_clicked() {
                                    acts.push(NAct::Edit(n.note_id.clone(), k, c.text.clone()));
                                }
                                crate::chrome::context_menu(&l, |ui| {
                                    if ui.button("Edit").clicked() {
                                        acts.push(NAct::Edit(n.note_id.clone(), k, c.text.clone()));
                                        ui.close();
                                    }
                                    if ui.button("Delete").clicked() {
                                        acts.push(NAct::Remove(n.note_id.clone(), k));
                                        ui.close();
                                    }
                                });
                            }
                        }
                        let hint = if n.is_guidance() && n.comments.is_empty() {
                            "How this file works, for the card cutter…"
                        } else if n.comments.is_empty() {
                            "Write a note…"
                        } else {
                            "Reply…"
                        };
                        let draft = self.note_drafts.entry(n.note_id.clone()).or_default();
                        let r = ui.add(egui::TextEdit::singleline(draft).hint_text(hint).desired_width(f32::INFINITY));
                        if focus.as_deref() == Some(n.note_id.as_str()) {
                            r.request_focus();
                            r.scroll_to_me(None);
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !draft.trim().is_empty() {
                            acts.push(NAct::Reply(n.note_id.clone()));
                        }
                        if ui.small_button("Delete note").clicked() {
                            acts.push(NAct::Delete(n.note_id.clone()));
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        });
        self.note_focus = None;
        for a in acts {
            match a {
                NAct::Go(id) => {
                    let e = &mut self.tabs[self.active].editor;
                    if let Some(an) = notes.iter().find(|n| n.note_id == id).and_then(|n| n.anchor.clone()) {
                        let flat = cardmirror_core::learn::flatten(&e.doc);
                        if let Some((from, to, _)) = cardmirror_core::learn::resolve(&flat, &an) {
                            e.sel = cardmirror_core::Selection { anchor: from, head: to };
                            e.scroll_to_cursor = true;
                        }
                    }
                }
                NAct::Delete(id) => {
                    self.learn.mutate(|s| s.remove_note(&id));
                }
                NAct::Reply(id) => {
                    let text = self.note_drafts.remove(&id).unwrap_or_default();
                    let c = cardmirror_core::learn::LocalComment { author: name.clone(), text: text.trim().to_string(), at: crate::learn::now_iso(), ai: None };
                    self.learn.mutate(|s| s.append_note_comment(&id, &c));
                    // `@AI` in a note summons the model.
                    self.ai.ask.queue.push(askai::Target::Note(id));
                }
                NAct::Edit(id, k, text) => self.note_edit = Some((id, k, text, true)),
                NAct::Remove(id, k) => {
                    self.learn.mutate(|s| s.remove_note_comment(&id, k));
                }
                NAct::Commit => {
                    if let Some((id, k, text, _)) = self.note_edit.take() {
                        self.learn.mutate(|s| s.edit_note_comment(&id, k, &text));
                    }
                }
            }
        }
    }

    fn new_comment(&mut self, ctx: &egui::Context) {
        let (name, initials) = self.author();
        match self.tabs[self.active].editor.add_comment(&name, &initials, "") {
            Some(id) => {
                self.settings.hide_comments = false;
                self.editing_comment = Some((id.clone(), id, String::new(), true));
            }
            None => self.say("Select some text to comment on.", ctx),
        }
    }

    fn commit_comment_edit(&mut self) {
        if let Some((t, c, text, _)) = self.editing_comment.take() {
            let e = &mut self.tabs[self.active].editor;
            if text.trim().is_empty() && t == c {
                // An empty new comment is discarded.
                let still_empty = e.doc.threads.iter().find(|x| x.id == t).is_some_and(|x| x.comments.len() == 1 && x.comments[0].text.is_empty());
                if still_empty {
                    e.delete_comment(&t, &c);
                    return;
                }
            }
            e.edit_comment(&t, &c, &text);
            if t == c {
                // The root message of a thread can summon the model too.
                let uid = self.tabs[self.active].uid;
                self.ai.ask.queue.push(askai::Target::Comment(uid, t));
            }
        }
    }

    fn comments_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Comments").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Hide").clicked() {
                    self.settings.hide_comments = true;
                }
            });
        });
        ui.separator();
        let ui_ctx = ui.ctx().clone();
        self.ask_section(ui, &ui_ctx);
        self.notes_section(ui);
        let (name, initials) = self.author();
        let current = self.tabs[self.active].editor.thread_at_cursor();
        let threads: Vec<cardmirror_core::Thread> = self.tabs[self.active].editor.doc.live_threads().into_iter().cloned().collect();
        if threads.is_empty() {
            ui.label(RichText::new("No comments. Select text and press Comment on the ribbon.").weak());
        }
        enum Act {
            Select(String),
            Resolve(String, bool),
            Delete(String, String),
            Reply(String),
            Edit(String, String, String),
        }
        let mut acts: Vec<Act> = Vec::new();
        let mut commit = false;
        egui::ScrollArea::vertical().id_salt("comments").auto_shrink([false, false]).show(ui, |ui| {
            for t in &threads {
                let active = current.as_deref() == Some(t.id.as_str());
                let frame = egui::Frame::group(ui.style())
                    .fill(if active { ui.visuals().selection.bg_fill.gamma_multiply(0.25) } else { ui.visuals().faint_bg_color })
                    .inner_margin(8.0);
                let r = frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (k, c) in t.comments.iter().enumerate() {
                        if k > 0 {
                            ui.add_space(4.0);
                        }
                        let head = ui.horizontal(|ui| {
                            if k > 0 {
                                ui.add_space(12.0);
                            }
                            ui.label(RichText::new(&c.author).strong());
                            ui.label(RichText::new(c.date.get(..10).unwrap_or(&c.date)).small().weak());
                            if askai::is_ai_comment(c) {
                                ui.label(RichText::new("AI").small());
                            }
                        });
                        // Clicking the header selects the thread. (Only the header
                        // and the text: a click sense over the whole frame sits on
                        // top of its buttons and swallowed Done / Resolve / Delete.)
                        if head.response.interact(egui::Sense::click()).clicked() {
                            acts.push(Act::Select(t.id.clone()));
                        }
                        let editing_this = matches!(&self.editing_comment, Some((et, ec, _, _)) if *et == t.id && *ec == c.id);
                        if editing_this {
                            let (_, _, buf, focus) = self.editing_comment.as_mut().unwrap();
                            let resp = ui.add(egui::TextEdit::multiline(buf).desired_rows(2).desired_width(f32::INFINITY).hint_text("Write a comment…"));
                            if *focus {
                                resp.request_focus();
                                *focus = false;
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Done").clicked() || (resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.command)) {
                                    commit = true;
                                }
                            });
                            if resp.lost_focus() && !ui.input(|i| i.pointer.any_pressed()) {
                                commit = true;
                            }
                        } else {
                            let lbl = ui.add(egui::Label::new(if c.text.is_empty() { "(empty)" } else { c.text.as_str() }).sense(egui::Sense::click()));
                            if lbl.double_clicked() {
                                acts.push(Act::Edit(t.id.clone(), c.id.clone(), c.text.clone()));
                            } else if lbl.clicked() {
                                acts.push(Act::Select(t.id.clone()));
                            }
                            crate::chrome::context_menu(&lbl, |ui| {
                                if ui.button("Edit").clicked() {
                                    acts.push(Act::Edit(t.id.clone(), c.id.clone(), c.text.clone()));
                                    ui.close();
                                }
                                if k > 0 && ui.button("Delete reply").clicked() {
                                    acts.push(Act::Delete(t.id.clone(), c.id.clone()));
                                    ui.close();
                                }
                            });
                        }
                    }
                    ui.add_space(4.0);
                    let draft = self.reply_drafts.entry(t.id.clone()).or_default();
                    let rr = ui.add(egui::TextEdit::singleline(draft).hint_text("Reply…").desired_width(f32::INFINITY));
                    if rr.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !draft.trim().is_empty() {
                        acts.push(Act::Reply(t.id.clone()));
                    }
                    ui.horizontal(|ui| {
                        let resolved = t.resolved();
                        if ui.small_button(if resolved { "Reopen" } else { "Resolve" }).clicked() {
                            acts.push(Act::Resolve(t.id.clone(), !resolved));
                        }
                        if ui.small_button("Delete").clicked() {
                            acts.push(Act::Delete(t.id.clone(), t.id.clone()));
                        }
                        if resolved {
                            ui.label(RichText::new("Resolved").small().weak());
                        }
                    });
                });
                let _ = r;
                ui.add_space(6.0);
            }
        });
        if commit {
            self.commit_comment_edit();
        }
        for a in acts {
            let e = &mut self.tabs[self.active].editor;
            match a {
                Act::Select(id) => e.select_thread(&id),
                Act::Resolve(id, on) => e.set_resolved(&id, on),
                Act::Delete(t, c) => e.delete_comment(&t, &c),
                Act::Reply(id) => {
                    let text = self.reply_drafts.remove(&id).unwrap_or_default();
                    e.reply(&id, &name, &initials, &text);
                    let uid = self.tabs[self.active].uid;
                    self.ai.ask.queue.push(askai::Target::Comment(uid, id));
                }
                Act::Edit(t, c, text) => {
                    self.commit_comment_edit();
                    self.editing_comment = Some((t, c, text, true));
                }
            }
        }
    }

    fn send_to_speech(&mut self, ctx: &egui::Context) {
        self.send_to_speech_at(false, ctx);
    }

    /// Send the card / section / selection to the speech doc: at its cursor
    /// (` ), or at its end (Alt+` ). A notice names what was sent and offers
    /// Undo while the speech doc is unchanged since.
    fn send_to_speech_at(&mut self, at_end: bool, ctx: &egui::Context) {
        if self.flow_takes_send(at_end, ctx) {
            return;
        }
        let Some(s) = self.speech else {
            self.say("No speech document. Mark a tab as the speech doc first (right-click its tab).", ctx);
            return;
        };
        if s == self.tabs[self.active].uid {
            self.say("This tab is the speech document.", ctx);
            return;
        }
        let unit = self.tabs[self.active].editor.take_unit();
        if unit.is_empty() {
            self.say("Put the cursor in a card or section to send it.", ctx);
            return;
        }
        // `describeSentSlice`: the first text, cut at 48 chars.
        let first = unit.iter().map(|p| p.text().split_whitespace().collect::<Vec<_>>().join(" ")).find(|t| !t.is_empty()).unwrap_or_default();
        let first = if first.chars().count() > 48 { format!("{}…", first.chars().take(47).collect::<String>().trim_end()) } else { first };
        let Some(t) = self.tab_by_uid_mut(s) else {
            self.speech = None;
            self.say("No speech document. Mark a tab as the speech doc first (right-click its tab).", ctx);
            return;
        };
        t.editor.send_paras(&unit, at_end);
        self.sent_undo = Some((s, t.editor.changes));
        self.say(format!("Sent to speech doc: {first} · {}", if at_end { "at end" } else { "at cursor" }), ctx);
    }

    /// Ctrl+` : park the card / section / selection on the dropzone shelf.
    fn send_to_dropzone(&mut self, ctx: &egui::Context) {
        if !self.settings.show_dropzone {
            self.say("Turn on the dropzone in Settings → Files first.", ctx);
            return;
        }
        let unit = self.tabs[self.active].editor.take_unit();
        if unit.is_empty() {
            self.say("Put the cursor in a card or section to park it.", ctx);
            return;
        }
        let n = self.dropzone.add(&unit);
        self.say(format!("Parked {n} item{} in the dropzone.", if n == 1 { "" } else { "s" }), ctx);
    }

    /// The notice's Undo: take the send back if the speech doc hasn't changed since.
    fn undo_send(&mut self, ctx: &egui::Context) {
        let Some((uid, changes)) = self.sent_undo.take() else { return };
        let Some(t) = self.tab_by_uid_mut(uid) else { return };
        if t.editor.changes == changes {
            t.editor.undo();
            self.say("Send undone.", ctx);
        } else {
            self.say("The speech doc has changed since — use its own Undo.", ctx);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.key_capture.is_none() && self.flow_keys(ctx) {
            return;
        }
        if self.settings.spellcheck && self.speller.is_none() {
            self.speller = Some(Arc::new(std::sync::Mutex::new(cardmirror_core::spell::Speller::new(&self.settings.user_dictionary))));
        }
        if self.tabs[self.active].editor.repair.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.tabs[self.active].editor.repair_close();
                self.repair_text.clear();
            }
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z))) {
                self.tabs[self.active].editor.repair_undo();
                self.repair_text.clear();
                self.repair_focus = true;
            }
        }
        // Esc dismisses Select Similar's matches (egui would otherwise take
        // the key to drop focus before the document sees it).
        if self.tabs[self.active].editor.shadow.is_active() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.tabs[self.active].editor.shadow = crate::editor::Shadow::default();
        }
        // Esc puts the paintbrush down (Word's convention).
        if self.paintbrush.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.paintbrush = None;
            self.status = None;
        }
        // Settings → Keyboard is waiting for a key: take it before anything runs.
        if self.key_capture.is_some() {
            self.capture_key(ctx);
            return;
        }
        self.modes_input(ctx);
        self.pickup_key(ctx);
        // Switch Window's own keys: Ctrl+Shift+Tab steps back, releasing Ctrl
        // commits the pane's doc switcher (the desktop handles both outside
        // the key table).
        self.doc_switcher_keys(ctx);
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab)) {
            self.switch_window_back();
        }
        // The dictation key (hold, or press to start and stop) while voice is on.
        self.voice.keys(ctx, &self.settings.voice);
        // Every command key goes through the key table (Settings → Keyboard).
        // Editing commands act on the document only while it has the
        // keyboard: a find box or comment field keeps its own keys.
        let map = crate::keymap::bindings(&self.settings.key_overrides, &self.settings.keyboard_macros);
        let focused = ctx.memory(|m| m.focused());
        // The formatted-macro editor has the keyboard: its style and mark
        // keys format it; nothing else runs.
        if let Some(me) = self.macro_editor.as_mut().map(|(_, me)| me).filter(|me| Some(me.id) == focused).or(self.qc_man.editor_with(focused)) {
            let strip = self.settings.strip_highlight_on_clear;
            while let Some(a) = crate::keymap::take(ctx, &map) {
                if let crate::keymap::Action::Command(id) = a {
                    edit_cmd(me, id, strip);
                }
            }
            return;
        }
        let editor_keys = focused.is_none() || self.tabs.iter().any(|t| focused.is_some_and(|f| t.editor.owns_focus(f)));
        // Plugin commands: your key, else the plugin's default when free.
        let mut map = map;
        for c in self.plugin_commands() {
            let keys = match self.settings.key_overrides.get(&c.id) {
                Some(v) => v.clone(),
                None => c.default_keys.clone(),
            };
            for k in keys {
                if let Some(combo) = crate::keymap::parse(&k) {
                    map.entry(combo).or_insert(crate::keymap::Action::Plugin(c.id.clone()));
                }
            }
        }
        let map: std::collections::HashMap<_, _> = map.into_iter().filter(|(_, a)| editor_keys || matches!(a, crate::keymap::Action::Command(id) if !editor_scoped(id))).collect();
        let _ = &self.settings.custom_styles;
        while let Some(a) = crate::keymap::take(ctx, &map) {
            match a {
                crate::keymap::Action::Command(id) => self.exec(id, ctx),
                crate::keymap::Action::Style(id) => self.run_style(&id, ctx),
                crate::keymap::Action::Macro(i) => self.run_macro(i),
                crate::keymap::Action::Plugin(id) => self.run_plugin(&id, ctx),
            }
        }
    }

    /// Every registered plugin command.
    fn plugin_commands(&self) -> Vec<crate::plugins::Command> {
        self.plugins.as_ref().map(|h| h.registered().into_iter().flat_map(|r| r.commands).collect()).unwrap_or_default()
    }

    /// (Re)load the enabled plugins when the choice changed (`loadPlugins`).
    fn sync_plugins(&mut self) {
        let key = (self.settings.plugins_enabled.clone(), self.settings.plugin_files.clone());
        if self.plugins_key.as_ref() == Some(&key) {
            return;
        }
        self.plugins_key = Some(key);
        self.plugin_list = crate::plugins::list(APP_VERSION, &self.settings.plugin_files);
        self.plugin_errors.clear();
        if self.settings.plugins_enabled.is_empty() {
            self.plugins = None;
            return;
        }
        let storage = eframe::storage_dir("CardMirror").map(|d| d.join("plugin-storage.json"));
        let Some(host) = crate::plugins::Host::new(APP_VERSION, storage) else { return };
        for p in &self.plugin_list {
            if !self.settings.plugins_enabled.contains(&p.id) || p.incompatible.is_some() {
                continue;
            }
            match std::fs::read_to_string(&p.bundle) {
                Ok(src) => match host.load(&src) {
                    Ok(ids) if ids.is_empty() => {
                        self.plugin_errors.insert(p.id.clone(), "the bundle registered no plugin".into());
                    }
                    Ok(_) => {}
                    Err(e) => {
                        self.plugin_errors.insert(p.id.clone(), e);
                    }
                },
                Err(e) => {
                    self.plugin_errors.insert(p.id.clone(), e.to_string());
                }
            }
        }
        self.plugins = Some(host);
    }

    /// What plugin code sees: the focused document first, then the others.
    fn plugin_docs(&self) -> Vec<crate::plugins::DocView> {
        let mut order: Vec<usize> = vec![self.active];
        order.extend((0..self.tabs.len()).filter(|&i| i != self.active));
        order
            .into_iter()
            .map(|i| {
                let t = &self.tabs[i];
                crate::plugins::DocView { tab: i, doc_id: t.editor.doc.doc_id.clone(), title: t.title.clone(), doc: t.editor.doc.clone(), sel: (t.editor.sel.from(), t.editor.sel.to()) }
            })
            .collect()
    }

    fn run_plugin(&mut self, id: &str, ctx: &egui::Context) {
        let Some(host) = self.plugins.as_ref() else { return };
        let docs = self.plugin_docs();
        let snap = crate::plugins::timer_snapshot(&self.settings.reading, crate::reading::now_ms());
        let (effects, errors) = host.run(id, docs, snap);
        self.apply_plugin_effects(effects, errors, ctx);
    }

    fn apply_plugin_effects(&mut self, effects: Vec<crate::plugins::Effect>, errors: Vec<String>, ctx: &egui::Context) {
        use crate::plugins::Effect;
        let now = crate::reading::now_ms();
        for e in effects {
            match e {
                Effect::Toast(m) => self.say(m, ctx),
                Effect::Jump { tab, para } => {
                    if let Some(t) = self.tabs.get_mut(tab) {
                        t.editor.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(para.min(t.editor.doc.paras.len().saturating_sub(1)), 0));
                        t.editor.scroll_to_cursor = true;
                        self.active = tab;
                        self.refocus_editor = true;
                    }
                }
                Effect::SetDocId { tab, id } => {
                    if let Some(t) = self.tabs.get_mut(tab) {
                        if t.editor.doc.doc_id.is_none() {
                            t.editor.doc.doc_id = Some(id.clone());
                            if let Some(p) = t.path.clone() {
                                self.stamp_doc_id(&p, &id);
                            }
                        }
                    }
                }
                Effect::Timer(op, arg) => {
                    use cardmirror_core::timer::Mode;
                    let rs = &mut self.settings.reading;
                    match op.as_str() {
                        "start" if !rs.timer.running => rs.timer.start(now),
                        "pause" if rs.timer.running => rs.timer.pause(now),
                        "reset" => rs.timer.reset((rs.prep_minutes * 60_000.0) as i64),
                        "selectMode" => {
                            let m = match arg.as_str() {
                                Some("speech") => Some(Mode::Speech),
                                Some("affPrep") => Some(Mode::AffPrep),
                                Some("negPrep") => Some(Mode::NegPrep),
                                _ => None,
                            };
                            if let Some(m) = m {
                                rs.timer.select(m, now);
                            }
                        }
                        "loadPreset" => {
                            if let Some(m) = arg.as_f64().filter(|m| *m > 0.0 && *m <= 600.0) {
                                rs.timer.load_preset(m, now);
                            }
                        }
                        "setActiveMs" => {
                            if let Some(ms) = arg.as_f64().filter(|v| *v >= 0.0 && *v <= 600.0 * 60_000.0) {
                                rs.timer.set_active_ms(ms as i64);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(e) = errors.into_iter().last() {
            self.say(format!("Plugin error — {e}"), ctx);
        }
    }

    /// Timer `onChanged` listeners: a new snapshot whenever it changes.
    fn plugin_timer_tick(&mut self, ctx: &egui::Context) {
        let Some(host) = self.plugins.as_ref().filter(|h| h.wants_timer()) else { return };
        let now = crate::reading::now_ms();
        let mut snap = crate::plugins::timer_snapshot(&self.settings.reading, now);
        // Compare without the clock reading, at whole seconds while running.
        let mut probe = snap.clone();
        probe["at"] = serde_json::Value::Null;
        for k in ["speechMs", "affPrepMs", "negPrepMs"] {
            probe[k] = serde_json::json!(probe[k].as_i64().unwrap_or(0) / 1000);
        }
        let key = probe.to_string();
        if self.plugin_timer_last.as_deref() == Some(key.as_str()) {
            return;
        }
        self.plugin_timer_last = Some(key);
        snap["at"] = serde_json::json!(now);
        let docs = self.plugin_docs();
        let (effects, errors) = host.notify_timer(snap, docs);
        self.apply_plugin_effects(effects, errors, ctx);
    }

    /// Run a custom style by its command id (`custom-style.<id>`) or id.
    fn run_style(&mut self, id: &str, ctx: &egui::Context) {
        let id = id.strip_prefix(cardmirror_core::custom_styles::COMMAND_PREFIX).unwrap_or(id);
        let Some(st) = self.settings.custom_styles.iter().find(|s| s.id == id).cloned() else { return };
        if !self.tabs[self.active].editor.apply_custom_style(&st) {
            self.say(format!("“{}” doesn't set any formatting yet (Settings, Custom styles).", st.name), ctx);
        }
    }

    /// A keyboard macro: its formatted content goes in the way a paste
    /// would; plain text is typed as is (no typing aids).
    fn run_macro(&mut self, i: usize) {
        let Some(m) = self.settings.keyboard_macros.get(i).cloned() else { return };
        let e = &mut self.tabs[self.active].editor;
        let paras = m.content_json.as_ref().map(cardmirror_core::native::paras_from_slice_json).filter(|p| p.iter().any(|x| !x.is_empty()));
        // An inline slice types into the line; a closed one goes in as blocks.
        let inline = m.content_json.as_ref().is_some_and(|j| j["openStart"].as_u64().unwrap_or(0) > 0);
        match paras {
            Some(p) if inline => e.paste_paras(&p),
            Some(p) => e.insert_blocks_at_cursor(&p),
            None if !m.text.is_empty() => e.insert_text(&m.text),
            None => {}
        }
    }

    /// Run a command by its id (keys, the Card and Doc menus).
    fn exec(&mut self, id: &str, ctx: &egui::Context) {
        use crate::editor::{CondenseMode, ShrinkMode};
        use crate::palette::Cmd;
        let a = self.active;
        let mut say: Option<String> = None;
        let mut copy: Option<RichClipboard> = None;
        let normal = self.settings.display.body_pt;
        if id.contains('.') && self.plugin_commands().iter().any(|c| c.id == id) {
            return self.run_plugin(id, ctx);
        }
        // Select Similar's shadow up and nothing selected: format commands
        // act on every match at once (`getOperatingRanges`).
        if self.on_shadow(id) {
            return;
        }
        // `repeatWithModY`: Redo with nothing to redo runs the last command again.
        if id == "redo" && self.settings.prefs.repeat_with_redo && !self.tabs[a].editor.can_redo() {
            if let Some(last) = self.last_command.clone() {
                return self.exec(&last, ctx);
            }
            return;
        }
        if !matches!(id, "undo" | "redo" | "save" | "saveAs") && !id.starts_with("open") && !id.starts_with("toggle") {
            self.last_command = Some(id.to_string());
        }
        // In a co-editing session undo and redo are the session's own: a step
        // never removes a card a partner has edited (`undo-guard.ts`).
        if matches!(id, "undo" | "redo") {
            let t = &mut self.tabs[a];
            if let Some(h) = t.collab.as_mut().filter(|h| !h.spectator) {
                // The worker must hold what's on screen before it undoes.
                let _ = h.tx.send(crate::collab::ToWorker::Local(t.editor.changes, cardmirror_core::collab::pm_doc_json(&t.editor.doc)));
                h.sent = t.editor.changes;
                let _ = h.tx.send(crate::collab::ToWorker::Undo { redo: id == "redo", n: t.editor.changes });
                return;
            }
        }
        if edit_cmd(&mut self.tabs[a].editor, id, self.settings.strip_highlight_on_clear) {
            return;
        }
        match id {
            "createFlashcard" => {
                let e = &mut self.tabs[a].editor;
                if e.sel.is_empty() {
                    self.say("Select text to anchor a flashcard.", ctx);
                    return;
                }
                let flat = cardmirror_core::learn::flatten(&e.doc);
                let anchor = cardmirror_core::learn::build_anchor(&flat, e.sel.from(), e.sel.to());
                // The card follows the file by its document id (stamped into
                // the file on disk once the card is made; an unsaved document
                // gets it on its first save).
                if e.doc.doc_id.is_none() {
                    e.doc.doc_id = Some(cardmirror_core::new_heading_id());
                }
                let doc_id = e.doc.doc_id.clone().unwrap_or_default();
                let t = &self.tabs[a];
                let format = match t.format {
                    Format::Cmir => "cmir",
                    Format::Docx => "docx",
                };
                let path = t.path.as_ref().map(|p| p.to_string_lossy().into_owned());
                self.learn.open_create(anchor, (doc_id, path, t.title.clone(), Some(format.into())));
                return;
            }
            "manageFlashcards" => {
                self.learn.manage_open = true;
                return;
            }
            "selectSimilar" => {
                let display = self.settings.display.clone();
                if let Some(m) = self.tabs[a].editor.select_similar(&display) {
                    self.say(m, ctx);
                }
                // Back to the document, so the format keys act on the matches.
                self.refocus_editor = true;
                return;
            }
            "applyHighlight" => return self.highlight_or_arm(false, ctx),
            "applyShading" => return self.highlight_or_arm(true, ctx),
            "toggleHoverSelect" => return self.toggle_hover(ctx),
            "toggleHatMode" => return self.toggle_hat(ctx),
            "togglePaintbrushHighlight" => return self.toggle_paintbrush(false, ctx),
            "togglePaintbrushShading" => return self.toggle_paintbrush(true, ctx),
            _ => {}
        }
        // The timer's keys act only while it shows (`timerCommand`).
        if id.starts_with("timer") && id != "timerToggleVisible" || id == "cycleTimerPreset" {
            let now = crate::reading::now_ms();
            let rs = &mut self.settings.reading;
            if id == "cycleTimerPreset" {
                let ids: Vec<&str> = cardmirror_core::timer::PROFILES.iter().map(|p| p.0).collect();
                let k = ids.iter().position(|p| *p == rs.timer_profile).map_or(0, |k| (k + 1) % ids.len());
                rs.apply_profile(ids[k]);
                let label = cardmirror_core::timer::PROFILES[k].1;
                self.say(format!("Timer preset: {label}"), ctx);
                return;
            }
            if !rs.timer.visible {
                return;
            }
            match id {
                "timerStartPause" => rs.timer.toggle(now),
                "timerPreset1" | "timerPreset2" | "timerPreset3" => {
                    let k = (id.as_bytes()[11] - b'1') as usize;
                    if let Some(&m) = rs.speech_presets.get(k).filter(|m| **m > 0.0) {
                        rs.timer.load_preset(m, now);
                        rs.timer.start(now);
                    }
                }
                "timerStartAffPrep" | "timerStartNegPrep" => {
                    let mode = if id == "timerStartAffPrep" { cardmirror_core::timer::Mode::AffPrep } else { cardmirror_core::timer::Mode::NegPrep };
                    rs.timer.select(mode, now);
                    rs.timer.start(now);
                }
                "timerReset" => {
                    let total = (rs.prep_minutes * 60_000.0) as i64;
                    rs.timer.reset(total);
                }
                _ => {}
            }
            return;
        }
        if id == "copyCurrentHeading" {
            match self.tabs[a].editor.current_heading_clip() {
                Some(c) => {
                    crate::clip::publish(ctx, &c, &self.settings.display);
                    self.clipboard = c;
                    self.say("Copied!", ctx);
                }
                None => self.say("Put the cursor in a card or under a heading first.", ctx),
            }
            return;
        }
        if id == "refreshLiveZone" || id == "detachLiveZone" {
            let e = &mut self.tabs[a].editor;
            match e.doc.paras[e.sel.head.para].zone {
                Some(z) => e.zone_action = Some(if id == "refreshLiveZone" { crate::editor::ZoneAction::Refresh(z) } else { crate::editor::ZoneAction::Detach(z) }),
                None => self.say("Put the cursor in a linked copy first.", ctx),
            }
            return;
        }
        if id == "applyEmphasisAndShading" {
            let pen = self.settings.colors.shading.clone();
            self.tabs[a].editor.emphasis_and_shading(pen.as_deref());
            return;
        }
        match id {
            "toggleReadingMarker" => self.tabs[a].editor.toggle_reading_marker(),
            "condenseDefault" => say = self.tabs[a].editor.condense_cmd(CondenseMode::Default).map(Into::into),
            "condenseNoIntegrity" => say = self.tabs[a].editor.condense_cmd(CondenseMode::Spaces).map(Into::into),
            "condenseNoIntegrityWithPilcrows" => say = self.tabs[a].editor.condense_cmd(CondenseMode::Pilcrows).map(Into::into),
            "uncondense" => say = self.tabs[a].editor.condense_cmd(CondenseMode::Uncondense).map(Into::into),
            "toggleCase" => say = self.tabs[a].editor.condense_cmd(CondenseMode::ToggleCase).map(Into::into),
            "condenseWithWarning" => say = self.tabs[a].editor.condense_cmd(CondenseMode::Warning).map(Into::into),
            "toggleVoice" => say = self.voice.toggle(&self.settings.voice, ctx),
            "calibrateVoice" => say = self.voice.calibrate(&self.settings.voice, ctx),
            "sendToFlowColumn" | "sendToFlowCell" | "sendHeadingsToFlowColumn" | "sendHeadingsToFlowCell" | "pullFromFlow" | "createFlow" | "startFlowHost" => {
                if !cfg!(windows) {
                    return self.say("The Verbatim Flow integration is Windows-only.", ctx);
                }
                let purpose = match id {
                    "pullFromFlow" => crate::flow::Purpose::Pull,
                    "createFlow" => {
                        self.say("Opening a new Flow…", ctx);
                        crate::flow::Purpose::Create
                    }
                    "startFlowHost" => crate::flow::Purpose::Start { silent: false },
                    _ => {
                        let e = &self.tabs[a].editor;
                        let cells = cardmirror_core::flow::cells(&e.doc, e.sel.from(), e.sel.to(), id.contains("Headings"), id.ends_with("Cell"));
                        if cells.is_empty() {
                            return self.say("Nothing to send — select some text first.", ctx);
                        }
                        crate::flow::Purpose::Send(cells)
                    }
                };
                self.flow.get_or_insert_with(crate::flow::Bridge::new).request(purpose, false);
                return;
            }
            "condenseAndShrink" => {
                let protect = self.settings.shrink_protects;
                say = self.tabs[a].editor.condense_and_shrink(normal, protect).map(Into::into);
            }
            "pasteCondensed" => {
                if let Ok(t) = arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                    self.tabs[a].editor.paste_condensed(&t);
                }
            }
            "shrinkToSize" => {
                let s = &self.settings;
                let (pt, b, af) = (s.shrink_to_pt.unwrap_or(4.0), s.shrink_to_before.clone().unwrap_or_else(|| SHRINK_TO_BEFORE.into()), s.shrink_to_after.clone().unwrap_or_else(|| SHRINK_TO_AFTER.into()));
                if !self.tabs[a].editor.shrink_to_size(&b, &af, pt) {
                    say = Some("Put the cursor in a card's body (or select cards) to shrink it.".into());
                }
            }
            "shrinkAll" => {
                let protect = self.settings.shrink_protects;
                if !self.tabs[a].editor.shrink_all(normal, protect) {
                    say = Some("Nothing to shrink here".into());
                }
            }
            "shrink" | "smartShrink" | "regrow" => {
                let mode = match id {
                    "shrink" => ShrinkMode::Cycle,
                    "smartShrink" => ShrinkMode::Smart,
                    _ => ShrinkMode::Regrow,
                };
                let protect = self.settings.shrink_protects;
                say = self.tabs[a].editor.shrink(mode, normal, protect).map(Into::into);
            }
            "sharedTimerLeave" => self.timer_share_menu(ctx),
            "unloadLocalCiteModel" => say = Some(if crate::citemodel::unload() { "Unloaded the local cite model." } else { "The local cite model isn\u{2019}t loaded." }.into()),
            "toggleLink" => say = self.tabs[a].editor.toggle_link().map(Into::into),
            "pasteAsText" => {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    if let Ok(t) = cb.get_text() {
                        // `condenseOnPaste`: Paste Text condenses as it pastes.
                        if self.settings.prefs.condense_on_paste {
                            self.tabs[a].editor.paste_condensed(&t);
                        } else {
                            self.tabs[a].editor.paste_plain(&t);
                        }
                    }
                }
            }
            "toggleNumberRole" | "toggleSubRole" | "toggleNumRestart" => {
                let e = &mut self.tabs[a].editor;
                let ok = match id {
                    "toggleNumberRole" => e.toggle_num_role(cardmirror_core::NumRole::Number),
                    "toggleSubRole" => e.toggle_num_role(cardmirror_core::NumRole::Sub),
                    _ => e.toggle_num_restart(),
                };
                if !ok {
                    say = Some("Put the cursor on a heading first.".into());
                }
            }
            // Card tools.
            "copyCardsWithMatchingCite" => match self.tabs[a].editor.matching_cite_cards() {
                Ok((c, m)) => {
                    copy = Some(c);
                    say = Some(m);
                }
                Err(m) => say = Some(m.into()),
            },
            "createReference" => {
                let opts = self.settings.colors.reference.clone();
                match self.tabs[a].editor.create_reference(&opts, &self.settings.display) {
                    Some(c) => {
                        copy = Some(c);
                        say = Some("Reference copied!".into());
                    }
                    None => say = Some("Create Reference: select body text inside a single card first.".into()),
                }
            }
            "unhighlightCard" => {
                if !self.tabs[a].editor.unhighlight_card() {
                    say = Some("Nothing highlighted in this card".into());
                }
            }
            "rehighlightCard" => {
                self.tabs[a].editor.rehighlight_card();
            }
            "highlightToShading" => {
                if !self.tabs[a].editor.convert_highlight(true) {
                    say = Some("No highlighting to convert here".into());
                }
            }
            "shadingToHighlight" => {
                if !self.tabs[a].editor.convert_highlight(false) {
                    say = Some("No background color to convert here".into());
                }
            }
            // Doc tools.
            "convertCitedAnalyticsToTags" => say = self.tabs[a].editor.analytics_to_tags(true).map(Into::into),
            "repairParagraphIntegrity" => match self.tabs[a].editor.repair_open() {
                Ok(()) => {
                    self.repair_text.clear();
                    self.repair_focus = true;
                }
                Err(m) => say = Some(m.into()),
            },
            "standardizeHighlight" | "standardizeShading" | "standardizeHighlightExcept" | "standardizeShadingExcept" => {
                let shading = id.contains("Shading");
                let c = self.settings.colors.clone();
                let except = id.ends_with("Except").then(|| if shading { c.shading_exception.clone() } else { c.highlight_exception.clone() });
                if !self.tabs[a].editor.standardize(shading, except.as_deref()) {
                    say = Some(if shading { "No background color to standardize" } else { "No highlighting to standardize" }.into());
                }
            }
            "resetDefaultColors" => {
                let c = self.settings.colors.clone();
                self.settings.display.highlight = c.default_highlight.clone();
                self.settings.colors.no_highlight = false;
                self.settings.colors.shading = Some(c.default_shading.clone());
            }
            // Files, view, sending.
            "openFind" | "openFindReplace" | "openFindByProximity" => self.open_find(id),
            "zoomIn" if self.flows.zoom_by(self.win_id, Some(10)) => {}
            "zoomOut" if self.flows.zoom_by(self.win_id, Some(-10)) => {}
            "zoomReset" if self.flows.zoom_by(self.win_id, None) => {}
            "zoomIn" => self.settings.display.zoom = (self.settings.display.zoom + 0.1).min(3.0),
            "zoomOut" => self.settings.display.zoom = (self.settings.display.zoom - 0.1).max(0.5),
            "zoomReset" => self.settings.display.zoom = 1.0,
            "sendToSpeechAtEnd" => self.send_to_speech_at(true, ctx),
            "sendToDropzone" => self.send_to_dropzone(ctx),
            "insertReceivedAtCursor" | "insertReceivedAtEnd" => {
                if self.settings.pairing_enabled {
                    self.insert_latest_received(id.ends_with("End"), ctx);
                }
            }
            "openQuickCardSearch" => self.open_palette(ctx),
            "quickCardTags" => self.toggle_qc_tags(ctx),
            "openCardCutter" => self.open_cut_panel(ctx),
            "aiCreateCite" => self.ai_create_cite(ctx),
            "aiCrossEx" => self.open_ai_panel(aipanels::Mode::CrossEx, ctx),
            "aiCredibility" => self.open_ai_panel(aipanels::Mode::Cred, ctx),
            "aiCrossExCard" => self.open_ai_panel_for_cursor(aipanels::Mode::CrossEx, ctx),
            "aiCredibilityCard" => self.open_ai_panel_for_cursor(aipanels::Mode::Cred, ctx),
            "reformatAllCites" => self.ai_reformat_all(ctx),
            "repairText" => self.ai_repair_text(ctx),
            "translate" => self.run_translate(ctx),
            "aiAskAboutSelection" => self.ai_ask_about_selection(ctx),
            "repairFormatting" => self.ai_repair_formatting(ctx),
            "aiCitePromptDefault" => self.ai_cite_preset(None, ctx),
            _ if id.starts_with("aiCitePromptPreset") => {
                let n = id["aiCitePromptPreset".len()..].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                self.ai_cite_preset(n, ctx)
            }
            "addCommentToSelection" => self.new_comment(ctx),
            "addNoteToSelection" => self.add_note(false, ctx),
            "addCutterContext" => self.add_note(true, ctx),
            "openCutterGuidance" => self.open_guidance(ctx),
            "insertImage" => {
                if let Some(p) = Self::pick_picture() {
                    self.insert_image_file(&p, ctx);
                }
            }
            "insertInDocCopy" => self.pick_zone_source(ctx, false),
            "insertSelfLiveZone" => {
                self.pick_zone_source(ctx, false);
                if let Some(p) = self.zone_pick.as_mut() {
                    p.live = true;
                }
            }
            "previewReceived" => self.preview_latest_received(ctx),
            "collabInviteStarred" => self.invite_starred(ctx),
            "openArchive" => {
                self.sharing.inbox_view = Some(crate::app::inbox::InboxView::open_archive());
            }
            "chromeScaleUp" => self.settings.chrome_scale_pct = (self.settings.chrome_scale_pct.max(50) / 10 * 10 + 10).min(300),
            "chromeScaleDown" => self.settings.chrome_scale_pct = (self.settings.chrome_scale_pct.max(60) / 10 * 10 - 10).max(50),
            "chromeScaleReset" => self.settings.chrome_scale_pct = 100,
            "checkLiveZoneSources" => {
                self.check_zones(a);
                say = Some("Checked linked copies.".into());
            }
            "flipQuoteDirection" => {
                if !self.tabs[a].editor.flip_quotes() {
                    say = Some("No curly quotes in the selection".into());
                }
            }
            "adjustFontSizeUp" | "adjustFontSizeDown" => {
                let d = self.settings.display.clone();
                let (e, by) = (&mut self.tabs[a].editor, if id == "adjustFontSizeUp" { 1 } else { -1 });
                if !e.in_cell(|e| { e.adjust_font_size(by, &d); }) {
                    e.adjust_font_size(by, &d);
                }
            }
            "setNavDepth1" | "setNavDepth2" | "setNavDepth3" | "setNavDepth4" => {
                self.settings.outline_max_level = id.as_bytes()[11] - b'0';
                self.settings.show_outline = true;
            }
            "wordCountSelection" => self.word_count_open = true,
            "insertTable" => {
                if let Some(p) = self.tabs[a].editor.insert_table(3, 3) {
                    self.table_win = Some(TableWin { para: p, cell: (0, 0), snapped: true });
                } else {
                    say = Some("This document can't be edited right now".into());
                }
            }
            "openCardToolsMenu" => self.open_menu = Some(0),
            "openDocToolsMenu" => self.open_menu = Some(1),
            "openTableMenu" | "addRowAfter" | "addRowBefore" | "deleteTableRow" | "addColumnAfter" | "addColumnBefore" | "deleteTableColumn" | "deleteTable" | "mergeTableCells" | "mergeTableCellsDown" | "splitTableCell" => {
                let ed = &self.tabs[a].editor;
                let typing = ed.cell_at_caret();
                // Several cells selected: rows and columns are all of theirs.
                let several = ed.cells_selected().map(|s| s.1).filter(|&(t, l, b, w)| (b - t, w - l) != (1, 1));
                let at = typing.map_or(ed.sel.head.para, |t| t.0);
                let Some(mut g) = ed.table_grid(at) else {
                    self.say("Put the cursor on a table first", ctx);
                    return;
                };
                let open = self.table_win.as_ref().is_some_and(|w| w.para == at);
                let (mut r, mut c) = self.table_win.as_ref().filter(|w| w.para == at).map(|w| w.cell).unwrap_or((0, 0));
                if let Some((_, tr, tc)) = typing {
                    (r, c) = (tr, tc);
                } else if !open {
                    // Not open: "after" and delete act on the last row / column, "before" on the first.
                    r = if id.contains("After") || id.starts_with("delete") { g.rows() - 1 } else { 0 };
                    c = if id.contains("After") || id.starts_with("delete") { g.cols() - 1 } else { 0 };
                }
                r = r.min(g.rows() - 1);
                c = c.min(g.cols() - 1);
                if let Some((t, l, b, w)) = several {
                    (r, c) = if id.ends_with("After") { (b - 1, w - 1) } else { (t, l) };
                }
                let before = self.table_win.as_ref().map(|w| w.snapped).unwrap_or(false);
                let mut changed = true;
                match id {
                    "openTableMenu" => changed = false,
                    // After a merged cell means after all of it.
                    "addRowAfter" => {
                        let (or, oc) = g.origin(r, c);
                        g.insert_row(or + g.spans[or][oc].1.max(1) as usize)
                    }
                    "addRowBefore" => g.insert_row(g.origin(r, c).0),
                    "deleteTableRow" if several.is_some_and(|(t, _, b, _)| b - t < g.rows()) => (0..several.map_or(0, |s| s.2 - s.0)).for_each(|_| g.delete_row(r)),
                    "deleteTableColumn" if several.is_some_and(|(_, l, _, w)| w - l < g.cols()) => (0..several.map_or(0, |s| s.3 - s.1)).for_each(|_| g.delete_col(c)),
                    "deleteTableRow" if several.is_none() && g.rows() > 1 => g.delete_row(r),
                    "addColumnAfter" => {
                        let (or, oc) = g.origin(r, c);
                        g.insert_col(oc + g.spans[or][oc].0.max(1) as usize)
                    }
                    "addColumnBefore" => g.insert_col(g.origin(r, c).1),
                    "deleteTableColumn" if several.is_none() && g.cols() > 1 => g.delete_col(c),
                    "mergeTableCells" | "mergeTableCellsDown" if several.is_some() => several.into_iter().for_each(|s| g.merge_rect(s)),
                    "mergeTableCells" | "mergeTableCellsDown" | "splitTableCell" => {
                        let res = match id {
                            "splitTableCell" => g.split(r, c),
                            "mergeTableCellsDown" => g.merge(r, c, true),
                            _ => g.merge(r, c, false),
                        };
                        if let Err(m) = res {
                            self.say(m, ctx);
                            changed = false;
                        } else {
                            let o = g.origin(r, c);
                            (r, c) = o;
                        }
                    }
                    "deleteTable" => {
                        self.tabs[a].editor.delete_table(at);
                        self.table_win = None;
                        return;
                    }
                    "deleteTableRow" | "deleteTableColumn" => {
                        // The last row or column: deleting it deletes the table (as on the desktop).
                        self.tabs[a].editor.delete_table(at);
                        self.table_win = None;
                        return;
                    }
                    _ => {}
                }
                if changed {
                    self.tabs[a].editor.set_table_grid(at, g, !before);
                }
                if typing.is_some() && !open && id != "openTableMenu" {
                    self.tabs[a].editor.enter_cell(at, r, c);
                    return;
                }
                self.table_win = Some(TableWin { para: at, cell: (r, c), snapped: before || changed });
            }
            "openShortcutsReference" => self.shortcuts_open = true,
            "startUiTour" => self.tour = Some(0),
            "openDownfile" => self.downfile_pick = Some(Default::default()),
            "toggleRoundMode" => self.toggle_round_mode(),
            "roundModeHistory" => self.round.ask = Some(roundui::Ask::History),
            "exportRoundModeLog" => self.export_round_log(ctx),
            "checkForUpdates" => {
                self.updater.check(true, ctx);
                self.updater.tell = true;
                say = Some("Checking for updates\u{2026}".into());
            }
            "showPerformanceStats" => self.perf_open = true,
            "newSpeechDocument" => self.speech_prompt = Some(String::new()),
            "selectSpeechDoc" => self.speech_pick = true,
            "markActiveAsSpeech" | "markSpeechDoc" if self.flows.focused(self.win_id) => {
                let on = !self.flows.speech;
                self.flows.set_speech(self.win_id, on);
            }
            "markActiveAsSpeech" | "markSpeechDoc" => {
                let uid = self.tabs[a].uid;
                self.speech = if self.speech == Some(uid) { None } else { Some(uid) };
                say = Some(if self.speech.is_some() { "This is now the speech document" } else { "No speech document" }.into());
            }
            "openHighlightPicker" => self.picker = Some(0),
            "openShadingPicker" => self.picker = Some(1),
            "openFontColorPicker" => self.picker = Some(2),
            "openFontSizePicker" => self.picker = Some(3),
            "applyFontColor" => {
                let fc = self.settings.colors.font.clone();
                let e = &mut self.tabs[a].editor;
                if !e.run_on_shadow(|e| { e.set_font_color(fc.as_deref()); }) { e.set_font_color(fc.as_deref()); }
            }
            "alphabetizeSelectedHeadings" => {
                let starts = self.outline_sel.clone();
                if !self.tabs[a].editor.alphabetize_sections(&starts) {
                    say = Some("Select two or more headings in the outline first".into());
                }
            }
            "convertCardsToReadMode" => {
                let o = self.settings.display.read;
                let n = self.tabs[a].editor.convert_cards_to_read_mode(&o);
                say = Some(if n == 0 { "Put the cursor in a card (or select some) first".to_string() } else { format!("Converted {n} card{} to read mode", if n == 1 { "" } else { "s" }) });
            }
            "toggleAutosave" => {
                self.set_autosave(a, !self.tabs[a].autosave);
                say = Some(if self.tabs[a].autosave { "Autosave on" } else { "Autosave off" }.into());
            }
            "toggleParagraphIntegrity" => {
                self.settings.integrity_off = !self.settings.integrity_off;
                say = Some(if self.settings.integrity_off { "Paragraph integrity off" } else { "Paragraph integrity on" }.into());
            }
            "cycleTheme" => {
                // System -> Light -> Dark -> System, as the desktop's Cycle Theme.
                let next = match self.settings.display.theme.as_str() {
                    "system" => "light",
                    "light" => "dark",
                    _ => "system",
                };
                self.settings.display.theme = next.into();
                say = Some(format!("Theme: {}", match next { "light" => "Light", "dark" => "Dark", _ => "System" }));
            }
            "openJournalsFolder" => match crate::persist::recovery_dir() {
                Some(d) => {
                    let _ = std::fs::create_dir_all(&d);
                    reveal_path(&d);
                }
                None => say = Some("No recovery folder on this system".into()),
            },
            "openContainingFolder" => match self.tabs[a].path.clone() {
                Some(p) => reveal_path(p.parent().unwrap_or(&p)),
                None => say = Some("This document hasn't been saved yet".into()),
            },
            "focusSlot1" | "focusSlot2" | "focusSlot3" => self.focus_slot_index((id.as_bytes()[9] - b'1') as usize),
            "sendDocToSlot1" | "sendDocToSlot2" | "sendDocToSlot3" => self.send_doc_to_slot((id.as_bytes()[13] - b'1') as usize),
            "hideSlot" => self.hide_focused_slot(ctx),
            "revealAllSlots" => self.slot_hidden = [false; 3],
            "toggleSlotExpand" => self.toggle_slot_expand(),
            "cycleDocNext" => self.cycle_slot_doc(1),
            "cycleDocPrev" => self.cycle_slot_doc(-1),
            "switchWindow" => self.switch_window(ctx),
            "goHome" => self.go_home(),
            "newWindow" => self.new_window_view(ctx),
            "saveWorkspace" => self.save_current_layout(ctx),
            "reopenWorkspace" => self.reopen_last_workspace(ctx),
            "arrangeWindows" => self.arrange_windows(ctx),
            _ if crate::placement::request_for(id).is_some() => self.place_window(crate::placement::request_for(id).unwrap(), ctx),
            "minimizeWindow" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            // Collaboration.
            "collabStartSession" => {
                if self.tabs[a].collab.is_none() {
                    self.start_session(ctx);
                }
            }
            "joinSharedFlow" => self.join_shared_flow(None),
            "collabJoinSession" => self.collab_join = Some(String::new()),
            "collabCopyShareCode" | "collabCopyInviteLink" | "collabCopyViewCode" | "collabCopyViewLink" => match self.tabs[a].collab.as_ref() {
                None => say = Some("This document has no active session".into()),
                Some(h) => {
                    let text = match id {
                        "collabCopyShareCode" => Some(h.share_code.clone()),
                        "collabCopyInviteLink" => Some(h.join_link.clone()),
                        "collabCopyViewCode" => Some(h.view_code()),
                        _ => h.view_link(),
                    };
                    match text {
                        Some(t) => {
                            ctx.copy_text(t);
                            say = Some(if id.contains("View") { "Copied: whoever joins with it watches, without editing." } else { "Copied." }.into());
                        }
                        None => {
                            self.collab_share_open = true; // shows the view link once the pass arrives
                        }
                    }
                }
            },
            "collabEndSession" => {
                if let Some(h) = self.tabs[a].collab.as_ref() {
                    let host = h.host;
                    self.leave_session(a, host);
                }
            }
            // The rest are the palette's commands.
            other => {
                let cmd = match other {
                    "newDocument" => Cmd::New,
                    "openFile" => Cmd::Open,
                    "save" => Cmd::Save,
                    "saveAs" => Cmd::SaveAs,
                    "saveSendDoc" => Cmd::SaveSend,
                    "saveReadDoc" => Cmd::SaveRead,
                    "saveMarkedCards" => Cmd::SaveMarked,
                    "saveStarredDoc" => Cmd::SaveStarred,
                    "printDocument" => Cmd::Print,
                    "reloadFromDisk" => Cmd::Reload,
                    "recoverPreviousVersion" => Cmd::Recover,
                    "closeDocOrWindow" => Cmd::CloseTab,
                    "openSettings" => Cmd::Settings,
                    "addQuickCard" => Cmd::AddQuickCard,
                    "addQuickCardFromFile" => Cmd::AddQuickCardFromFile,
                    "manageQuickCards" => Cmd::ManageQuickCards,
                    "insertFootnote" => Cmd::InsertFootnote,
                    "insertLiveZone" => Cmd::LinkedCopyFromFile,
                    "refreshAllLiveZones" => Cmd::RefreshLinkedCopies,
                    "toggleReadMode" => Cmd::ReadMode,
                    "toggleReaderView" => Cmd::ReadingView,
                    "timerToggleVisible" => Cmd::Timer,
                    "toggleAutoScroll" => Cmd::AutoScroll,
                    "sendToSpeechAtCursor" => Cmd::SendToSpeech,
                    "toggleNavPane" => Cmd::Outline,
                    "toggleCommentsVisible" => Cmd::Comments,
                    "markCards" => Cmd::MarkCard,
                    "copyPreviousCite" => Cmd::CopyPreviousCite,
                    "extractCard" => Cmd::ExtractCard,
                    "extractUndertag" => Cmd::ExtractUndertag,
                    "lockHighlighting" => Cmd::LockHighlighting,
                    "convertAnalyticsToTags" => Cmd::ConvertAnalytics,
                    "fixFormattingGaps" => Cmd::FixFormattingGaps,
                    "selectSimilar" => Cmd::SelectSimilar,
                    "createFlashcard" => Cmd::CreateFlashcard,
                    "manageFlashcards" => Cmd::ManageFlashcards,
                    "removeHyperlinks" => Cmd::RemoveHyperlinks,
                    "linkUrls" => Cmd::LinkUrls,
                    "refreshFileSearchIndex" => Cmd::RebuildIndex,
                    "sendToStarred" => Cmd::SendToStarred,
                    "sendToRecipient" => Cmd::SendToRecipient,
                    "openInbox" => Cmd::OpenInbox,
                    _ => return,
                };
                self.run_cmd(cmd, ctx);
            }
        }
        if let Some(c) = copy {
            crate::clip::publish(ctx, &c, &self.settings.display);
            self.clipboard = c;
        }
        if let Some(m) = say {
            self.say(m, ctx);
        }
    }

    fn file_menu_items(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Menu labels carry each command's current key.
        let hint: std::collections::HashMap<&str, String> = [
            ("newDocument", "New"), ("openFile", "Open…"), ("reloadFromDisk", "Reload From Disk"), ("printDocument", "Print…"),
            ("saveSendDoc", "Save Send Doc"), ("saveReadDoc", "Save Read Doc"), ("saveMarkedCards", "Save Marked Cards"),
            ("saveStarredDoc", "Save Starred Doc"), ("save", "Save"), ("saveAs", "Save As…"), ("openQuickCardSearch", "Search Everything"),
            ("closeDocOrWindow", "Close tab"),
        ]
        .into_iter()
        .map(|(id, l)| (id, self.with_key(l, id)))
        .collect();
        {
            if ui.button(&hint["newDocument"]).clicked() {
                self.new_tab();
                ui.close();
            }
            if ui.button("New window").on_hover_text("Open another window with a live view of this document").clicked() {
                ui.close();
                let ctx = ui.ctx().clone();
                self.new_window_view(&ctx);
            }
            if ui.button(&hint["openFile"]).clicked() {
                ui.close();
                self.open_dialog(None);
            }
            ui.menu_button("Open recent", |ui| {
                let recent = self.settings.recent.clone();
                if recent.is_empty() {
                    ui.label("No recent files");
                }
                for p in recent {
                    if ui.button(p.display().to_string()).clicked() {
                        ui.close();
                        self.open_picked(&p);
                    }
                }
            });
            if ui.button(&hint["reloadFromDisk"]).on_hover_text("Replace the document with what's saved in its file").clicked() {
                ui.close();
                self.reload_from_disk_cmd(ctx);
            }
            if ui.button("Recover Previous Version…").on_hover_text("Browse the saved versions of this document").clicked() {
                ui.close();
                let tab = &self.tabs[self.active];
                let (doc, title) = (tab.editor.doc.clone(), tab.title.clone());
                if let Err(msg) = self.versions.open(&doc, &title, ctx) {
                    self.say(msg, ctx);
                }
            }
            if ui.button("Compare documents…").on_hover_text("A line-by-line diff of two documents, or merge them into a new file").clicked() {
                ui.close();
                self.compare.open = true;
            }
            if ui.button("Downfile…").on_hover_text("Bring changes from a canon file into your own copy, side by side").clicked() {
                ui.close();
                self.downfile_pick = Some(Default::default());
            }
            if ui.button("Clean .docx files…").on_hover_text("Clean a .docx's styles to the Verbatim standard").clicked() {
                ui.close();
                self.clean.open = true;
            }
            if ui.button(&hint["printDocument"]).clicked() {
                ui.close();
                self.print_doc(ctx);
            }
            ui.menu_button("Save a copy", |ui| {
                for (p, label) in [
                    (Preset::Send, &hint["saveSendDoc"]),
                    (Preset::Read, &hint["saveReadDoc"]),
                    (Preset::Marked, &hint["saveMarkedCards"]),
                    (Preset::Starred, &hint["saveStarredDoc"]),
                ] {
                    if ui.button(label.as_str()).clicked() {
                        ui.close();
                        self.save_preset(p, ctx);
                    }
                }
            });
            ui.separator();
            if ui.button(&hint["save"]).clicked() {
                ui.close();
                self.request_save(self.active, false, ctx);
            }
            if ui.button(&hint["saveAs"]).clicked() {
                ui.close();
                self.request_save(self.active, true, ctx);
            }
            ui.separator();
            if ui.button("Add Quick Card…").clicked() {
                ui.close();
                self.open_qc_add(ctx);
            }
            if ui.button(&hint["openQuickCardSearch"]).clicked() {
                ui.close();
                self.open_palette(ctx);
            }
            if ui.button("Search Quick Cards…").clicked() {
                ui.close();
                self.open_palette(ctx);
                self.palette.show_query("q ");
            }
            if ui.button("Add Quick Card from File…").clicked() {
                ui.close();
                self.pick_qc_file(ctx);
            }
            if ui.button("Manage Quick Cards…").clicked() {
                ui.close();
                self.qc_manage = true;
            }
            ui.separator();
            if ui.button("Insert linked copy from file…").clicked() {
                ui.close();
                self.pick_zone_source(ctx, true);
            }
            if ui.button("Insert linked copy from this document…").clicked() {
                ui.close();
                self.pick_zone_source(ctx, false);
            }
            if ui.button("Refresh all linked copies").clicked() {
                ui.close();
                self.refresh_all_zones(ctx);
            }
            if ui.button("Check linked copies for source changes").clicked() {
                ui.close();
                self.check_zones(self.active);
                self.say("Checked linked copies.", ctx);
            }
            ui.separator();
            if ui.button("Insert footnote").clicked() {
                ui.close();
                self.tabs[self.active].editor.insert_note(false);
            }
            if ui.button("Insert endnote").clicked() {
                ui.close();
                self.tabs[self.active].editor.insert_note(true);
            }
            if ui.button("Insert picture…").clicked() {
                ui.close();
                if let Some(p) = Self::pick_picture() {
                    self.insert_image_file(&p, ctx);
                }
            }
            ui.separator();
            if ui.button("Settings…").clicked() {
                self.show_settings = true;
                ui.close();
            }
            if ui.button(&hint["closeDocOrWindow"]).clicked() {
                ui.close();
                self.request_close_tab(self.active);
            }
        }
    }

    fn collab_menu_items(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        {
            let in_session = self.tabs[self.active].collab.is_some();
            if !in_session && ui.button("Start a session…").clicked() {
                ui.close();
                self.start_session(ctx);
            }
            if ui.button("Join or rejoin a session…").clicked() {
                ui.close();
                self.collab_join = Some(String::new());
            }
            if in_session {
                if ui.button("Invite…").clicked() {
                    ui.close();
                    self.collab_share_open = true;
                }
                if ui.button("Copy view code (spectators)").on_hover_text("Whoever joins with it watches, without editing").clicked() {
                    ui.close();
                    let code = self.tabs[self.active].collab.as_ref().map(|h| h.view_code()).unwrap_or_default();
                    ctx.copy_text(code);
                    self.say("View code copied: whoever joins with it watches, without editing.", ctx);
                }
                let host = self.tabs[self.active].collab.as_ref().is_some_and(|h| h.host);
                let spectator = self.tabs[self.active].collab.as_ref().is_some_and(|h| h.spectator);
                if ui.button(if spectator { "Stop watching" } else if host { "End session" } else { "Leave session" }).clicked() {
                    ui.close();
                    self.leave_session(self.active, host);
                }
            }
        }
    }

    /// The ribbon, laid out as the desktop app's (`index.html` `#ribbon`):
    /// two-row panels of icon buttons left to right, the shortcuts /
    /// settings / timer / home grid on the far right. A window too narrow
    /// for every panel drops the optional ones (custom buttons first), as
    /// the desktop's narrow cascade does, rather than wrapping.
    fn ribbon(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use crate::chrome::{REM, ROW_GAP, ROW_H};
        let full = ui.available_rect_before_wrap();
        let h = 2.0 * ROW_H + ROW_GAP;
        let grid_w = 2.0 * 1.6 * REM + 3.0;
        // The timer sits left of the right-hand grid, after a rule.
        let timer = self.settings.reading.timer.visible && !self.settings.reading.timer.popped_out;
        let timer_w = if timer { crate::reading::timer_width(ui, &self.settings.reading) } else { 0.0 };
        let right_w = grid_w + if timer { timer_w + 7.4 + 12.8 } else { 0.0 };
        // Which panels fit: drop from the end of the cascade until they do.
        let mut panels: Vec<&'static str> = vec!["file", "speech", "quickcards", "styles", "cite", "colors", "docmenu", "undo", "marks", "table", "numbering", "view", "panes", "comments"];
        // The ribbon settings (Appearance): the general word-processor
        // buttons, the numbering cluster, the character styles, the
        // formatting panel, and the Quick Cards cluster.
        {
            let pr = &self.settings.prefs;
            panels.retain(|p| match *p {
                "undo" | "marks" | "table" => pr.extra_formatting,
                "numbering" => pr.extra_formatting && pr.numbering_buttons,
                "cite" => pr.character_styles,
                "styles" => pr.panel_mode != "hidden",
                "quickcards" => pr.quick_card_buttons,
                _ => true,
            });
        }
        if !self.settings.ribbon_custom.is_empty() {
            panels.push("custom");
        }
        let budget = full.width() - right_w - 12.0;
        let widths: std::collections::HashMap<&str, f32> = ui.data(|d| d.get_temp(egui::Id::new("ribbon-widths"))).unwrap_or_default();
        // Same hide order as the desktop's ribbon resizer (least essential
        // first); the speech, doc-menu and panes groups never drop.
        let hide_order: [&[&str]; 9] = [
            &["comments"],
            &["cite"],
            &["styles"],
            &["numbering"],
            &["custom"],
            &["undo", "marks", "table"],
            &["colors"],
            &["file"],
            &["view"],
        ];
        for group in hide_order {
            let total: f32 = panels.iter().map(|p| widths.get(p).copied().unwrap_or(0.0)).sum();
            if total <= budget {
                break;
            }
            panels.retain(|p| !group.contains(p));
        }
        let top = full.min.y + (full.height().max(h) - h) / 2.0;
        let left = egui::Rect::from_min_size(egui::pos2(full.min.x, top), egui::vec2(full.width() - right_w, h));
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(egui::Layout::left_to_right(egui::Align::Min)));
        lui.set_clip_rect(left.intersect(ui.clip_rect()));
        lui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let mut new_widths = widths.clone();
        for p in &panels {
            let x0 = lui.cursor().min.x;
            // While the flow has the keyboard its styles take the place of
            // the document's.
            match *p {
                "styles" if self.flows.focused(self.win_id) => self.flows.styles(&mut lui, self.win_id),
                "cite" if self.flows.focused(self.win_id) => {}
                p => self.ribbon_panel(&mut lui, ctx, p),
            }
            new_widths.insert(p, lui.cursor().min.x - x0);
        }
        // Re-lay out only on a real change: float widths jitter by a hair
        // between frames, and an exact compare would redraw forever.
        let moved = new_widths.len() != widths.len() || new_widths.iter().any(|(k, w)| widths.get(k).is_none_or(|o| (o - w).abs() > 0.5));
        if moved {
            ui.data_mut(|d| d.insert_temp(egui::Id::new("ribbon-widths"), new_widths));
            ctx.request_repaint();
        }
        // The right grid.
        let right = egui::Rect::from_min_size(egui::pos2(full.max.x - grid_w, top), egui::vec2(grid_w, h));
        if timer {
            let tk = crate::chrome::tokens_ui(ui);
            let x = full.max.x - right_w;
            ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, top), egui::vec2(1.0, h)), 0.0, tk.border_soft);
            let now = crate::reading::now_ms();
            let pace = crate::reading::pace_row(&self.settings.reading, self.tabs.get(self.active).map(|t| &t.editor), now);
            let w = crate::reading::timer_panel(ui, egui::pos2(x + 7.4, top), &mut self.settings.reading, pace, false);
            if (w - timer_w).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(egui::Id::new("timer-width"), w));
                ctx.request_repaint();
            }
            if self.settings.reading.timer.running {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::top_down(egui::Align::Min)));
        self.ribbon_right(&mut rui, ctx);
        ui.allocate_rect(egui::Rect::from_min_max(full.min, egui::pos2(full.max.x, top + h)), egui::Sense::hover());
    }

    /// Two rows of controls: `top` then `bottom`, each left to right.
    fn ribbon_rows(ui: &mut egui::Ui, mut row: impl FnMut(&mut egui::Ui, usize)) {
        use crate::chrome::{COL_GAP, ROW_GAP};
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(COL_GAP, ROW_GAP);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(COL_GAP, 0.0);
                row(ui, 0)
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(COL_GAP, 0.0);
                row(ui, 1)
            });
        });
    }

    fn ribbon_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, which: &str) {
        use crate::chrome::{icon_btn, job, job_width, panel_gap, panel_rule, text_btn, REM, ROW_H};
        let tk = crate::chrome::tokens_ui(ui);
        let ib = 1.5 * REM; // `.ribbon-button-stack button` / `.ribbon-doc-ops-btn` width
        let tip = |s: &Self, label: &str, id: &str| s.with_key(label, id);
        let mut run: Option<&'static str> = None;
        match which {
            "file" => {
                let has_path = self.tabs[self.active].path.is_some();
                let auto = self.tabs[self.active].autosave;
                let (t_open, t_new, t_save) = (tip(self, "Open a document", "openFile"), tip(self, "New document", "newDocument"), tip(self, "Save", "save"));
                let mut toggle_auto = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(crate::chrome::COL_GAP, 0.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                        if icon_btn(ui, "open", ib, ROW_H, 0.78 * REM, false, true).on_hover_text(&t_open).clicked() {
                            run = Some("openFile");
                        }
                        if icon_btn(ui, "new", ib, ROW_H, 0.78 * REM, false, true).on_hover_text(&t_new).clicked() {
                            run = Some("newDocument");
                        }
                    });
                    // With panes, each has its own pair in its title bar.
                    if self.settings.workspace {
                        return;
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                        if icon_btn(ui, "save", ib, ROW_H, 0.78 * REM, false, true).on_hover_text(&t_save).clicked() {
                            run = Some("save");
                        }
                        let t = if !has_path { "Save the document once to turn on autosave" } else if auto { "Autosave is on — click to turn off" } else { "Autosave is off — click to turn on" };
                        if icon_btn(ui, "autosave", ib, ROW_H, 0.78 * REM, auto, has_path).on_hover_text(t).clicked() {
                            toggle_auto = true;
                        }
                    });
                });
                if toggle_auto {
                    self.set_autosave(self.active, !self.tabs[self.active].autosave);
                }
            }
            "speech" => {
                crate::chrome::panel_rule_at(ui, 0.2, 0.4);
                let marked = self.speech == Some(self.tabs[self.active].uid);
                let tips = [
                    tip(self, "New speech document", "newSpeechDocument"),
                    tip(self, "Mark / unmark the active doc as the speech doc", "markActiveAsSpeech"),
                    tip(self, "Send to speech doc at cursor", "sendToSpeechAtCursor"),
                    tip(self, "Send to speech doc at end", "sendToSpeechAtEnd"),
                ];
                Self::ribbon_rows(ui, |ui, r| {
                    let items: [(&str, &'static str, bool); 2] = if r == 0 { [("mic", "newSpeechDocument", false), ("speech-mark", "markActiveAsSpeech", marked)] } else { [("send-cursor", "sendToSpeechAtCursor", false), ("send-end", "sendToSpeechAtEnd", false)] };
                    for (k, (icon, id, on)) in items.into_iter().enumerate() {
                        if icon_btn(ui, icon, ib, ROW_H, 0.78 * REM, on, true).on_hover_text(&tips[r * 2 + k]).clicked() {
                            run = Some(id);
                        }
                    }
                });
            }
            "styles" => {
                panel_rule(ui);
                let e = &self.tabs[self.active].editor;
                let kind = e.doc.paras[e.sel.head.para].kind;
                let (analytic, undertag) = if ui.visuals().dark_mode { (Color32::from_rgb(0x8a, 0xa9, 0xd1), Color32::from_rgb(0x8f, 0xb3, 0x77)) } else { (Color32::from_rgb(0x1f, 0x38, 0x64), Color32::from_rgb(0x38, 0x56, 0x23)) };
                // Column-major: Pocket / Tag, Hat / Block, Analytic / Undertag.
                let cells: [[(&str, &'static str, Kind); 3]; 2] = [
                    [("Pocket", "setPocket", Kind::Pocket), ("Hat", "setHat", Kind::Hat), ("Analytic", "setAnalytic", Kind::Analytic)],
                    [("Tag", "setTag", Kind::Tag), ("Block", "setBlock", Kind::Block), ("Undertag", "setUndertag", Kind::Undertag)],
                ];
                let size = 0.78 * REM;
                // `formattingPanelPreview` off: plain names, no style shown.
                let preview = self.settings.prefs.panel_preview;
                let mode = self.settings.prefs.panel_mode.clone();
                let face = |ui: &egui::Ui, label: &str, k: Kind| {
                    let mut f = crate::chrome::fmt(size, false, tk.text);
                    if !preview {
                        let _ = ui;
                        return job(label, f);
                    }
                    f.font_id.family = crate::chrome::ui_face(k != Kind::Undertag, k == Kind::Undertag);
                    match k {
                        Kind::Block => f.underline = egui::Stroke::new(1.0_f32, tk.text),
                        Kind::Analytic => f.color = analytic,
                        Kind::Undertag => {
                            f.color = undertag;
                        }
                        _ => {}
                    }
                    let _ = ui;
                    job(label, f)
                };
                // Equal columns (`repeat(3, 1fr)`), at least 3rem.
                let col_w = cells.iter().flatten().map(|(l, _, k)| job_width(ui, &face(ui, l, *k))).fold(0.0_f32, f32::max) + 0.45 * REM * 2.0 + 2.0;
                let col_w = col_w.max(3.0 * REM);
                let keys: Vec<String> = cells.iter().flatten().map(|(_, id, _)| crate::keymap::keys_for(id, &self.settings.key_overrides).first().map(|k| crate::keymap::display(k)).unwrap_or_default()).collect();
                let mut all: Option<cardmirror_core::similar::StyleSel> = None;
                // `formattingPanelMode`: names (with the key badge), keys, or both.
                let shown_label = |label: &str, key: &str| -> String {
                    match mode.as_str() {
                        "shortcuts" if !key.is_empty() => key.to_string(),
                        "both" if !key.is_empty() => format!("{label} \u{b7} {key}"),
                        _ => label.to_string(),
                    }
                };
                let col_w = if mode == "labels" { col_w } else { cells.iter().flatten().enumerate().map(|(n, (l, _, k))| job_width(ui, &face(ui, &shown_label(l, &keys[n]), *k))).fold(0.0_f32, f32::max) + 0.45 * REM * 2.0 + 2.0 };
                Self::ribbon_rows(ui, |ui, r| {
                    for (c, (label, id, k)) in cells[r].iter().enumerate() {
                        let text = shown_label(label, &keys[r * 3 + c]);
                        let (resp, rect) = text_btn(ui, face(ui, &text, *k), col_w, ROW_H, kind == *k);
                        if !preview {
                        } else if *k == Kind::Pocket {
                            // `border-width: 2px` in the emphasis-box color.
                            ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(2.0_f32, tk.text), egui::StrokeKind::Inside);
                        }
                        if *k == Kind::Hat && preview {
                            // The double underline (`text-decoration: underline double`).
                            let g = ui.painter().layout_job(face(ui, &text, *k));
                            crate::chrome::text_lines(ui.painter(), rect.center() - g.size() / 2.0, &g, size, tk.text, crate::chrome::TextLines { under: 2, ..Default::default() });
                        }
                        let key = &keys[r * 3 + c];
                        if !key.is_empty() && mode == "labels" {
                            crate::chrome::key_badge(ui, rect, key);
                        }
                        let resp = resp.on_hover_text(format!("{label}{}  — right-click: select every {}", if key.is_empty() { String::new() } else { format!(" ({key})") }, label.to_lowercase()));
                        if resp.clicked() {
                            run = Some(id);
                        }
                        if resp.secondary_clicked() {
                            all = Some(cardmirror_core::similar::StyleSel::Block(*k));
                        }
                    }
                });
                if let Some(sel) = all {
                    if !self.tabs[self.active].editor.select_all_of_style(sel) {
                        self.say("None in this document.", ctx);
                    }
                    self.refocus_editor = true;
                }
            }
            "cite" => {
                ui.add_space(0.35 * REM + 0.4 * REM);
                let e = &self.tabs[self.active].editor;
                let h = e.sel.head;
                let ev = e.doc.paras[h.para].marks_at(h.offset.saturating_sub(1)).evidence;
                let size = 0.78 * REM;
                let cells: [[(&str, &'static str, Option<Evidence>); 2]; 2] = [
                    [("Cite", "applyCite", Some(Evidence::Cite)), ("Emphasis", "applyEmphasis", Some(Evidence::Emphasis))],
                    [("Underline", "applyUnderline", Some(Evidence::Underline)), ("Clear", "clearToNormal", None)],
                ];
                let face = |label: &str, ev: Option<Evidence>| {
                    let mut f = crate::chrome::fmt(size, false, tk.text);
                    f.font_id.family = crate::chrome::ui_face(matches!(ev, Some(Evidence::Cite | Evidence::Emphasis)), false);
                    if matches!(ev, Some(Evidence::Underline) | Some(Evidence::Emphasis)) {
                        f.underline = egui::Stroke::new(1.0_f32, tk.text);
                    }
                    job(label, f)
                };
                let pad = 0.45 * REM * 2.0 + 2.0;
                let col_w: Vec<f32> = (0..2).map(|c| (0..2).map(|r| job_width(ui, &face(cells[r][c].0, cells[r][c].2)) + pad).fold(3.0 * REM, f32::max)).collect();
                let keys: Vec<String> = cells.iter().flatten().map(|(_, id, _)| crate::keymap::keys_for(id, &self.settings.key_overrides).first().map(|k| crate::keymap::display(k)).unwrap_or_default()).collect();
                let mut all = None;
                Self::ribbon_rows(ui, |ui, r| {
                    for (c, (label, id, e2)) in cells[r].iter().enumerate() {
                        let on = e2.is_some() && ev == *e2;
                        let (resp, rect) = text_btn(ui, face(label, *e2), col_w[c], ROW_H, on);
                        if *e2 == Some(Evidence::Emphasis) {
                            // The emphasis box is the button's own border.
                            ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0_f32, tk.text), egui::StrokeKind::Inside);
                        }
                        let key = &keys[r * 2 + c];
                        if !key.is_empty() {
                            crate::chrome::key_badge(ui, rect, key);
                        }
                        let resp = resp.on_hover_text(if key.is_empty() { label.to_string() } else { format!("{label} ({key})") });
                        if resp.clicked() {
                            run = Some(id);
                        }
                        if let (true, Some(e2)) = (resp.secondary_clicked(), e2) {
                            all = Some(cardmirror_core::similar::StyleSel::Mark(*e2));
                        }
                    }
                });
                if let Some(sel) = all {
                    if !self.tabs[self.active].editor.select_all_of_style(sel) {
                        self.say("None in this document.", ctx);
                    }
                    self.refocus_editor = true;
                }
            }
            "colors" => {
                panel_rule(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(crate::chrome::COL_GAP, 0.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                        self.color_split(ui, ctx, 0);
                        self.color_split(ui, ctx, 1);
                    });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                        self.color_split(ui, ctx, 2);
                        self.font_size_control(ui);
                    });
                });
            }
            "docmenu" => {
                panel_rule(ui);
                // Both buttons as wide as the wider (`grid-template-columns: auto`).
                let w = ["Doc", "Card"].iter().map(|l| job_width(ui, &job(l, crate::chrome::fmt(0.78 * REM, false, tk.text)))).fold(0.0_f32, f32::max) + 0.25 * REM * 2.0 + 0.12 * REM + 0.65 * REM + 2.2;
                self.ribbon_menu_w = w;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                    self.doc_menu(ui, ctx);
                    self.card_menu(ui, ctx);
                });
            }
            "undo" => {
                panel_rule(ui);
                let (tu, tr) = (tip(self, "Undo", "undo"), tip(self, "Redo", "redo"));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                    if icon_btn(ui, "undo", ib, ROW_H, 0.78 * REM, false, true).on_hover_text(&tu).clicked() {
                        run = Some("undo");
                    }
                    if icon_btn(ui, "redo", ib, ROW_H, 0.78 * REM, false, true).on_hover_text(&tr).clicked() {
                        run = Some("redo");
                    }
                });
            }
            "marks" => {
                panel_rule(ui);
                let e = &self.tabs[self.active].editor;
                let h = e.sel.head;
                let m = e.doc.paras[h.para].marks_at(h.offset.saturating_sub(1));
                let size = 0.78 * REM;
                let w = 1.45 * REM;
                Self::ribbon_rows(ui, |ui, r| {
                    let cells: [(&str, &'static str, bool, &str); 3] = if r == 0 {
                        [("B", "toggleBold", m.bold, "Bold"), ("I", "toggleItalic", m.italic, "Italic"), ("U", "applyUnderline", m.evidence == Some(Evidence::Underline), "Underline")]
                    } else {
                        [("S", "toggleStrikethrough", m.strike, "Strikethrough"), ("x2", "toggleSuperscript", m.superscript, "Superscript"), ("x2", "toggleSubscript", m.subscript, "Subscript")]
                    };
                    for (k, (label, id, on, name)) in cells.into_iter().enumerate() {
                        let mut j = egui::text::LayoutJob::default();
                        let mut f = crate::chrome::fmt(size, r == 0 && k == 0, tk.text);
                        match (r, k) {
                            (0, 1) => f.italics = true,
                            (0, 2) => f.underline = egui::Stroke::new(1.0_f32, tk.text),
                            (1, 0) => f.strikethrough = egui::Stroke::new(1.0_f32, tk.text),
                            _ => {}
                        }
                        if r == 1 && k > 0 {
                            j.append("x", 0.0, f.clone());
                            let mut small = crate::chrome::fmt(size * 0.7, false, tk.text);
                            small.valign = if k == 1 { egui::Align::TOP } else { egui::Align::BOTTOM };
                            j.append("2", 0.0, small);
                        } else {
                            j.append(label, 0.0, f);
                        }
                        let (resp, _) = text_btn(ui, j, w, ROW_H, on);
                        if resp.on_hover_text(self.with_key(name, id)).clicked() && !self.flows.ribbon_mark(self.win_id, id) {
                            run = Some(id);
                        }
                    }
                });
            }
            "table" => {
                panel_rule(ui);
                let w = 2.0 * 1.45 * REM + crate::chrome::COL_GAP;
                let mut pick: Option<&'static str> = None;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                    crate::chrome::menu_btn(ui, "Table", w, |ui| {
                        for (id, l) in [("insertTable", "Insert Table…"), ("openTableMenu", "Edit Table…"), ("addRowAfter", "Add Row After"), ("addRowBefore", "Add Row Before"), ("addColumnAfter", "Add Column After"), ("addColumnBefore", "Add Column Before"), ("deleteTableRow", "Delete Row"), ("deleteTableColumn", "Delete Column"), ("mergeTableCells", "Merge Cell Right"), ("mergeTableCellsDown", "Merge Cell Down"), ("splitTableCell", "Split Cell"), ("deleteTable", "Delete Table")] {
                            if ui.button(l).clicked() {
                                pick = Some(id);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Table operations");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = crate::chrome::COL_GAP;
                        if icon_btn(ui, "image", 1.45 * REM, ROW_H, 0.78 * REM, false, true).on_hover_text("Insert image at cursor").clicked() {
                            pick = Some("insertImage");
                        }
                        let on = !self.settings.integrity_off;
                        if icon_btn(ui, "paragraph-integrity", 1.45 * REM, ROW_H, 0.85 * REM, on, true).on_hover_text("Paragraph Integrity").clicked() {
                            self.settings.integrity_off = on;
                        }
                    });
                });
                if pick.is_some() {
                    run = pick;
                }
            }
            "numbering" => {
                panel_rule(ui);
                let shown = self.settings.display.show_numbering;
                let size = 0.85 * REM;
                let mut toggle_shown = false;
                Self::ribbon_rows(ui, |ui, r| {
                    if r == 0 {
                        for (label, id, t) in [("1.", "toggleNumberRole", "Number this card"), ("a.", "toggleSubRole", "Mark as substructure")] {
                            let (resp, _) = text_btn(ui, job(label, crate::chrome::fmt(size, false, tk.text)), ib, ROW_H, false);
                            if resp.on_hover_text(t).clicked() {
                                run = Some(id);
                            }
                        }
                    } else {
                        let (resp, _) = text_btn(ui, job("\u{21BB}", crate::chrome::fmt(size, false, tk.text)), ib, ROW_H, false);
                        if resp.on_hover_text("Restart numbering here").clicked() {
                            run = Some("toggleNumRestart");
                        }
                        if icon_btn(ui, "list", ib, ROW_H, size, shown, true).on_hover_text("Show or hide card numbering").clicked() {
                            toggle_shown = true;
                        }
                    }
                });
                if toggle_shown {
                    self.settings.display.show_numbering = !shown;
                }
            }
            "view" => {
                panel_rule(ui);
                let e = &self.tabs[self.active].editor;
                let (read, auto, reader, nav) = (e.read_mode, e.auto_scroll.is_some(), e.reader_view, self.settings.show_outline);
                let tips = [
                    tip(self, "Read mode", "toggleReadMode"),
                    tip(self, "Auto-scroll (paced to reading speed)", "toggleAutoScroll"),
                    tip(self, "Reading view", "toggleReaderView"),
                    tip(self, "Show / hide the navigation pane", "toggleNavPane"),
                ];
                Self::ribbon_rows(ui, |ui, r| {
                    let items: [(&str, &'static str, bool); 2] = if r == 0 { [("read-mode", "toggleReadMode", read), ("auto-scroll", "toggleAutoScroll", auto)] } else { [("book", "toggleReaderView", reader), ("nav-toggle", "toggleNavPane", nav)] };
                    for (k, (icon, id, on)) in items.into_iter().enumerate() {
                        if icon_btn(ui, icon, ib, ROW_H, 0.85 * REM, on, true).on_hover_text(&tips[r * 2 + k]).clicked() {
                            run = Some(id);
                        }
                    }
                });
            }
            "panes" => {
                panel_rule(ui);
                let on = self.settings.workspace;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = crate::chrome::ROW_GAP;
                    if icon_btn(ui, "three-pane", ib, ROW_H, 0.78 * REM, on, true).on_hover_text("Three-pane workspace").clicked() {
                        self.settings.workspace = !on;
                    }
                    if icon_btn(ui, "flow", ib, ROW_H, 0.78 * REM, false, true).on_hover_text("New flow").clicked() {
                        self.new_flow();
                    }
                });
            }
            "quickcards" => {
                // `showQuickCardButtons`: the command bar, tag picker, manage and add.
                panel_rule(ui);
                let tips = [tip(self, "Toggle command bar", "openQuickCardSearch"), tip(self, "Filter quick cards by tag", "openQuickCardSearch"), tip(self, "Manage quick cards", "manageQuickCards"), tip(self, "Add quick card from selection", "addQuickCard")];
                Self::ribbon_rows(ui, |ui, r| {
                    let items: [(&str, &'static str); 2] = if r == 0 { [("search", "openQuickCardSearch"), ("tag", "quickCardTags")] } else { [("manage", "manageQuickCards"), ("add", "addQuickCard")] };
                    for (k, (icon, id)) in items.into_iter().enumerate() {
                        let b = icon_btn(ui, icon, ib, ROW_H, 0.78 * REM, false, true);
                        if id == "quickCardTags" {
                            ui.data_mut(|d| d.insert_temp(egui::Id::new("qc-tag-button"), b.rect.left_bottom() + egui::vec2(0.0, 4.0)));
                        }
                        if b.on_hover_text(&tips[r * 2 + k]).clicked() {
                            run = Some(id);
                        }
                    }
                });
            }
            "comments" => {
                panel_rule(ui);
                let shown = !self.settings.hide_comments;
                let ai = self.settings.ai.enabled;
                let due = self.settings.prefs.flashcard_dot && self.learn.store.due_count(&cardmirror_core::learn::Scope::All, &crate::learn::today()) > 0;
                let tips = [
                    tip(self, "Show/hide comments", "toggleCommentsVisible"),
                    tip(self, "Add a comment on the selection", "addCommentToSelection"),
                    tip(self, "Add a private note on the selection", "addNoteToSelection"),
                    tip(self, "Manage flashcards", "manageFlashcards"),
                    tip(self, "Create flashcard from selection", "createFlashcard"),
                    tip(self, "Ask AI about selection", "aiAskAboutSelection"),
                ];
                Self::ribbon_rows(ui, |ui, r| {
                    let items: [(&str, &'static str, bool); 3] = if r == 0 {
                        [("comments", "toggleCommentsVisible", shown), ("plus", "addCommentToSelection", false), ("note", "addNoteToSelection", false)]
                    } else {
                        [("manage", "manageFlashcards", false), ("flashcard", "createFlashcard", false), ("ai", "aiAskAboutSelection", false)]
                    };
                    for (k, (icon, id, on)) in items.into_iter().enumerate() {
                        if id == "aiAskAboutSelection" && !ai {
                            continue;
                        }
                        let resp = icon_btn(ui, icon, ib, ROW_H, 0.85 * REM, on, true);
                        // `flashcardDueDot`: a red dot while cards are due today.
                        if id == "manageFlashcards" && due {
                            ui.painter().circle(resp.rect.right_top() + egui::vec2(-4.0, 4.0), 3.5, Color32::from_rgb(0xE5, 0x48, 0x4D), egui::Stroke::new(1.0_f32, crate::chrome::tokens_ui(ui).bg));
                        }
                        if resp.on_hover_text(&tips[r * 3 + k]).clicked() {
                            run = Some(id);
                        }
                    }
                });
            }
            "custom" => {
                panel_rule(ui);
                let plugin_cmds = self.plugin_commands();
                // A command that isn't there (its plugin is off) has no button.
                let buttons: Vec<(String, String, String)> = self
                    .settings
                    .ribbon_custom
                    .iter()
                    .take(MAX_RIBBON_BUTTONS)
                    .filter_map(|b| {
                        let name = plugin_cmds.iter().find(|c| c.id == b.command).map_or_else(|| crate::keymap::label(&b.command), |c| c.label.as_str());
                        (!name.is_empty()).then(|| (b.command.clone(), b.icon.clone(), self.with_key(name, &b.command)))
                    })
                    .collect();
                let mut go = None;
                // Down each column of two, then across, as they're listed in Settings.
                Self::ribbon_rows(ui, |ui, r| {
                    for (cmd, icon, tip) in buttons.iter().skip(r).step_by(2) {
                        if icon_btn(ui, icon, ib, ROW_H, 0.85 * REM, false, true).on_hover_text(tip.as_str()).clicked() {
                            go = Some(cmd.clone());
                        }
                    }
                });
                if let Some(id) = go {
                    self.exec(&id, ctx);
                }
            }
            _ => {}
        }
        if let Some(id) = run {
            self.exec(id, ctx);
        }
    }

    /// The far-right 2×2: shortcuts, settings / timer, home.
    fn ribbon_right(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use crate::chrome::{icon_btn, REM, ROW_H};
        let w = 1.6 * REM;
        let tv = self.settings.reading.timer.visible;
        let tips = [
            self.with_key("Keyboard shortcuts", "openShortcutsReference"),
            self.with_key("Settings", "openSettings"),
            self.with_key("Show / hide the timer panel", "timerToggleVisible"),
            self.with_key("Home", "goHome"),
        ];
        let mut run: Option<&'static str> = None;
        let mut timer = false;
        Self::ribbon_rows(ui, |ui, r| {
            if r == 0 {
                if icon_btn(ui, "shortcuts", w, ROW_H, 0.85 * REM, false, true).on_hover_text(&tips[0]).clicked() {
                    run = Some("openShortcutsReference");
                }
                if icon_btn(ui, "settings", w, ROW_H, 0.85 * REM, false, true).on_hover_text(&tips[1]).clicked() {
                    run = Some("openSettings");
                }
            } else {
                // The timer toggle fills with the accent while the timer shows.
                let r = icon_btn(ui, "timer", w, ROW_H, 0.85 * REM, false, true);
                if tv {
                    let t = crate::chrome::tokens_ui(ui);
                    ui.painter().rect_filled(r.rect, 3.0, t.accent);
                    crate::chrome::paint_icon(ui, r.rect.center(), 0.85 * REM, "timer", Color32::WHITE);
                }
                if r.on_hover_text(&tips[2]).clicked() {
                    timer = true;
                }
                if icon_btn(ui, "home", w, ROW_H, 0.85 * REM, false, true).on_hover_text(&tips[3]).clicked() {
                    run = Some("goHome");
                }
            }
        });
        if timer {
            self.settings.reading.timer.set_visible(!tv, crate::reading::now_ms());
        }
        if let Some(id) = run {
            self.exec(id, ctx);
        }
    }

    /// One of the color split buttons (`.ribbon-color-control`): the main
    /// face applies the pen (its icon over a bar in the pen's color), the
    /// arrow opens the swatches. `which`: 0 highlight, 1 background, 2 font.
    fn color_split(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, which: u8) {
        use cardmirror_core::colors::{shading_colors, HIGHLIGHT_COLORS};
        use crate::chrome::{REM, ROW_H};
        let tk = crate::chrome::tokens_ui(ui);
        let c = self.settings.colors.clone();
        let (bar, tip, armed) = match which {
            0 => {
                let hl = self.settings.display.highlight.clone();
                let hex = if c.no_highlight { "FFFFFF".to_string() } else { cardmirror_core::docx_import::highlight_hex(&hl).unwrap_or("FFFF00").to_string() };
                let t = if c.no_highlight { "F11: remove highlighting (No highlight pen)".to_string() } else { format!("Highlight ({}) — F11. With nothing selected it arms the highlighter: select text to paint it, Esc stops.", cardmirror_core::colors::highlight_label(&hl)) };
                (hex, t, self.paintbrush == Some(false))
            }
            1 => {
                let hex = c.shading.clone().unwrap_or_else(|| "FFFFFF".into());
                let t = match &c.shading {
                    Some(h) => format!("Background color ({}) — Ctrl+Shift+F11", cardmirror_core::colors::shading_label(h)),
                    None => "Remove background color (No background pen)".into(),
                };
                (hex, t, self.paintbrush == Some(true))
            }
            _ => {
                let t = match &c.font { Some(h) => format!("Font color ({})", cardmirror_core::colors::shading_label(h)), None => "Font color (Automatic)".into() };
                (c.font.clone().unwrap_or_else(|| "000000".into()), t, false)
            }
        };
        // One border around both halves, and a rule between them.
        let (mw, aw) = (1.75 * REM + 1.0, 1.05 * REM + 1.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(mw + aw, ROW_H), egui::Sense::hover());
        let main_r = egui::Rect::from_min_size(rect.min, egui::vec2(mw + 1.0, ROW_H));
        let arrow_r = egui::Rect::from_min_size(rect.min + egui::vec2(mw, 0.0), egui::vec2(aw, ROW_H));
        let _ = resp;
        let main = ui.interact(main_r, egui::Id::new(("color-main", which)), egui::Sense::click()).on_hover_text(tip);
        let arrow = ui.interact(arrow_r, egui::Id::new(("color-arrow", which)), egui::Sense::click()).on_hover_text(["Highlight color", "Background color", "Font color"][which as usize]);
        let arrow_open = egui::Popup::is_id_open(ctx, arrow.id.with("popup"));
        crate::chrome::split_face(ui, rect, [(main_r, main.hovered(), armed), (arrow_r, arrow.hovered(), arrow_open)]);
        crate::chrome::chevron(ui, arrow_r.center());
        // Glyph above the bar (`flex-direction: column`).
        let gy = main_r.center().y - 2.0;
        if which == 2 {
            ui.painter().text(egui::pos2(main_r.center().x, gy), egui::Align2::CENTER_CENTER, "A", egui::FontId::new(0.85 * REM, crate::chrome::bold_family()), tk.text);
        } else {
            crate::chrome::paint_icon(ui, egui::pos2(main_r.center().x, gy), 0.85 * REM, if which == 0 { "highlight" } else { "shading" }, tk.text);
        }
        let bar_r = egui::Rect::from_center_size(egui::pos2(main_r.center().x, main_r.max.y - 4.5), egui::vec2(0.9 * REM, 4.0));
        ui.painter().rect(bar_r, 0.0, swatch(&bar), egui::Stroke::new(1.0_f32, Color32::from_black_alpha(26)), egui::StrokeKind::Inside);
        if main.clicked() {
            match which {
                0 => self.highlight_or_arm(false, ctx),
                1 => self.highlight_or_arm(true, ctx),
                _ => {
                    let fc = c.font.clone();
                    let e = &mut self.tabs[self.active].editor;
                    if !e.run_on_shadow(|e| {
                        e.set_font_color(fc.as_deref());
                    }) {
                        e.set_font_color(fc.as_deref());
                    }
                }
            }
        }
        let mut pick: Option<Option<String>> = None;
        egui::Popup::menu(&arrow).show(|ui| {
            pick = color_grid(ui, which as u8);
            if pick.is_some() {
                ui.close();
            }
        });
        if let Some(p) = pick {
            let e = &mut self.tabs[self.active].editor;
            match which {
                0 => {
                    self.settings.colors.no_highlight = p.is_none();
                    if let Some(n) = &p {
                        self.settings.display.highlight = n.clone();
                    }
                    if !e.run_on_shadow(|e| {
                        e.paint(false, p.as_deref());
                    }) {
                        e.paint(false, p.as_deref());
                    }
                }
                1 => {
                    self.settings.colors.shading = p.clone();
                    if !e.run_on_shadow(|e| {
                        e.paint(true, p.as_deref());
                    }) {
                        e.paint(true, p.as_deref());
                    }
                }
                _ => {
                    self.settings.colors.font = p.clone();
                    if !e.run_on_shadow(|e| {
                        e.set_font_color(p.as_deref());
                    }) {
                        e.set_font_color(p.as_deref());
                    }
                }
            }
        }
    }

    /// The font-size control: the size at the cursor and an arrow; either
    /// opens the size picker.
    fn font_size_control(&mut self, ui: &mut egui::Ui) {
        use crate::chrome::{REM, ROW_H};
        let tk = crate::chrome::tokens_ui(ui);
        let e = &self.tabs[self.active].editor;
        let h = e.sel.head;
        let p = &e.doc.paras[h.para];
        let pt = self.settings.display.run_pt(p.kind, &p.marks_at(h.offset.saturating_sub(1)));
        let label = if (pt - pt.round()).abs() < 0.05 { format!("{}", pt.round() as i32) } else { format!("{pt:.1}") };
        let (mw, aw) = (1.75 * REM + 1.0, 1.05 * REM + 1.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(mw + aw, ROW_H), egui::Sense::hover());
        let main_r = egui::Rect::from_min_size(rect.min, egui::vec2(mw + 1.0, ROW_H));
        let arrow_r = egui::Rect::from_min_size(rect.min + egui::vec2(mw, 0.0), egui::vec2(aw, ROW_H));
        let main = ui.interact(main_r, egui::Id::new("font-size-main"), egui::Sense::click()).on_hover_text("Font size at cursor");
        let arrow = ui.interact(arrow_r, egui::Id::new("font-size-arrow"), egui::Sense::click()).on_hover_text("Font size");
        crate::chrome::split_face(ui, rect, [(main_r, main.hovered(), false), (arrow_r, arrow.hovered(), false)]);
        ui.painter().text(main_r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(0.85 * REM), tk.text);
        crate::chrome::chevron(ui, arrow_r.center());
        if main.clicked() || arrow.clicked() {
            self.picker = Some(3);
        }
    }

    fn menubar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            crate::chrome::menubar_item(ui, "File", |ui| self.file_menu_items(ui, ctx));
            crate::chrome::menubar_item(ui, "Collaborate", |ui| self.collab_menu_items(ui, ctx));
        });
    }

    /// Highlight, background and font color split buttons: the main button
    /// applies the active pen, the arrow opens the 16-swatch picker, whose
    /// first swatch is the "no color" pen.
    fn color_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use cardmirror_core::colors::{shading_colors, HIGHLIGHT_COLORS};
        let c = self.settings.colors.clone();
        // Highlight.
        let hl = self.settings.display.highlight.clone();
        let hl_hex = if c.no_highlight { "FFFFFF" } else { cardmirror_core::docx_import::highlight_hex(&hl).unwrap_or("FFFF00") };
        let tip = if c.no_highlight { "F11: remove highlighting (No highlight pen)".to_string() } else { format!("F11: highlight ({}); Ctrl+F11 white", cardmirror_core::colors::highlight_label(&hl)) };
        let tip = format!("{tip}. With nothing selected it arms the highlighter: select text to paint it, Esc stops.");
        let r = crate::chrome::ribbon_button(ui, "Highlight", self.paintbrush == Some(false)).on_hover_text(tip);
        // The pen's color as a bar under the label, the desktop's split-button look.
        let bar = egui::Rect::from_min_max(egui::pos2(r.rect.min.x + 5.0, r.rect.max.y - 5.0), egui::pos2(r.rect.max.x - 5.0, r.rect.max.y - 2.0));
        ui.painter().rect(bar, 1.0, swatch(hl_hex), egui::Stroke::new(0.5_f32, crate::chrome::tokens_ui(ui).border), egui::StrokeKind::Inside);
        if r.clicked() {
            self.highlight_or_arm(false, ctx);
        }
        let mut pick: Option<Option<String>> = None;
        ui.menu_button("⏷", |ui| {
            pick = color_grid(ui, 0);
            if pick.is_some() {
                ui.close();
            }
        });
        if let Some(p) = pick {
            self.settings.colors.no_highlight = p.is_none();
            if let Some(n) = &p {
                self.settings.display.highlight = n.clone();
            }
            { let e = &mut self.tabs[self.active].editor; if !e.run_on_shadow(|e| { e.paint(false, p.as_deref()); }) { e.paint(false, p.as_deref()); } }
        }
        // Background.
        let sh_hex = c.shading.clone().unwrap_or_else(|| "FFFFFF".into());
        let tip = match &c.shading {
            Some(h) => format!("Ctrl+Shift+F11: background ({})", cardmirror_core::colors::shading_label(h)),
            None => "Ctrl+Shift+F11: remove background color (No background pen)".into(),
        };
        let r = crate::chrome::ribbon_button(ui, "Background", self.paintbrush == Some(true)).on_hover_text(tip);
        // The pen's color as a bar under the label, the desktop's split-button look.
        let bar = egui::Rect::from_min_max(egui::pos2(r.rect.min.x + 5.0, r.rect.max.y - 5.0), egui::pos2(r.rect.max.x - 5.0, r.rect.max.y - 2.0));
        ui.painter().rect(bar, 1.0, swatch(&sh_hex), egui::Stroke::new(0.5_f32, crate::chrome::tokens_ui(ui).border), egui::StrokeKind::Inside);
        if r.clicked() {
            self.highlight_or_arm(true, ctx);
        }
        let mut pick: Option<Option<String>> = None;
        ui.menu_button("⏷", |ui| {
            pick = color_grid(ui, 1);
            if pick.is_some() {
                ui.close();
            }
        });
        if let Some(p) = pick {
            self.settings.colors.shading = p.clone();
            { let e = &mut self.tabs[self.active].editor; if !e.run_on_shadow(|e| { e.paint(true, p.as_deref()); }) { e.paint(true, p.as_deref()); } }
        }
    }

    /// The font color split button.
    fn font_color_control(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use cardmirror_core::colors::HIGHLIGHT_COLORS;
        let _ = ctx;
        let c = self.settings.colors.clone();
        // Font color.
        let fc = c.font.clone();
        let glyph = RichText::new(" A ").strong().underline();
        let glyph = match &fc {
            Some(h) => glyph.color(swatch(h)),
            None => glyph,
        };
        if ui.button(glyph).on_hover_text(match &fc { Some(h) => format!("Font color ({})", cardmirror_core::colors::shading_label(h)), None => "Font color (Automatic)".into() }).clicked() {
            { let e = &mut self.tabs[self.active].editor; if !e.run_on_shadow(|e| { e.set_font_color(fc.as_deref()); }) { e.set_font_color(fc.as_deref()); } }
        }
        let mut pick: Option<Option<String>> = None;
        ui.menu_button("⏷", |ui| {
            if ui.button("Automatic").clicked() {
                pick = Some(None);
                ui.close();
            }
            egui::Grid::new("fc-grid").spacing([2.0, 2.0]).show(ui, |ui| {
                for (k, (_, rgb, label)) in HIGHLIGHT_COLORS.iter().enumerate() {
                    if ui.add(egui::Button::new(RichText::new("      ")).fill(swatch(rgb))).on_hover_text(*label).clicked() {
                        pick = Some(Some(rgb.to_string()));
                        ui.close();
                    }
                    if k % 5 == 4 {
                        ui.end_row();
                    }
                }
            });
        });
        if let Some(p) = pick {
            self.settings.colors.font = p.clone();
            { let e = &mut self.tabs[self.active].editor; if !e.run_on_shadow(|e| { e.set_font_color(p.as_deref()); }) { e.set_font_color(p.as_deref()); } }
        }
        let _ = ctx;
    }

    /// The table editor: one text box per cell, with row and column buttons
    /// acting on the cell last clicked. Edits go straight into the document;
    /// the first one takes the Undo snapshot, so one Undo reverts the session.
    fn table_window(&mut self, ctx: &egui::Context) {
        let Some(win) = self.table_win.as_mut() else { return };
        let a = self.active;
        let Some(mut g) = self.tabs[a].editor.table_grid(win.para) else {
            self.table_win = None;
            return;
        };
        let mut changed = false;
        let mut op: Option<&'static str> = None;
        let tk = crate::chrome::tokens(ctx);
        let (_, open) = crate::dlg::panel(ctx, "table", "Table", egui::vec2(500.0, 340.0), true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                ui.spacing_mut().button_padding = egui::vec2(9.6, 4.0);
                for (t, id) in [("Row above", "addRowBefore"), ("Row below", "addRowAfter"), ("Delete row", "deleteTableRow"), ("Column left", "addColumnBefore"), ("Column right", "addColumnAfter"), ("Delete column", "deleteTableColumn"), ("Merge right", "mergeTableCells"), ("Merge down", "mergeTableCellsDown"), ("Split cell", "splitTableCell"), ("Delete table", "deleteTable")] {
                    if crate::chrome::small_button(ui, t, 13.1, id.starts_with("delete").then_some(tk.danger), 0.0).clicked() {
                        op = Some(id);
                    }
                }
            });
            ui.add_space(4.0);
            egui::ScrollArea::both().auto_shrink([false, true]).max_height(ui.available_height().max(120.0)).show(ui, |ui| {
                // A merged cell is one wide box (a tall one sits in its first row, with a
                // marker under it); the cell last clicked is the one the buttons act on.
                const CELL_W: f32 = 110.0;
                const GAP: f32 = 4.0;
                ui.spacing_mut().item_spacing = egui::Vec2::new(GAP, GAP);
                let cols = g.cols();
                for ri in 0..g.rows() {
                    ui.horizontal(|ui| {
                        let mut ci = 0;
                        while ci < cols {
                            let (cs, rs) = g.spans[ri][ci];
                            if cs == 0 {
                                let (_, oc) = g.origin(ri, ci);
                                let w = g.spans[g.origin(ri, ci).0][oc].0.max(1) as f32;
                                let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(w * CELL_W + (w - 1.0) * GAP, 22.0), egui::Sense::hover());
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "merged above", egui::FontId::proportional(11.2), tk.text_muted);
                                ci += w as usize;
                                continue;
                            }
                            let w = cs as f32 * CELL_W + (cs as f32 - 1.0) * GAP;
                            let r = ui.add(egui::TextEdit::multiline(&mut g.text[ri][ci]).font(egui::FontId::proportional(13.6)).desired_rows(1).desired_width(w - 12.0).margin(egui::Margin::symmetric(6, 4)));
                            if r.changed() {
                                changed = true;
                            }
                            if r.has_focus() || r.clicked() {
                                win.cell = (ri, ci);
                            }
                            if (cs, rs) != (1, 1) {
                                r.on_hover_text(format!("Merged: {cs} wide, {rs} tall"));
                            }
                            ci += cs as usize;
                        }
                    });
                }
            });
        });
        let para = win.para;
        if changed {
            let snap = !win.snapped;
            win.snapped = true;
            self.tabs[a].editor.set_table_grid(para, g, snap);
        }
        if let Some(id) = op {
            self.table_win.as_mut().map(|w| w.para = para);
            self.exec(id, ctx);
        }
        if !open {
            self.table_win = None;
        }
    }

    /// Creates the speech document named by the "Which speech?" answer: a
    /// pocket heading (unless turned off) and an empty line, named from the
    /// template, saved into the speech folder when one is set.
    fn create_speech_doc(&mut self, speech: &str, ctx: &egui::Context) {
        use chrono::{Datelike, Timelike};
        use cardmirror_core::speechname as sn;
        let n = chrono::Local::now();
        let now = sn::Parts { year: n.year(), month: n.month(), day: n.day(), weekday: n.weekday().num_days_from_sunday(), hour: n.hour(), minute: n.minute(), second: n.second() };
        let tpl = if self.settings.speech_template.trim().is_empty() { sn::DEFAULT_TEMPLATE.to_string() } else { self.settings.speech_template.clone() };
        let (ext, format) = if self.settings.speech_cmir { ("cmir", Format::Cmir) } else { ("docx", Format::Docx) };
        let fname = sn::filename(&tpl, speech, ext, &now);
        let stem = fname.trim_end_matches(&format!(".{ext}")).to_string();
        let doc = if self.settings.speech_no_pocket {
            Doc::new(vec![cardmirror_core::Para::text_para(self.default_kind(), "")])
        } else {
            Doc::new(vec![cardmirror_core::Para::text_para(Kind::Pocket, &stem), cardmirror_core::Para::new(Kind::Normal, Vec::new())])
        };
        let id = self.fresh_id();
        let uid = self.next_id;
        let autosave = self.settings.autosave_default;
        let folder = self.settings.speech_folder.trim().to_string();
        let mut path = None;
        let mut title = fname.clone();
        if !folder.is_empty() {
            let dir = PathBuf::from(&folder);
            if std::fs::create_dir_all(&dir).is_ok() {
                // A taken name becomes "name (1)" instead of clobbering it.
                let mut p = dir.join(&fname);
                let mut k = 1;
                while p.exists() {
                    p = dir.join(format!("{stem} ({k}).{ext}"));
                    k += 1;
                }
                title = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(fname.clone());
                path = Some(p);
            }
        }
        self.tabs.push(Tab::new(Editor::new(doc, id), path.clone(), format, title, uid, autosave));
        self.active = self.tabs.len() - 1;
        self.speech = Some(uid);
        if let Some(p) = path {
            let i = self.active;
            self.save_to(i, p, ctx);
        }
    }

    /// Memory and CPU Use: this process, and what each open document costs.
    fn perf_window(&mut self, ctx: &egui::Context) {
        if !self.perf_open {
            return;
        }
        let now = ctx.input(|i| i.time);
        let pid = sysinfo::get_current_pid().ok();
        let due = self.perf_sys.as_ref().map_or(true, |(_, t)| now - *t > 1.0);
        if due {
            let (mut sys, _) = self.perf_sys.take().unwrap_or_else(|| (sysinfo::System::new(), 0.0));
            if let Some(p) = pid {
                sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[p]), true, sysinfo::ProcessRefreshKind::nothing().with_cpu().with_memory());
            }
            self.perf_sys = Some((sys, now));
        }
        let (mem, cpu) = match (&self.perf_sys, pid) {
            (Some((s, _)), Some(p)) => s.process(p).map(|p| (p.memory(), p.cpu_usage())).unwrap_or((0, 0.0)),
            _ => (0, 0.0),
        };
        let wins = 1 + self.others.len();
        let mb = format!("{:.0} MB", mem as f64 / 1_048_576.0);
        let pct = format!("{cpu:.1}%");
        let who = format!("CardMirror ({wins} window{})", if wins == 1 { "" } else { "s" });
        let docs: Vec<[String; 3]> = self.tabs.iter().map(|t| [t.label().to_string(), t.editor.doc.paras.len().to_string(), t.editor.doc.paras.iter().map(|p| p.len()).sum::<usize>().to_string()]).collect();
        let ((), open) = crate::dlg::bulk(ctx, "perf", "Memory and CPU Use", 560.0, |ui| {
            use crate::dlg;
            dlg::blurb(ui, "Every window shares this one process, so the figures are for all of them together.");
            dlg::data_table(ui, &["Process", "Memory", "CPU"], &[[who.clone(), mb.clone(), pct.clone()]]);
            ui.add_space(6.0);
            dlg::data_table(ui, &["Open documents", "Paragraphs", "Characters"], &docs);
            ui.add_space(4.0);
            dlg::footer(ui, |ui| {
                if dlg::btn(ui, "Copy").on_hover_text("Copy these figures as text").clicked() {
                    let mut text = format!("{who}\t{mb}\t{pct}\n");
                    for d in &docs {
                        text.push_str(&format!("{}\t{} paragraphs\t{} characters\n", d[0], d[1], d[2]));
                    }
                    ui.ctx().copy_text(text);
                }
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        if !open {
            self.perf_open = false;
        }
    }

    /// Keyboard Shortcuts reference: every command with the keys it has now.
    /// The UI tour (`startUiTour`): a card walking through the main parts of the
    /// window. Back / Next, the arrow keys to move, Esc to skip. The desktop dims the page
    /// around the part it is describing; this edition names where each part is.
    fn tour_window(&mut self, ctx: &egui::Context) {
        const STEPS: &[(&str, &str)] = &[
            ("Welcome to CardMirror", "A quick tour of the interface, about a minute. Use the buttons or the arrow keys to move, and Esc to skip. You can run it again any time from Search Everything: \"Take the UI Tour\"."),
            ("The editor", "The big page in the middle is a live document: everything in it can be typed in, styled and rearranged. Right-click for cut, copy and paste."),
            ("Structural styles", "At the top of the ribbon, Pocket, Hat, Block, Tag and Analytic turn a paragraph into that heading with one click, or with a keystroke (Keyboard Shortcuts lists every key)."),
            ("Character styles", "Cite, Underline, Emphasis and Highlight sit beside them, each with its own key. Highlight has a color picker, and Background shades the paragraph."),
            ("The outline", "Every heading those styles create shows up in the panel on the left. Click to jump, drag to reorder, use the Pocket / Hat / Block / Tag buttons to set how deep it shows, and the magnifier to search it."),
            ("Open, new, save", "The File menu opens and saves the same .docx files as Verbatim, and .cmir files too. Autosave is a tick-box in the status bar."),
            ("Speech docs", "Build the doc you'll actually read: mark one as the speech doc, then Send to speech from your prep as you go. File → New Speech Document starts one named from your template."),
            ("Read mode", "Read mode hides everything but tags, cites, analytics and highlighted text, and locks typing so a stray key can't edit the doc at the podium. Reading view shows the pages."),
            ("Read time, live", "The status bar keeps a running read-aloud word count and read-time estimate for each of your readers as you edit. Set the readers and their speeds in Settings."),
            ("Timer", "The Timer button opens the speech and prep timers, with presets, a pace guide and a blue bar beside the document showing where you should be reading."),
            ("One shortcut to rule them all", "Press Ctrl+Shift+Space (Cmd+Shift+Space on a Mac) now: Search Everything looks through commands, settings, files and your cards from one box. Type c to search commands only."),
            ("Settings and shortcuts", "File → Settings gets you to every option, and Keyboard Shortcuts (from Search Everything) lists every key on one searchable sheet."),
            ("That's the tour", "Run it again any time with \"Take the UI Tour\" in Search Everything. Welcome aboard!"),
        ];
        let Some(mut i) = self.tour else { return };
        let (left, right, esc) = ctx.input(|s| (s.key_pressed(egui::Key::ArrowLeft), s.key_pressed(egui::Key::ArrowRight), s.key_pressed(egui::Key::Escape)));
        let mut done = esc;
        let t = crate::chrome::tokens(ctx);
        egui::Area::new(Id::new("ui-tour")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -60.0]).show(ctx, |ui| {
            egui::Frame::new().fill(t.bg).stroke(egui::Stroke::new(1.0_f32, t.border_soft)).corner_radius(10).shadow(egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(90) }).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
                ui.set_width(368.0 - 32.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.label(crate::chrome::bold(STEPS[i].0).size(16.0).color(t.text));
                ui.add(egui::Label::new(RichText::new(STEPS[i].1).size(14.1).color(t.text_muted).line_height(Some(20.4))).wrap());
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 7.0), egui::Sense::hover());
                for k in 0..STEPS.len() {
                    ui.painter().circle_filled(egui::pos2(r.min.x + 3.2 + k as f32 * 11.2, r.center().y), 3.2, if k == i { t.accent } else { t.border_soft });
                }
                ui.add_space(4.0);
                let last = i + 1 == STEPS.len();
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.4;
                    ui.spacing_mut().button_padding = egui::vec2(12.0, 5.0);
                    if crate::dlg::primary(ui, if last { "Done" } else { "Next" }, true, false).clicked() || (right && !last) {
                        if last {
                            done = true;
                        } else {
                            i += 1;
                        }
                    } else if (i > 0 && crate::dlg::btn(ui, "Back").clicked()) || (left && i > 0) {
                        i -= 1;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if !last && crate::dlg::btn(ui, "Skip tour").clicked() {
                            done = true;
                        }
                    });
                });
            });
        });
        self.tour = if done { None } else { Some(i) };
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        // The desktop's Keyboard shortcuts screen (Settings → Keyboard opens it).
        let mut open = self.shortcuts_open;
        crate::chrome::big_dialog(ctx, "keyboard-shortcuts", "Keyboard shortcuts", &mut open, |ui| self.keyboard_settings(ui));
        self.shortcuts_open = open;
    }

    /// The picker a command opened (`openHighlightPicker` and friends): the
    /// same choices as the ribbon's drop-downs, in a small window.
    fn picker_window(&mut self, ctx: &egui::Context) {
        use cardmirror_core::colors::{shading_colors, HIGHLIGHT_COLORS};
        let Some(kind) = self.picker else { return };
        let mut chosen = false;
        let mut hl: Option<Option<String>> = None;
        let mut size: Option<f32> = None;
        let t = crate::chrome::tokens(ctx);
        let up = egui::Id::new("picker-up");
        let fresh = !ctx.data(|d| d.get_temp::<bool>(up).unwrap_or(false));
        ctx.data_mut(|d| d.insert_temp(up, true));
        let area = egui::Area::new(egui::Id::new("color-size-picker")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_TOP, [0.0, 90.0]).show(ctx, |ui| {
            egui::Frame::new().fill(t.bg).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(3).shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(70) }).inner_margin(5).show(ui, |ui| {
                if kind == 3 {
                    egui::Grid::new("fs-grid").spacing([2.0, 2.0]).min_col_width(30.0).show(ui, |ui| {
                        for (k, pt) in [4, 6, 8, 9, 10, 11, 12, 13, 14, 16, 18, 20, 22, 24, 26, 28, 32, 36, 48, 72].iter().enumerate() {
                            if ui.add(egui::Button::new(RichText::new(pt.to_string()).size(13.1).color(t.text)).frame_when_inactive(false).corner_radius(3).min_size(egui::vec2(32.0, 25.0))).clicked() {
                                size = Some(*pt as f32);
                            }
                            if k % 5 == 4 {
                                ui.end_row();
                            }
                        }
                    });
                } else {
                    ui.set_width(4.0 * 24.4 - 2.0);
                    hl = color_grid(ui, kind as u8);
                }
            });
        });
        // Esc or a click elsewhere puts it away.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) || (!fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)))) {
            chosen = true;
        }
        let a = self.active;
        if let Some(pt) = size {
            self.tabs[a].editor.set_font_size(pt, &self.settings.display);
            chosen = true;
        }
        if let Some(p) = hl {
            match kind {
                0 => {
                    self.settings.colors.no_highlight = p.is_none();
                    if let Some(n) = &p {
                        self.settings.display.highlight = n.clone();
                    }
                    let e = &mut self.tabs[a].editor;
                    if !e.run_on_shadow(|e| { e.paint(false, p.as_deref()); }) { e.paint(false, p.as_deref()); }
                }
                1 => {
                    self.settings.colors.shading = p.clone();
                    let e = &mut self.tabs[a].editor;
                    if !e.run_on_shadow(|e| { e.paint(true, p.as_deref()); }) { e.paint(true, p.as_deref()); }
                }
                _ => {
                    self.settings.colors.font = p.clone();
                    let e = &mut self.tabs[a].editor;
                    if !e.run_on_shadow(|e| { e.set_font_color(p.as_deref()); }) { e.set_font_color(p.as_deref()); }
                }
            }
            chosen = true;
        }
        if chosen {
            ctx.data_mut(|d| d.remove::<bool>(up));
            self.picker = None;
        }
    }

    /// Settings → Editing: default colors, standardize exceptions and
    /// Create Reference.
    fn color_settings(&mut self, ui: &mut egui::Ui) {
        use cardmirror_core::cites::RefHighlight;
        use cardmirror_core::colors::{highlight_label, shading_colors, shading_label, HIGHLIGHT_COLORS};
        let c = &mut self.settings.colors;
        let hl_combo = |ui: &mut egui::Ui, id: &str, v: &mut String| {
            egui::ComboBox::from_id_salt(id.to_string()).selected_text(highlight_label(v)).show_ui(ui, |ui| {
                for (n, rgb, l) in HIGHLIGHT_COLORS {
                    ui.selectable_value(v, n.to_string(), RichText::new(*l).background_color(swatch(rgb)).color(on_swatch(rgb)));
                }
            });
        };
        let sh_combo = |ui: &mut egui::Ui, id: &str, v: &mut String| {
            egui::ComboBox::from_id_salt(id.to_string()).selected_text(shading_label(v)).show_ui(ui, |ui| {
                for (rgb, l) in shading_colors() {
                    ui.selectable_value(v, rgb.to_string(), RichText::new(l).background_color(swatch(rgb)).color(on_swatch(rgb)));
                }
                ui.selectable_value(v, "D2D2D2".to_string(), "Protected Grey");
            });
        };
        crate::chrome::setting_row(ui, "Default highlight color", Some("The highlight the \"Reset to Default Colors\" command (command bar; unbound) puts back on the highlight swatch picker. One of Word's highlight colors; yellow by default."), |ui| {
            hl_combo(ui, "def-hl", &mut c.default_highlight);
            ui.label("background");
            sh_combo(ui, "def-sh", &mut c.default_shading);
        });
        crate::chrome::setting_row(ui, "Standardize exceptions: highlight", None, |ui| {
            hl_combo(ui, "exc-hl", &mut c.highlight_exception);
            ui.label("background");
            sh_combo(ui, "exc-sh", &mut c.shading_exception);
        });
        egui::CollapsingHeader::new("Create Reference").show(ui, |ui| {
            let r = &mut c.reference;
            crate::chrome::setting_check(ui, &mut r.include_heading, "Add a heading line", None);
            ui.add_enabled_ui(r.include_heading, |ui| {
                crate::chrome::setting_block(ui, "Brackets", None, |ui| {
                    for d in ["[", "[[", "<", "<<", "{", "{{"] {
                        ui.selectable_value(&mut r.delimiter, d.to_string(), d);
                    }
                });
                crate::chrome::setting_check(ui, &mut r.include_cite, "Include the cite in the heading", Some("When on (default), the card's cite appears in the heading — the SMITH 24 in <<SMITH 24 FOR REFERENCE>>. In a custom heading it goes wherever %Cite% sits (or is prepended if there's no %Cite%)."));
                crate::chrome::setting_row(ui, "Custom label (%Cite% marks where the cite goes)", None, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut r.custom_heading).hint_text("FOR REFERENCE").desired_width(160.0));
                });
                ui.horizontal(|ui| {
                    crate::chrome::setting_check(ui, &mut r.heading_bold, "Bold", None);
                    crate::chrome::setting_check(ui, &mut r.heading_italic, "Italic", None);
                    crate::chrome::setting_check(ui, &mut r.heading_emphasized, "Emphasis", None);
                    ui.add_enabled(!r.heading_emphasized, egui::Checkbox::new(&mut r.heading_underlined, "Underline"));
                });
            });
            ui.horizontal(|ui| {
                crate::chrome::setting_check(ui, &mut r.shrink, "Shrink the text by", None);
                ui.add_enabled(r.shrink, egui::DragValue::new(&mut r.shrink_pt).range(1.0..=10.0).speed(0.5).suffix(" pt"));
            });
            crate::chrome::setting_block(ui, "Highlights become", Some("What happens to highlighted text in the copied excerpt: converted to a grey background (default — the marking stays visible in Word without occupying the highlight layer), converted to a background of the same color, kept as highlights, or removed."), |ui| {
                ui.selectable_value(&mut r.highlight, RefHighlight::Shading, "gray background");
                ui.selectable_value(&mut r.highlight, RefHighlight::Convert, "background in the same color");
                ui.selectable_value(&mut r.highlight, RefHighlight::Keep, "kept");
                ui.selectable_value(&mut r.highlight, RefHighlight::Remove, "removed");
            });
            crate::chrome::setting_check(ui, &mut r.gray50, "Use Gray-50% body text", Some("When on, the body text of the copied excerpt is rendered in Gray-50% (#808080) instead of black. The heading line stays black either way."));
        });
    }

    /// The Card menu: citation, excerpt and highlighting commands for the
    /// card at the cursor (or the selection).
    /// A menu label with the command's current key, if it has one.
    /// A ribbon button's tooltip (`ribbonTooltipMode`): label and shortcut,
    /// either alone, or nothing.
    fn with_key(&self, label: &str, id: &str) -> String {
        let key = crate::keymap::keys_for(id, &self.settings.key_overrides).first().map(|k| crate::keymap::display(k));
        match (self.settings.prefs.tooltip_mode.as_str(), key) {
            ("none", _) => String::new(),
            ("tooltip", _) | (_, None) => label.to_string(),
            ("shortcut", Some(k)) => k,
            (_, Some(k)) => format!("{label}  ({k})"),
        }
    }

    fn card_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut run: Option<&'static str> = None;
        let rehighlight = self.tabs[self.active].editor.offers_rehighlight();
        let shrink_to = format!("Shrink to {} pt", self.settings.shrink_to_pt.unwrap_or(4.0));
        let items: Vec<(Option<&str>, &'static str, &str)> = vec![
            (Some("Citations"), "copyPreviousCite", "Copy Previous Cite"),
            (None, "extractCard", "Extract Card"),
            (None, "copyCardsWithMatchingCite", "Copy All Cards With Matching Cite"),
            (Some("Excerpt"), "extractUndertag", "Extract Undertag"),
            (None, "createReference", "Create Reference"),
            (Some("Highlighting"), "lockHighlighting", "Lock Highlighting"),
            if rehighlight { (None, "rehighlightCard", "Rehighlight Card") } else { (None, "unhighlightCard", "Unhighlight Card") },
            (None, "highlightToShading", "Highlight to Background"),
            (None, "shadingToHighlight", "Background to Highlight"),
            (Some("Shrink"), "shrink", "Shrink"),
            (None, "shrinkToSize", &shrink_to),
            (Some("Learn"), "createFlashcard", "Create Flashcard From Selection"),
            (None, "manageFlashcards", "Manage Flashcards"),
            (Some("Voice"), "toggleVoice", if self.voice.active() { "Turn Voice Control Off" } else { "Toggle voice control" }),
            (None, "calibrateVoice", "Calibrate voice control…"),
        ];
        let mut items = items;
        if cfg!(windows) {
            items.extend([
                (Some("Flow"), "sendToFlowColumn", "Send to Flow (one cell per line)"),
                (None, "sendToFlowCell", "Send to Flow (single cell)"),
                (None, "sendHeadingsToFlowColumn", "Send Headings to Flow (one cell per line)"),
                (None, "sendHeadingsToFlowCell", "Send Headings to Flow (single cell)"),
                (None, "pullFromFlow", "Pull Selection from Flow"),
                (None, "createFlow", "Create New Flow"),
                (None, "startFlowHost", "Start Flow Connection"),
            ]);
        }
        let labels: Vec<String> = items.iter().map(|(_, id, l)| self.with_key(l, id)).collect();
        let mb = crate::chrome::menu_btn(ui, "Card", self.ribbon_menu_w, |ui| {
            for (k, (head, id, _)) in items.iter().enumerate() {
                if let Some(h) = head {
                    if k > 0 {
                        ui.separator();
                    }
                    ui.label(RichText::new(*h).small().weak());
                }
                if ui.button(&labels[k]).clicked() {
                    run = Some(id);
                    ui.close();
                }
            }
        });
        self.menu_ids[0] = Some(mb.response.id);
        if self.open_menu == Some(0) {
            self.open_menu = None;
            egui::Popup::open_id(ctx, mb.response.id.with("popup"));
        }
        if let Some(id) = run {
            self.exec(id, ctx);
        }
    }

    /// The Doc menu: cleanup and Standardize Highlighting / Background.
    fn doc_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut run: Option<&'static str> = None;
        let c = self.settings.colors.clone();
        let scope = if self.tabs[self.active].editor.sel.is_empty() { "document" } else { "selection" };
        let hl_except = format!("Standardize Highlighting (except {})", cardmirror_core::colors::highlight_label(&c.highlight_exception));
        let sh_except = format!("Standardize Background Color (except {})", cardmirror_core::colors::shading_label(&c.shading_exception));
        let cleanup = format!("Cleanup (whole {scope})");
        let standardize = format!("Standardize (whole {scope})");
        let items: Vec<(Option<&str>, &'static str, &str)> = vec![
            (Some(&cleanup), "convertAnalyticsToTags", "Convert Analytics to Tags"),
            (None, "convertCitedAnalyticsToTags", "Convert Cited Analytics to Tags"),
            (None, "fixFormattingGaps", "Fix Formatting Gaps"),
            (None, "repairParagraphIntegrity", "Repair Paragraph Integrity…"),
            (None, "removeHyperlinks", "Remove Hyperlinks"),
            (None, "linkUrls", "Link URLs"),
            (None, "toggleLink", "Add / Remove Hyperlink"),
            (Some(&standardize), "standardizeHighlight", "Standardize Highlighting"),
            (None, "standardizeShading", "Standardize Background Color"),
            (None, "standardizeHighlightExcept", &hl_except),
            (None, "standardizeShadingExcept", &sh_except),
            (Some(""), "resetDefaultColors", "Reset to Default Colors"),
            (Some("Select"), "selectSimilar", "Select Similar Formatting"),
            (Some("Text size"), "shrinkAll", "Shrink All"),
        ];
        let labels: Vec<String> = items.iter().map(|(_, id, l)| self.with_key(l, id)).collect();
        let mb = crate::chrome::menu_btn(ui, "Doc", self.ribbon_menu_w, |ui| {
            for (k, (head, id, _)) in items.iter().enumerate() {
                if let Some(h) = head {
                    if k > 0 {
                        ui.separator();
                    }
                    if !h.is_empty() {
                        ui.label(RichText::new(*h).small().weak());
                    }
                }
                if ui.button(&labels[k]).clicked() {
                    run = Some(id);
                    ui.close();
                }
            }
        });
        self.menu_ids[1] = Some(mb.response.id);
        if self.open_menu == Some(1) {
            self.open_menu = None;
            egui::Popup::open_id(ctx, mb.response.id.with("popup"));
        }
        if let Some(id) = run {
            self.exec(id, ctx);
        }
    }

    /// The Repair Paragraph Integrity bar: type a phrase that starts a
    /// paragraph; Enter breaks before a single match, Ctrl-Enter also marks
    /// it for indent; Ctrl+Z undoes the last step; Esc applies and exits.
    fn repair_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (count, hint) = {
            let r = self.tabs[self.active].editor.repair.as_ref().unwrap();
            (r.matches.len(), r.hint.clone())
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Repair Paragraph Integrity").strong());
            let te = ui.add(egui::TextEdit::singleline(&mut self.repair_text).hint_text("Type a phrase that starts a paragraph…").desired_width(320.0));
            if self.repair_focus {
                te.request_focus();
                self.repair_focus = false;
            }
            if te.changed() {
                let q = self.repair_text.clone();
                self.tabs[self.active].editor.repair_query(&q);
            }
            // The modifiers come from the key event itself: a quick Ctrl+Enter
            // can be released before the frame that handles it.
            let enter = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } => Some(modifiers.command),
                    _ => None,
                })
            });
            if let Some(designate) = enter.filter(|_| te.has_focus() || te.lost_focus()) {
                if self.tabs[self.active].editor.repair_confirm(designate) {
                    self.repair_text.clear();
                }
                self.repair_focus = true;
            }
            if count == 1 && !self.repair_text.trim().is_empty() {
                ui.label(RichText::new("✔").strong().color(Color32::from_rgb(0x2E, 0xA0, 0x43)));
            }
            ui.label(RichText::new(hint).small());
            if ui.button("Done").on_hover_text("Esc: apply indents and exit").clicked() {
                self.tabs[self.active].editor.repair_close();
                self.repair_text.clear();
            }
        });
        let _ = ctx;
    }

    /// Save Send Doc / Read Doc / Marked Cards / Starred Doc: the copy goes
    /// beside the source (or into the preset's fixed folder) with its prefix,
    /// silently, and a notice says where.
    fn save_preset(&mut self, p: Preset, ctx: &egui::Context) {
        use cardmirror_core::export::{self, Numbers};
        let ps = self.settings.presets.clone();
        let tab = &self.tabs[self.active];
        let (prefix, folder, cmir, remove) = match p {
            Preset::Send => (&ps.send_prefix, &ps.send_folder, ps.send_cmir, ps.send_remove_numbers),
            Preset::Read => (&ps.read_prefix, &ps.read_folder, ps.read_cmir, false),
            Preset::Marked => (&ps.marked_prefix, &ps.marked_folder, ps.marked_cmir, ps.marked_remove_numbers),
            Preset::Starred => (&ps.starred_prefix, &ps.starred_folder, ps.starred_cmir, ps.starred_remove_numbers),
        };
        let doc = &tab.editor.doc;
        match p {
            Preset::Marked if export::count_marked(doc) == 0 => return self.say("No cards are marked — mark one with Ctrl+Alt+D first.", ctx),
            Preset::Starred if export::count_starred(doc) == 0 => return self.say("Nothing is starred — right-click a heading in the outline to star it.", ctx),
            _ => {}
        }
        let dir = if !folder.trim().is_empty() {
            PathBuf::from(folder.trim())
        } else if let Some(d) = tab.path.as_ref().and_then(|p| p.parent()) {
            d.to_path_buf()
        } else {
            return self.say("Save the document first, or choose a folder for this copy in Settings → Files.", ctx);
        };
        let stem = tab.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| tab.title.clone());
        let name = format!("{}{stem}.{}", if ps.use_prefix { prefix.as_str() } else { "" }, if cmir { "cmir" } else { "docx" });
        let display = self.settings.display.clone();
        let glyph = |l: &cardmirror_core::NumLabel| display.number_text(l);
        // Numbers are settled first, on the whole document (`applyNumberingExport`).
        let mode = if p == Preset::Read { Numbers::Keep } else if remove { Numbers::Remove } else { Numbers::Freeze };
        let base = export::apply_numbering(doc, mode, &glyph);
        let out = match p {
            Preset::Send => export::send_doc(&base, false, false, false),
            Preset::Read => export::read_doc(&base, true),
            Preset::Marked => export::marked_doc(&base),
            Preset::Starred => export::starred_doc(&base),
        };
        let mut out = out;
        if self.settings.display.mark_unread && !cmir && matches!(p, Preset::Send | Preset::Read | Preset::Marked) {
            out.bake_unread_red();
        }
        // A copy is its own file: it doesn't share the original's id (and history).
        let out = cardmirror_core::Doc { doc_id: None, ..out };
        let bytes = if cmir { serialize_native(&out, APP_VERSION) } else { export_docx(&out, &ExportOptions { default_font: self.settings.export_font.clone() }) };
        let path = dir.join(&name);
        match std::fs::write(&path, bytes) {
            Ok(()) => {
                let folder_name = dir.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
                self.last_copy_folder = Some(dir.clone());
                self.record_export(&path);
                self.say(format!("{} saved: {name} in {folder_name}", p.name()), ctx);
            }
            Err(e) => self.say(format!("Couldn't save the {}: {e}", p.name().to_lowercase()), ctx),
        }
    }

    /// Print… (Ctrl+Alt+P): the document (or what read mode shows) through the
    /// computer's print dialog.
    fn print_doc(&mut self, ctx: &egui::Context) {
        let tab = &self.tabs[self.active];
        let doc = if tab.editor.read_mode { cardmirror_core::export::read_doc(&tab.editor.doc, true) } else { tab.editor.doc.clone() };
        let Some(html) = crate::print::print_html(&doc, &self.settings.display, &tab.title) else {
            let msg = if tab.editor.read_mode { "Read mode is hiding everything, so there's nothing to print." } else { "There's nothing to print." };
            return self.say(msg, ctx);
        };
        let path = std::env::temp_dir().join(format!("cardmirror-print-{}.html", std::process::id()));
        let shown = std::fs::write(&path, html).map_err(|e| e.to_string()).and_then(|_| crate::os::print_page(&path));
        match shown {
            Ok(true) => ctx.request_repaint(),
            // No way to the system's dialog but through the browser.
            Ok(false) => {
                ctx.open_url(egui::OpenUrl::new_tab(crate::os::file_url(&path)));
                self.say("Opening the print page in your browser\u{2026}", ctx);
            }
            Err(e) => self.problem("Couldn\u{2019}t print", e),
        }
    }

    /// Start or stop Auto-Scroll in the active document.
    fn toggle_auto_scroll(&mut self, ctx: &egui::Context) {
        let k = self.active;
        if self.tabs[k].editor.auto_scroll.is_some() {
            self.tabs[k].editor.stop_auto_scroll();
            self.auto_scroll_tab = None;
            return;
        }
        let Some(reader) = self.settings.reading.readers.first().cloned() else {
            self.say("Add a reader in Settings → Read times first", ctx);
            return;
        };
        let now = crate::reading::now_ms();
        let rs = &mut self.settings.reading;
        // `startClockWithAutoScroll`: a loaded speech time, not running.
        let t = &rs.timer;
        if rs.auto_scroll_with_timer && !t.running && t.mode == cardmirror_core::timer::Mode::Speech && !t.stopwatch && t.speech_base_ms > 0 {
            rs.timer.start(now);
        }
        let follow = rs.pace_guides && rs.timer.speech_started(now);
        let lay = self.tabs[k].editor.lay;
        if self.tabs[k].editor.start_auto_scroll(reader, lay, follow) {
            self.auto_scroll_tab = Some(k);
        } else {
            self.say("Nothing left to scroll", ctx);
        }
    }

    /// The timer in a small always-on-top window (desktop pop-out).
    fn timer_popout(&mut self, ctx: &egui::Context) {
        if !(self.settings.reading.timer.visible && self.settings.reading.timer.popped_out) {
            return;
        }
        // As in the TS, the pace line lives only in the in-app panel.
        let pace = None;
        let mut rs = std::mem::take(&mut self.settings.reading);
        let vb = egui::ViewportBuilder::default().with_title("Timer").with_always_on_top().with_inner_size([220.0, 64.4]).with_resizable(false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("cardmirror-timer"), vb, |ctx, _class| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::chrome::tokens(ctx).surface)).show(ctx, |ui| {
                let at = ui.max_rect().min + egui::vec2(8.0, 8.0);
                let w = crate::reading::timer_panel(ui, at, &mut rs, pace.clone(), true);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w + 16.0, 64.4)));
            });
            if ctx.input(|i| i.viewport().close_requested()) {
                rs.timer.popped_out = false;
            }
            if rs.timer.running {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        });
        self.settings.reading = rs;
    }

    /// A document's title bar (the desktop's `.pmd-pane-chip`): the speech mark
    /// at the left (a ghost until the pointer is over the bar), the name, then
    /// Save, Autosave, the outline and Close. A pane's also has its stack of
    /// documents, its number and Expand. `slot` is the pane, if any.
    fn title_bar(&mut self, ui: &mut egui::Ui, full: egui::Rect, i: usize, slot: Option<usize>) {
        let uid = self.tabs[i].uid;
        let speech = self.speech == Some(uid);
        let look = crate::chrome::chip_look(ui, slot.is_none_or(|s| s == self.focused_slot), speech);
        let tk = crate::chrome::tokens_ui(ui);
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(full, 0.0, look.fill);
        ui.painter().hline(full.x_range(), full.max.y - 0.5, egui::Stroke::new(1.0_f32, look.line));
        // In a pane the documents listed are the pane's own.
        let listed: Vec<u64> = self.tabs.iter().filter(|t| slot.is_none_or(|s| self.slot_of.get(&t.uid) == Some(&s))).map(|t| t.uid).collect();
        let targets = self.window_targets();
        let many = self.tabs.len() > 1;
        let (has_path, auto) = (self.tabs[i].path.is_some(), self.tabs[i].autosave);
        let nav = match slot {
            Some(s) => self.settings.show_outline && !self.slot_nav_hidden[s],
            None => self.settings.show_outline,
        };
        let (mut show, mut close, mut mark, mut new_doc, mut run) = (None, None, false, false, None);
        let mut move_win: Option<(u64, Option<u64>)> = None;
        let (mut move_slot, mut reorder) = (None, None);
        let row = egui::Rect::from_min_max(full.min + egui::vec2(6.4, 3.5), egui::pos2(full.max.x - 6.4, full.min.y + 21.5));
        // The documents in the stack (`.pmd-pane-chip-dropdown`): the speech
        // mic on its row (and room for it on every row while one has it), the
        // name without its .docx / .cmir, the one showing in bold, and a close.
        let menu = |ui: &mut egui::Ui, show: &mut Option<u64>, close: &mut Option<u64>, reorder: &mut Option<Vec<u64>>, app: &App| {
            ui.set_min_width(180.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let t = crate::chrome::tokens_ui(ui);
            let any_speech = app.speech.is_some_and(|u| listed.contains(&u));
            let names: Vec<String> = listed.iter().filter_map(|u| app.tab_index(*u)).map(|k| app.tabs[k].title.clone()).collect();
            // As wide as the longest name needs, 180 to 360 px.
            let longest = names.iter().map(|n| ui.painter().layout_no_wrap(n.clone(), egui::FontId::new(13.6, egui::FontFamily::Name(fonts::UI_BOLD.into())), t.text).size().x).fold(0.0_f32, f32::max);
            let w = (8.0 + if any_speech { 22.4 } else { 0.0 } + longest + 6.4 + 26.4 + 8.0).clamp(180.0, 360.0) - 2.0 * ui.spacing().menu_margin.left as f32;
            ui.set_width(w);
            // A row drags to change the order; the one held rides over the rest.
            let mut rows = docdrag::Rows::begin(ui, &listed);
            let top = ui.cursor().min;
            for (at, u) in rows.order(&listed).iter().enumerate() {
                let Some(k) = app.tab_index(*u) else { continue };
                let title = &app.tabs[k].title;
                let bare = rename::bare(title);
                // Keep the extension only where two rows would look alike.
                let shown = if names.iter().filter(|n| rename::bare(n) == bare).count() > 1 { title.as_str() } else { bare };
                let dirty = if app.tabs[k].editor.dirty { " \u{2022}" } else { "" };
                let lift = rows.lift(ui, *u);
                let r = egui::Rect::from_min_size(top + egui::vec2(0.0, 26.0 * at as f32 + lift.unwrap_or(0.0)), egui::vec2(w, 26.0));
                let mut b = egui::UiBuilder::new().max_rect(r).id_salt(("stack-row", *u));
                if lift.is_some() {
                    b = b.layer_id(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("stack-row-held")));
                }
                let mut over = ui.new_child(b);
                if lift.is_some() {
                    over.set_clip_rect(ui.ctx().screen_rect());
                    over.painter().add(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(51) }.as_shape(r, 0.0));
                }
                let ui = &mut over;
                let resp = ui.interact(r, egui::Id::new(("stack-row", *u)), egui::Sense::click_and_drag());
                rows.press(ui, &resp, *u, &listed);
                if resp.hovered() || lift.is_some() {
                    ui.painter().rect_filled(r, 0.0, t.surface);
                }
                let mut x = r.min.x + 8.0;
                if any_speech {
                    if app.speech == Some(*u) {
                        crate::chrome::paint_icon(ui, egui::pos2(x + 8.0, r.center().y), 14.4, "mic", egui::Color32::from_rgb(0x9A, 0x67, 0x00));
                    }
                    x += 16.0 + 6.4;
                }
                let cx = egui::Rect::from_center_size(egui::pos2(r.max.x - 8.0 - 13.2, r.center().y), egui::vec2(26.4, 18.0));
                let font = if k == i { egui::FontFamily::Name(fonts::UI_BOLD.into()) } else { egui::FontFamily::Proportional };
                let mut job = egui::text::LayoutJob::simple_singleline(format!("{shown}{dirty}"), egui::FontId::new(13.6, font), t.text);
                job.wrap = egui::text::TextWrapping::truncate_at_width(cx.min.x - 6.4 - x);
                let g = ui.ctx().fonts(|f| f.layout_job(job));
                ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, t.text);
                let cr = ui.interact(cx, ui.id().with(("stack-close", *u)), egui::Sense::click());
                crate::chrome::paint_icon(ui, cx.center(), 14.4, "close", if cr.hovered() { t.danger } else { crate::chrome::mix(t.text, t.bg, 0.7) });
                if cr.on_hover_text("Close this document").clicked() {
                    *close = Some(*u);
                    ui.close();
                } else if resp.clicked() {
                    *show = Some(*u);
                    ui.close();
                }
            }
            ui.allocate_space(egui::vec2(w, 26.0 * listed.len() as f32));
            if let Some(o) = rows.end(ui, &listed) {
                *reorder = Some(o);
            }
        };
        // Right cluster, laid from the right edge.
        let mut r = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Min)).id_salt(("chip-right", uid)));
        r.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
        if crate::chrome::chip_btn(&mut r, "close", false, &look).on_hover_text("Close this document").clicked() {
            close = Some(uid);
        }
        if crate::chrome::chip_btn(&mut r, "nav-toggle", nav, &look).on_hover_text(if nav { "Hide this document\u{2019}s outline" } else { "Show this document\u{2019}s outline" }).clicked() {
            run = Some("nav");
        }
        if slot.is_some() {
            let tip = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
            if crate::chrome::chip_btn(&mut r, "expand", self.slot_expanded.is_some(), &look).on_hover_text(format!("Expand this pane to fill the workspace ({tip}+Shift+F). Hold Alt to minimize it instead.")).clicked() {
                run = Some(if ctx.input(|i| i.modifiers.alt) { "hide" } else { "expand" });
            }
        }
        if (has_path || slot.is_some()) && crate::chrome::chip_btn(&mut r, "autosave", auto, &look).on_hover_text(if auto { "Autosave is on \u{2014} click to turn off" } else { "Autosave is off \u{2014} click to turn on" }).clicked() {
            run = Some("autosave");
        }
        if crate::chrome::chip_btn(&mut r, "save", false, &look).on_hover_text(format!("Save \u{201c}{}\u{201d}", self.tabs[i].title)).clicked() {
            run = Some("save");
        }
        if let Some(s) = slot {
            let (b, resp) = r.allocate_exact_size(egui::vec2(14.4, 18.0), egui::Sense::hover());
            r.painter().text(b.center(), egui::Align2::CENTER_CENTER, (s + 1).to_string(), egui::FontId::new(12.0, egui::FontFamily::Name(fonts::UI_MEDIUM.into())), crate::chrome::mix(look.glyph, look.fill, if s == self.focused_slot { 0.85 } else { 0.7 }));
            resp.on_hover_text(format!("Slot {}", s + 1));
        }
        let right = r.min_rect().min.x;
        // The speech mark.
        let over = ui.rect_contains_pointer(full);
        let mut l = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(row.min, egui::vec2(18.0, 18.0))).id_salt(("chip-left", uid)));
        let (b, resp) = l.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
        let shown = if speech { 1.0 } else if resp.hovered() { 0.85 } else if over { 0.4 } else { 0.0 };
        if shown > 0.0 {
            let fg = if speech { look.name } else if resp.hovered() { look.hover } else { look.glyph };
            crate::chrome::paint_icon(&l, b.center(), 14.4, "mic", crate::chrome::mix(fg, look.fill, shown));
        }
        if resp.on_hover_text(if speech { "This is the speech document \u{2014} click to unmark" } else { "Make this the speech document" }).clicked() {
            mark = true;
        }
        // The stack button, right after the speech mark (`.pmd-pane-chip-stack`).
        let mut name_x = row.min.x + 22.0;
        if slot.is_some() && listed.len() > 1 {
            let label = format!(" {}", listed.len());
            let tg = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(11.2), look.glyph);
            let w = 2.0 + 4.8 + 11.2 + tg.size().x + 4.8;
            let b = egui::Rect::from_min_size(egui::pos2(name_x, row.min.y), egui::vec2(w, 18.0));
            let resp = ui.interact(b, egui::Id::new(("chip-stack", self.win_id, slot)), egui::Sense::click());
            // The speech document somewhere in the stack turns it cream.
            let has = self.speech.is_some_and(|u| listed.contains(&u));
            let (fill, line, fg) = if has {
                (if resp.hovered() { tk.speech_border } else { tk.speech_bg }, egui::Color32::from_rgb(0x9A, 0x67, 0x00), tk.speech_text)
            } else if resp.hovered() {
                (look.pressed, tk.border_soft, look.glyph)
            } else {
                (Color32::TRANSPARENT, tk.border_soft, look.glyph)
            };
            ui.painter().rect(b, 3.0, fill, egui::Stroke::new(1.0_f32, line), egui::StrokeKind::Inside);
            crate::chrome::paint_icon(ui, egui::pos2(b.min.x + 1.0 + 4.8 + 5.6, b.center().y), 11.2, "chevron-down", fg);
            ui.painter().text(egui::pos2(b.min.x + 1.0 + 4.8 + 11.2, b.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(11.2), fg);
            let resp = resp.on_hover_text("Switch document in this slot");
            egui::Popup::menu(&resp).show(|ui| menu(ui, &mut show, &mut close, &mut reorder, self));
            name_x = b.max.x + 4.0;
        }
        // The name. In a single-document window a click lists the open ones.
        let name_rect = egui::Rect::from_min_max(egui::pos2(name_x, full.min.y), egui::pos2(right - 4.0, full.max.y));
        let resp = ui.interact(name_rect, egui::Id::new(("chip-name", self.win_id, slot)), egui::Sense::click_and_drag());
        let resp = resp.on_hover_text(match (slot, crate::os::CAN_DRAG_FILES) {
            (Some(_), true) => "Drag to another pane, window or app; double-click to rename",
            (Some(_), false) => "Drag to another pane or window; double-click to rename",
            (None, true) => "Drag into another app to share the file; double-click to rename",
            (None, false) => "Double-click to rename",
        });
        if resp.drag_started_by(egui::PointerButton::Primary) {
            match (slot, self.tabs[i].path.clone()) {
                (Some(s), _) => self.begin_doc_drag(uid, s),
                // Alone in its window it is the file's handle.
                (None, Some(path)) => drop(crate::os::drag_file(ui.ctx(), &path)),
                (None, None) => {}
            }
        }
        if self.renaming.as_ref().is_some_and(|r| r.uid == uid) {
            self.rename_field(ui, name_rect);
        } else {
            let mut job = egui::text::LayoutJob::simple_singleline(format!("{}{}", rename::bare(&self.tabs[i].title), if self.tabs[i].editor.dirty { " \u{2022}" } else { "" }), egui::FontId::proportional(12.48), look.name);
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_rect.width().max(0.0));
            let g = ui.ctx().fonts(|f| f.layout_job(job));
            ui.painter().galley(egui::pos2(name_rect.min.x, name_rect.center().y - 0.5 - g.size().y / 2.0), g, look.name);
        }
        if slot.is_none() {
            egui::Popup::menu(&resp).show(|ui| {
                menu(ui, &mut show, &mut close, &mut reorder, self);
                ui.separator();
                if ui.button("New document").clicked() {
                    new_doc = true;
                    ui.close();
                }
            });
        } else if resp.clicked() {
            show = Some(uid);
        }
        if resp.double_clicked() {
            egui::Popup::close_all(&ctx);
            self.focus_uid(uid);
            show = None;
            self.begin_rename(uid);
        }
        crate::chrome::context_menu(&resp, |ui| {
            if ui.button(if speech { "Unmark speech doc" } else { "Mark as speech doc" }).clicked() {
                mark = true;
                ui.close();
            }
            for to in (0..3usize).filter(|t| slot.is_some_and(|s| s != *t)) {
                if ui.button(format!("Move to slot {}", to + 1)).clicked() {
                    move_slot = Some(to);
                    ui.close();
                }
            }
            window_menu_items(ui, many, &targets, |to| move_win = Some((uid, to)));
            if ui.button("Close").clicked() {
                close = Some(uid);
                ui.close();
            }
        });
        // A button in a pane's bar acts on that pane's document.
        if run.is_some() || new_doc {
            self.focus_uid(uid);
        }
        match run {
            Some("save") => self.exec("save", &ctx),
            Some("autosave") => self.set_autosave(i, !auto),
            Some("expand") => self.toggle_slot_expand(),
            Some("hide") => self.hide_focused_slot(&ctx),
            Some("nav") => match slot {
                Some(s) => {
                    self.slot_nav_hidden[s] = nav;
                    if !nav {
                        self.settings.show_outline = true;
                    }
                }
                None => self.settings.show_outline = !nav,
            },
            _ => {}
        }
        if let Some(u) = show {
            self.focus_uid(u);
            let a = self.active;
            self.tabs[a].editor.request_focus = true;
        }
        if new_doc {
            self.new_tab();
        }
        if let Some(to) = move_slot {
            self.move_to_slot(uid, to);
        }
        if let Some(o) = reorder {
            self.reorder_docs(&o);
        }
        if let Some(m) = move_win {
            self.pending_move = Some(m);
        }
        if mark {
            self.speech = if speech { None } else { Some(uid) };
        }
        if let Some(k) = close.and_then(|u| self.tab_index(u)) {
            self.request_close_tab(k);
        }
    }

    /// Bring a document's own selection and folds into the outline, putting
    /// the last one's away.
    fn outline_state_for(&mut self, uid: u64) {
        if self.outline_sel_uid == uid {
            return;
        }
        let new = self.outline_stash.remove(&uid).unwrap_or_default();
        let old = OutlineFolds {
            sel: std::mem::replace(&mut self.outline_sel, new.sel),
            anchor: std::mem::replace(&mut self.outline_anchor, new.anchor),
            folded: std::mem::replace(&mut self.outline_folded, new.folded),
            opened: std::mem::replace(&mut self.outline_opened, new.opened),
            sel_keys: std::mem::replace(&mut self.outline_sel_keys, new.sel_keys),
            seen: std::mem::replace(&mut self.outline_seen, new.seen),
        };
        let was = std::mem::replace(&mut self.outline_sel_uid, uid);
        if self.tab_index(was).is_some() {
            self.outline_stash.insert(was, old);
        }
    }

    /// A section's header band: depth buttons, search and close.
    fn outline_head(&mut self, ui: &mut egui::Ui, full: egui::Rect, slot: Option<usize>) {
        let max = self.settings.outline_max_level;
        let tk = crate::chrome::tokens_ui(ui);
        // The header band (`.pmd-nav-header`): 42.6 px, its own fill, a rule
        // along its bottom; the depth buttons left, search and close right.
        {
            let band = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), 42.6));
            let fill = if slot.is_some() { tk.surface } else { tk.surface_soft };
            ui.painter().rect_filled(band, 0.0, fill);
            ui.painter().hline(band.x_range(), band.max.y - 0.5, egui::Stroke::new(1.0_f32, tk.divider));
            // The depth buttons: show headings down to this level.
            for (lvl, name) in [(1u8, "Pocket"), (2, "Hat"), (3, "Block"), (4, "Tag")] {
                let on = max == lvl;
                let rect = egui::Rect::from_min_size(full.min + egui::vec2(16.0 + 28.6 * (lvl - 1) as f32, 8.0), egui::vec2(25.6, 25.6));
                let r = ui.interact(rect, egui::Id::new(("nav-depth", self.win_id, slot, lvl)), egui::Sense::click());
                let (fill, stroke, fg) = if on { let c = if r.hovered() { tk.accent_hover } else { tk.accent }; (c, c, tk.on_accent) } else if r.hovered() { (tk.hover, tk.border, tk.text) } else { (tk.bg, tk.border, tk.text_secondary) };
                ui.painter().rect(rect, 3.0, fill, egui::Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, lvl.to_string(), egui::FontId::new(12.0, egui::FontFamily::Name(fonts::UI_MEDIUM.into())), fg);
                if r.on_hover_text(format!("Show headings down to {name}")).clicked() {
                    self.settings.outline_max_level = lvl;
                    self.outline_folded.clear();
                    self.outline_opened.clear();
                }
            }
            let icon = |ui: &mut egui::Ui, from_right: f32, name: &str, on: bool, tip: &str| {
                let at = egui::Rect::from_min_size(egui::pos2(full.max.x - from_right, full.min.y + 9.6), egui::vec2(22.4, 22.4));
                let r = ui.interact(at, egui::Id::new(("nav-icon", self.win_id, slot, egui::Id::new(name))), egui::Sense::click());
                if on || r.hovered() {
                    ui.painter().rect_filled(at, 3.0, if on { tk.hover_strong } else { tk.hover });
                }
                crate::chrome::paint_icon(ui, at.center(), 17.6, name, if on || r.hovered() { tk.text } else { tk.text_muted });
                r.on_hover_text(tip).clicked()
            };
            let find = icon(ui, 61.8, "search", self.outline_search, "Search headings");
            let close = icon(ui, 35.4, "close", false, "Hide the navigation pane");
            if close {
                match slot {
                    Some(s) => self.slot_nav_hidden[s] = true,
                    None => self.settings.show_outline = false,
                }
            }
            if find {
                self.outline_search = !self.outline_search;
                self.outline_focus = self.outline_search;
                if !self.outline_search {
                    self.outline_query.clear();
                }
            }
            // Past the panel's own 2 px margin, then the list's 8 px padding.
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(48.6);
            if self.outline_search {
                ui.spacing_mut().item_spacing.y = 4.0;
            }
        }
    }

    /// The outline's search box and its choices.
    fn outline_search_bar(&mut self, ui: &mut egui::Ui) {
        {
            // Up / Down walk the matches, Enter jumps to the lit one: taken before the box sees them.
            let box_id = egui::Id::new("outline-search-box");
            if ui.memory(|m| m.has_focus(box_id)) {
                let (up, down, enter) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)));
                let n = self.outline_hits_shown;
                if n > 0 && (up || down) {
                    self.outline_active = (self.outline_active + if down { 1 } else { n - 1 }) % n;
                    self.outline_active_moved = true;
                }
                if enter {
                    self.outline_enter = true;
                }
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.outline_query).id(box_id).hint_text("Search headings").desired_width(ui.available_width()));
            if self.outline_focus {
                r.request_focus();
                self.outline_focus = false;
            }
            if r.changed() {
                self.outline_active = 0;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.outline_search = false;
                self.outline_query.clear();
            }
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("outline-search-level")
                    .selected_text(["All", "Pocket", "Hat", "Block", "Tag"][self.settings.nav_search_level.min(4) as usize])
                    .show_ui(ui, |ui| {
                        for (v, name) in [(1u8, "Pocket"), (2, "Hat"), (3, "Block"), (4, "Tag"), (0, "All")] {
                            ui.selectable_value(&mut self.settings.nav_search_level, v, name);
                        }
                    })
                    .response
                    .on_hover_text("Which heading level to search");
                let mut hide = !self.settings.nav_search_show_all;
                if ui.checkbox(&mut hide, "Hide non-matches").on_hover_text("Hide outline entries that are neither a match nor above one").changed() {
                    self.settings.nav_search_show_all = !hide;
                }
                ui.checkbox(&mut self.settings.nav_search_content, "Search content").on_hover_text("Also match headings whose text underneath contains the search");
            });
            if !self.outline_query.trim().is_empty() {
                let n = self.outline_hits_shown;
                ui.label(RichText::new(if n == 0 { "No matches".to_string() } else { format!("{n} {}", if n == 1 { "match" } else { "matches" }) }).small().weak());
            }
            ui.separator();
        }
    }

    fn outline(&mut self, ui: &mut egui::Ui) {
        if self.flows.shows_tabs(self.win_id) {
            let full = ui.max_rect().expand2(egui::vec2(8.0, 2.0));
            let st = self.settings.flow.clone();
            self.flows.tabs(ui, full, self.win_id, &st);
            return;
        }
        let full = ui.max_rect().expand2(egui::vec2(8.0, 2.0));
        // One section per pane in the workspace; drag between sections copies.
        let slots: Vec<usize> = if self.settings.workspace { self.active_slots().into_iter().filter(|s| !self.slot_nav_hidden[*s]).collect() } else { vec![] };
        let sections: Vec<(Option<usize>, usize)> = if self.settings.workspace { slots.iter().filter_map(|s| Some((Some(*s), self.tab_index(self.slot_active[*s]?)?))).collect() } else { vec![(None, self.active)] };
        let each = full.height() / sections.len().max(1) as f32;
        let mut act: Option<OutlineAct> = None;
        let tk = crate::chrome::tokens_ui(ui);
        for (k, &(slot, ti)) in sections.iter().enumerate() {
            let uid = self.tabs[ti].uid;
            self.outline_state_for(uid);
            let top = full.min.y + each * k as f32;
            let mut area = egui::Rect::from_min_max(egui::pos2(full.min.x, top), egui::pos2(full.max.x, top + each));
            if k > 0 {
                ui.painter().hline(area.x_range(), top + 0.5, egui::Stroke::new(1.0_f32, tk.border_soft));
                area.min.y += 1.0;
            }
            let mut sec = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink2(egui::vec2(8.0, 2.0))).id_salt(("nav-section", slot)));
            sec.set_clip_rect(area.intersect(ui.clip_rect()));
            self.outline_head(&mut sec, area, slot);
            if self.outline_search && ti == self.active {
                self.outline_search_bar(&mut sec);
            }
            let max = self.settings.outline_max_level;
            if let Some(a) = self.outline_section(&mut sec, ti, max) {
                act = Some(a);
            }
        }
        // What follows acts on the section that was used.
        let at = match &act {
            Some(OutlineAct::Star(ti, _) | OutlineAct::Edit(ti, ..) | OutlineAct::Run(ti, ..) | OutlineAct::Export(ti, _) | OutlineAct::Jump(ti, _)) => *ti,
            None => self.active,
        };
        let uid = self.tabs[at].uid;
        self.outline_state_for(uid);
        match act {
            Some(OutlineAct::Star(ti, p)) => {
                self.tabs[ti].editor.toggle_star(p);
            }
            Some(OutlineAct::Edit(ti, what, starts)) => {
                let ctx = ui.ctx().clone();
                let n = starts.len();
                match what {
                    OutlineEdit::Select => {
                        // `selectHeadingAndContents`: the first section's heading to the end of the last one.
                        let ranges = self.tabs[ti].editor.outer_sections(&starts);
                        if let (Some(f), Some(l)) = (ranges.first(), ranges.last()) {
                            let uid = self.tabs[ti].uid;
                            self.focus_uid(uid);
                            let e = &mut self.tabs[ti].editor;
                            let last = l.end - 1;
                            e.sel = cardmirror_core::Selection { anchor: cardmirror_core::Pos::new(f.start, 0), head: cardmirror_core::Pos::new(last, e.doc.paras[last].len()) };
                        }
                    }
                    OutlineEdit::Copy | OutlineEdit::Cut => match self.tabs[ti].editor.sections_clip(&starts) {
                        Some(c) => {
                            crate::clip::publish(&ctx, &c, &self.settings.display);
                            self.clipboard = c;
                            if what == OutlineEdit::Cut && !self.tabs[ti].editor.delete_sections(&starts) {
                                self.say("Copied, but couldn't remove it (a linked copy or read-only view)", &ctx);
                            } else {
                                self.say(if what == OutlineEdit::Cut { "Cut!" } else { "Copied!" }, &ctx);
                            }
                            self.outline_sel.clear();
                        }
                        None => {}
                    },
                    OutlineEdit::Delete => {
                        if self.tabs[ti].editor.delete_sections(&starts) {
                            self.outline_sel.clear();
                        } else {
                            self.say("Couldn't delete (a linked copy or read-only view)", &ctx);
                        }
                    }
                    OutlineEdit::Alphabetize => {
                        if !self.tabs[ti].editor.alphabetize_sections(&starts) {
                            self.say(if n < 2 { "Select two or more headings first" } else { "Already in order" }, &ctx);
                        }
                    }
                }
            }
            Some(OutlineAct::Run(ti, starts, id)) => {
                let ctx = ui.ctx().clone();
                let uid = self.tabs[ti].uid;
                self.focus_uid(uid);
                let a = self.active;
                let ranges = self.tabs[a].editor.outer_sections(&starts);
                let saved = self.tabs[a].editor.sel.clone();
                // Last range first, so earlier positions stay put when a command changes the paragraph count.
                for r in ranges.iter().rev() {
                    let last = r.end - 1;
                    let (from, to) = (cardmirror_core::Pos::new(r.start, 0), cardmirror_core::Pos::new(last, self.tabs[a].editor.doc.paras[last].len()));
                    self.tabs[a].editor.sel = cardmirror_core::Selection { anchor: from, head: to };
                    self.exec(id, &ctx);
                }
                let e = &mut self.tabs[a].editor;
                e.sel = cardmirror_core::Selection { anchor: e.doc.clamp(saved.anchor), head: e.doc.clamp(saved.head) };
            }
            Some(OutlineAct::Export(ti, starts)) => {
                let ctx = ui.ctx().clone();
                let ed = &self.tabs[ti].editor;
                let paras: Vec<cardmirror_core::Para> = ed.outer_sections(&starts).into_iter().flat_map(|r| ed.doc.paras[r].to_vec()).map(|mut p| {
                    // A copy leaves the source's linked copies and live views behind.
                    p.zone = None;
                    p
                }).collect();
                if paras.is_empty() {
                    self.say("Nothing to export", &ctx);
                } else {
                    self.new_tab();
                    let a = self.active;
                    self.tabs[a].editor = Editor::new(Doc::new(paras), self.fresh_id());
                    self.tabs[a].editor.dirty = true;
                    self.say("Exported to a new document. Save it to keep it.", &ctx);
                }
            }
            Some(OutlineAct::Jump(ti, p)) => {
                let uid = self.tabs[ti].uid;
                self.focus_uid(uid);
                self.tabs[ti].editor.jump_to(p);
            }
            None => {}
        }
    }

    /// After an edit, find the outline's selected headings where they are now.
    /// (Folds are kept by heading already.)
    fn outline_catch_up(&mut self, ti: usize) {
        let ed = &self.tabs[ti].editor;
        let now = (self.tabs[ti].uid, ed.changes);
        if self.outline_seen != now && !self.outline_sel_keys.is_empty() {
            let mut at = std::collections::HashMap::new();
            for (i, p) in ed.doc.paras.iter().enumerate().filter(|(_, p)| p.kind.outline_level().is_some()) {
                at.entry(sectiondrag::heading_key(p, i)).or_insert(i);
            }
            let (anchor, sel) = self.outline_sel_keys.split_last().unwrap();
            self.outline_sel = sel.iter().filter_map(|k| at.get(k).copied()).collect();
            self.outline_anchor = at.get(anchor).copied();
        }
        self.outline_seen = now;
        let n = ed.doc.paras.len();
        self.outline_sel.retain(|p| *p < n);
        self.outline_anchor = self.outline_anchor.filter(|p| *p < n);
    }

    /// One document's outline (virtualized rows).
    fn outline_section(&mut self, ui: &mut egui::Ui, ti: usize, max: u8) -> Option<OutlineAct> {
        let uid = self.tabs[ti].uid;
        self.outline_state_for(uid);
        self.outline_catch_up(ti);
        let ed = &self.tabs[ti].editor;
        let key_of = |p: usize| sectiondrag::heading_key(&ed.doc.paras[p], p);
        type Keys = std::collections::HashSet<u64>;
        let shut_of = |p: usize, level: u8, opened: &Keys, folded: &Keys| if level >= max { opened.is_empty() || !opened.contains(&key_of(p)) } else { !folded.is_empty() && folded.contains(&key_of(p)) };
        // The search is live only while its bar is open.
        let q = if self.outline_search { self.outline_query.trim().to_string() } else { String::new() };
        // Deeper headings are there to be opened, unless a search is listing.
        let all: Vec<cardmirror_core::OutlineItem> = ed.doc.outline().into_iter().filter(|it| q.is_empty() || it.level <= max).collect();
        let has_kids: std::collections::HashSet<usize> = all.windows(2).filter(|w| w[1].level > w[0].level).map(|w| w[0].para).collect();
        let (qlevel, qcontent, qshow_all) = (self.settings.nav_search_level, self.settings.nav_search_content, self.settings.nav_search_show_all);
        let search: Option<std::sync::Arc<cardmirror_core::outlinesearch::OutlineSearch>> = if q.is_empty() {
            None
        } else {
            let key = format!("{qlevel}|{qcontent}|{max}|{q}");
            match self.outline_cache.get(&uid) {
                Some((ch, k, s)) if *ch == ed.changes && *k == key => Some(s.clone()),
                _ => {
                    let s = std::sync::Arc::new(cardmirror_core::outlinesearch::search(&ed.doc, &all, &q, qlevel, qcontent));
                    self.outline_cache.insert(uid, (ed.changes, key, s.clone()));
                    Some(s)
                }
            }
        };
        // `item_idx`: each shown row's index in `all`, which is what a search's hits are keyed by.
        let (items, item_idx): (Vec<cardmirror_core::OutlineItem>, Vec<usize>) = if let Some(s) = &search {
            all.iter().enumerate().filter(|(i, _)| qshow_all || s.keep.contains(i)).map(|(i, it)| (it.clone(), i)).unzip()
        } else {
            // Skip everything under a folded heading.
            let mut keep = Vec::with_capacity(all.len());
            let mut idx = Vec::with_capacity(all.len());
            let mut hide_below: Option<u8> = None;
            for (i, it) in all.iter().enumerate() {
                if let Some(l) = hide_below {
                    if it.level > l {
                        continue;
                    }
                    hide_below = None;
                }
                let shut = shut_of(it.para, it.level, &self.outline_opened, &self.outline_folded);
                if shut && has_kids.contains(&it.para) {
                    hide_below = Some(it.level);
                }
                keep.push(it.clone());
                idx.push(i);
            }
            (keep, idx)
        };
        // The matches among the shown rows, in order: what Up / Down walk.
        let hit_rows: Vec<usize> = search.as_ref().map(|s| (0..items.len()).filter(|k| s.hits.contains_key(&item_idx[*k])).collect()).unwrap_or_default();
        if ti == self.active {
            self.outline_hits_shown = search.as_ref().map_or(0, |s| s.hits.len());
        }
        if !hit_rows.is_empty() && self.outline_active >= hit_rows.len() {
            self.outline_active = 0;
        }
        let active_row = (!hit_rows.is_empty()).then(|| hit_rows[self.outline_active.min(hit_rows.len() - 1)]);
        let mut act = None;
        if ti == self.active && std::mem::take(&mut self.outline_enter) {
            if let Some(k) = active_row {
                act = Some(OutlineAct::Jump(ti, items[k].para));
            }
        }
        // The deepest heading shown over the cursor, whatever is folded away.
        let current = items.iter().rfind(|it| it.para <= ed.sel.head.para).map(|it| it.para);
        let tk = crate::chrome::tokens_ui(ui);
        let mut toggle: Option<(usize, bool)> = None;
        let long = self.settings.nav_long;
        // A row's text: size, face and color by level (`.pmd-nav-level-N`).
        let night = ui.visuals().dark_mode;
        // `navFontScalePct`, `formatNavPaneByType`, `navAnalyticItalics`.
        let (scale, by_type, an_italic) = (self.settings.prefs.nav_font_pct.clamp(50, 200) as f32 / 100.0, self.settings.prefs.nav_by_type, self.settings.prefs.nav_analytic_italics);
        let font = |it: &cardmirror_core::OutlineItem| {
            let (mut f, c) = if !by_type {
                (egui::FontId::proportional(13.6), tk.text)
            } else {
                match it.level {
                    1 => (egui::FontId::new(15.2, crate::chrome::heavy_family()), tk.text),
                    2 => (egui::FontId::new(14.4, crate::chrome::bold_family()), tk.text),
                    3 => (egui::FontId::new(13.6, egui::FontFamily::Name(fonts::UI_MEDIUM.into())), tk.text),
                    _ => (egui::FontId::proportional(13.6), if it.kind == Kind::Analytic { if night { Color32::from_rgb(0x8a, 0xa9, 0xd1) } else { Color32::from_rgb(0x1f, 0x38, 0x64) } } else { tk.text_muted }),
                }
            };
            if an_italic && it.kind == Kind::Analytic {
                f.family = egui::FontFamily::Name(fonts::UI_ITALIC.into());
            }
            f.size *= scale;
            (f, c)
        };
        let title_of = |it: &cardmirror_core::OutlineItem| {
            let t = it.title.trim();
            if t.is_empty() { format!("({})", it.kind.label()) } else { t.to_string() }
        };
        // Where each row's chevron and label start.
        let chevron_x = |level: u8| 15.0 + 12.0 * (level as f32 - 1.0);
        let label_x = |level: u8| match level {
            1 => 29.6,
            2 => 41.1,
            3 => 52.5,
            _ => 64.5,
        };
        let list_w = ui.available_width();
        // Wrapped headings make their rows taller; the rest are fixed.
        let wraps = |it: &cardmirror_core::OutlineItem| long == 2 && q.is_empty() && it.level <= 3;
        let row_job = |it: &cardmirror_core::OutlineItem, w: f32| {
            let (f, c) = font(it);
            egui::text::LayoutJob::simple(title_of(it), f, c, w)
        };
        let mut tops = Vec::with_capacity(items.len() + 1);
        let mut y = 0.0;
        for it in &items {
            tops.push(y);
            let line = match it.level {
                1 => 18.0,
                2 => 17.0,
                _ => 16.0,
            };
            let lines = if wraps(it) { ui.fonts(|f| f.layout_job(row_job(it, list_w + 8.0 - label_x(it.level) - 21.0))).rows.len().max(1) } else { 1 };
            y += line * lines as f32 + 6.4;
        }
        tops.push(y);
        let win = self.win_id;
        let dragging = self.sdrag.as_ref().is_some_and(|d| d.win == win);
        let mut lift: Option<usize> = None;
        let mut drag_row: Option<(usize, u8, Option<bool>)> = None;
        // Only the visible rows are built, so a 5,000-card file costs nothing extra.
        egui::ScrollArea::vertical().id_salt(("outline", self.tabs[ti].uid)).auto_shrink([false, false]).show_viewport(ui, |ui, vp| {
            let w = ui.available_width();
            let (_, area) = ui.allocate_space(egui::vec2(w, y));
            // Rows reach the pane's left edge, past the panel's margin.
            let left = area.min.x - 8.0;
            ui.set_clip_rect(egui::Rect::from_min_max(egui::pos2(left, ui.clip_rect().min.y), ui.clip_rect().max));
            let first = tops.partition_point(|t| *t <= vp.min.y).saturating_sub(1);
            let last = tops.partition_point(|t| *t < vp.max.y).min(items.len());
            // The deepest heading shown over each match of the Find bar.
            let found = |k: usize| {
                let end = items.get(k + 1).map_or(usize::MAX, |n| n.para);
                ed.find.matches.iter().any(|m| (items[k].para..end).contains(&m.para))
            };
            let mut ids = std::collections::HashSet::new();
            for (k, it) in items.iter().enumerate().take(last).skip(first) {
                // A row is its heading, not its place: a menu left open on it
                // stays with it when a partner adds or deletes above.
                let key = key_of(it.para);
                let row = if ids.insert(key) { (key, 0) } else { (key, it.para + 1) };
                let rect = egui::Rect::from_min_max(egui::pos2(left, area.min.y + tops[k]), egui::pos2(area.max.x, area.min.y + tops[k + 1]));
                let title = title_of(it);
                let hit = search.as_ref().and_then(|s| s.hits.get(&item_idx[k]).copied());
                let starred = ed.doc.paras[it.para].starred;
                let r = ui
                    .interact(rect, egui::Id::new(("outline-row", uid, row)), egui::Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let under = ui.rect_contains_pointer(rect);
                let over = under && !dragging;
                // The current or picked heading: a tinted row with a blue bar.
                let picked = self.outline_sel.contains(&it.para);
                let lit = picked || (self.outline_sel.is_empty() && current == Some(it.para));
                // `navFollowCursor`: a new section under the cursor scrolls its
                // heading into view.
                if current == Some(it.para) && self.settings.prefs.nav_follow_cursor && self.outline_followed != Some((uid, it.para)) {
                    self.outline_followed = Some((uid, it.para));
                    ui.scroll_to_rect(rect, None);
                }
                let dark = ui.visuals().dark_mode;
                let (fill, bar) = if lit {
                    let (soft, mid, bar) = if dark { (0x1f2a45, 0x2a3a60, 0x6b8fee) } else { (0xeaf2ff, 0xd8e7ff, 0x2867d8) };
                    let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
                    (c(if over { mid } else { soft }), c(bar))
                } else if starred {
                    (Color32::from_rgba_unmultiplied(224, 161, 0, 41), Color32::TRANSPARENT)
                } else if over {
                    (tk.surface, if dark { Color32::from_gray(0x55) } else { Color32::from_gray(0xc0) })
                } else {
                    (Color32::TRANSPARENT, Color32::TRANSPARENT)
                };
                ui.painter().rect_filled(rect, 0.0, fill);
                ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())), 0.0, bar);
                if active_row == Some(k) {
                    ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.5_f32, Color32::from_rgb(0xE0, 0x9A, 0x00)), egui::StrokeKind::Inside);
                    if std::mem::take(&mut self.outline_active_moved) {
                        ui.scroll_to_rect(rect, None);
                    }
                }
                let (font_id, color) = font(it);
                // `showCitePreview`: a hovered tag shows its card's cite at the right.
                let cite = (over && self.settings.prefs.cite_preview && it.kind == Kind::Tag)
                    .then(|| {
                        let doc = &self.tabs[ti].editor.doc;
                        doc.paras.iter().skip(it.para + 1).take_while(|p| matches!(p.kind, Kind::Normal | Kind::Undertag | Kind::Raw)).find(|p| p.has_cite()).map(|p| p.runs.iter().filter(|r| r.marks.evidence == Some(cardmirror_core::Evidence::Cite)).map(|r| r.text.as_str()).collect::<String>().trim().to_string())
                    })
                    .flatten()
                    .filter(|c| !c.is_empty());
                let cite_w = cite.as_ref().map_or(0.0, |c| ui.painter().layout_no_wrap(c.clone(), egui::FontId::proportional(12.0 * scale), tk.text_muted).size().x.min(rect.width() * 0.45) + 10.0);
                let label = egui::Rect::from_min_max(egui::pos2(left + label_x(it.level), rect.min.y + 3.2), egui::pos2(rect.max.x - 12.0 - cite_w, rect.max.y - 3.2));
                if let Some(c) = &cite {
                    let mut j = egui::text::LayoutJob::simple_singleline(c.clone(), egui::FontId::proportional(12.0 * scale), tk.text_muted);
                    j.wrap = egui::text::TextWrapping::truncate_at_width(cite_w - 10.0);
                    let g = ui.painter().layout_job(j);
                    ui.painter().galley(egui::pos2(rect.max.x - 12.0 - g.size().x, rect.center().y - g.size().y / 2.0), g, tk.text_muted);
                }
                // A search hit marks the matched text; a match only in the
                // text under the heading gets a dot.
                let mut job = egui::text::LayoutJob::default();
                let part = |a: usize, b: usize| title.chars().skip(a).take(b.saturating_sub(a)).collect::<String>();
                let fmt = |bg: Color32, col: Color32| egui::TextFormat { font_id: font_id.clone(), color: col, background: bg, ..Default::default() };
                let n = title.chars().count();
                match hit {
                    None => job.append(&title, 0.0, fmt(Color32::TRANSPARENT, color)),
                    Some(range) => {
                        let lead = it.title.chars().take_while(|c| c.is_whitespace()).count();
                        let (s, e) = range.map_or((0, 0), |(s, e)| (s.saturating_sub(lead).min(n), e.saturating_sub(lead).min(n)));
                        if range.is_none() {
                            job.append("• ", 0.0, fmt(Color32::TRANSPARENT, Color32::from_rgb(0xE0, 0x9A, 0x00)));
                        }
                        job.append(&part(0, s), 0.0, fmt(Color32::TRANSPARENT, color));
                        job.append(&part(s, e), 0.0, fmt(Color32::from_rgba_unmultiplied(0xFF, 0xD2, 0x00, 130), color));
                        job.append(&part(e, n), 0.0, fmt(Color32::TRANSPARENT, color));
                    }
                }
                let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                if wraps(it) {
                    job.wrap.max_width = label.width();
                    let g = painter.layout_job(job);
                    painter.galley(label.min, g, color);
                } else {
                    let whole = painter.layout_job(job.clone());
                    let y = |g: &egui::Galley| label.center().y - g.size().y / 2.0;
                    let tail = if long == 1 && hit.is_none() && it.level <= 3 { nav_label_tail(&title) } else { 0 };
                    if whole.size().x <= label.width() {
                        painter.galley(egui::pos2(label.min.x, y(&whole)), whole, color);
                    } else if tail > 0 {
                        // Cut in the middle: the last few characters stay.
                        let end = painter.layout_no_wrap(title[tail..].to_string(), font_id.clone(), color);
                        let mut head = egui::text::LayoutJob::simple(title[..tail].to_string(), font_id.clone(), color, 0.0);
                        head.wrap = egui::text::TextWrapping::truncate_at_width((label.width() - end.size().x).max(10.0));
                        let head = painter.layout_job(head);
                        let x = label.min.x + head.size().x;
                        painter.galley(egui::pos2(label.min.x, y(&head)), head, color);
                        painter.galley(egui::pos2(x, y(&end)), end, color);
                    } else {
                        job.wrap = egui::text::TextWrapping::truncate_at_width(label.width());
                        let g = painter.layout_job(job);
                        painter.galley(egui::pos2(label.min.x, y(&g)), g, color);
                    }
                }
                if found(k) {
                    let at = egui::pos2(rect.max.x - 7.0, rect.center().y);
                    let c = crate::chrome::find_colors();
                    ui.painter().circle(at, 3.0, c.current.to_opaque(), egui::Stroke::new(1.0_f32, c.outline.gamma_multiply(0.6)));
                }
                let folds = q.is_empty() && has_kids.contains(&it.para);
                let shut = shut_of(it.para, it.level, &self.outline_opened, &self.outline_folded);
                let line_y = rect.min.y + 3.2 + (font_id.size * 1.18) / 2.0;
                if folds {
                    let size = font_id.size * 0.7;
                    let at = egui::Rect::from_center_size(egui::pos2(left + chevron_x(it.level) + size / 2.0, line_y), egui::vec2(size + 4.0, rect.height()));
                    let resp = ui.interact(at, egui::Id::new(("outline-fold", uid, row)), egui::Sense::click()).on_hover_text(if shut { "Expand" } else { "Collapse" });
                    crate::chrome::paint_icon(ui, at.center(), size, if shut { "chevron-right" } else { "chevron-down" }, if resp.hovered() { tk.text } else { tk.text_faint });
                    if resp.clicked() {
                        toggle = Some((it.para, it.level >= max));
                    }
                }
                // The star, in the indent: there on hover, gold once set.
                if it.kind != Kind::Pocket && (starred || over) && search.is_none() {
                    let at = egui::Rect::from_center_size(egui::pos2(left + 3.0 + 4.8 + 6.0, rect.center().y), egui::vec2(13.3, 13.3));
                    let resp = ui.interact(at, egui::Id::new(("outline-star", uid, row)), egui::Sense::click()).on_hover_text(if starred { "Unstar" } else { "Star" });
                    let gold = Color32::from_rgb(0xe0, 0xa1, 0x00);
                    let c = if starred || resp.hovered() { gold } else { tk.text_muted.gamma_multiply(0.7) };
                    crate::chrome::paint_icon(ui, at.center(), 12.0, if starred { "star-filled" } else { "star" }, c);
                    if resp.clicked() {
                        act = Some(OutlineAct::Star(ti, it.para));
                    }
                }
                let r = r.on_hover_text(format!("Click to jump. {}-click or Shift-click to select several (right-click for Cut, Copy, Delete, Alphabetize). Drag to move it, or onto the page, another pane or the dropzone; hold {} to copy.", if cfg!(target_os = "macos") { "\u{2318}" } else { "Ctrl" }, if cfg!(target_os = "macos") { "Option" } else { "Ctrl" }));
                if r.clicked() {
                    let m = ui.input(|i| i.modifiers);
                    if m.command {
                        if let Some(at) = self.outline_sel.iter().position(|p| *p == it.para) {
                            self.outline_sel.remove(at);
                        } else {
                            self.outline_sel.push(it.para);
                        }
                        self.outline_anchor = Some(it.para);
                    } else if m.shift && self.outline_anchor.is_some() {
                        // Every shown heading at this level between the anchor and here.
                        let a = self.outline_anchor.unwrap();
                        let (lo, hi) = (a.min(it.para), a.max(it.para));
                        self.outline_sel = items.iter().filter(|x| x.level == it.level && x.para >= lo && x.para <= hi).map(|x| x.para).collect();
                    } else {
                        self.outline_sel.clear();
                        self.outline_anchor = Some(it.para);
                        act = Some(OutlineAct::Jump(ti, it.para));
                        // Two plain clicks on the same heading fold it, after the jump.
                        let (now, was) = (ui.input(|i| i.time), self.outline_clicked.take());
                        if was.is_some_and(|(u, p, t)| (u, p) == (uid, it.para) && now - t < 0.5) {
                            if q.is_empty() && has_kids.contains(&it.para) {
                                toggle = Some((it.para, it.level >= max));
                            }
                        } else {
                            self.outline_clicked = Some((uid, it.para, now));
                        }
                    }
                }
                {
                    let on_sel = self.outline_sel.contains(&it.para);
                    let targets: Vec<usize> = if on_sel { self.outline_sel.clone() } else { vec![it.para] };
                    let what = if targets.len() > 1 { format!("{} headings", targets.len()) } else { "heading".to_string() };
                    crate::chrome::context_menu(&r, |ui| {
                        // Search results: only what leaves the document as it is.
                        if search.is_some() {
                            if ui.button(format!("Select {what} and contents")).clicked() {
                                act = Some(OutlineAct::Edit(ti, OutlineEdit::Select, targets.clone()));
                                ui.close();
                            }
                            if ui.button(format!("Copy {what} and contents")).clicked() {
                                act = Some(OutlineAct::Edit(ti, OutlineEdit::Copy, targets.clone()));
                                ui.close();
                            }
                            return;
                        }
                        if ui.button(format!("Cut {what} and contents")).clicked() {
                            act = Some(OutlineAct::Edit(ti, OutlineEdit::Cut, targets.clone()));
                            ui.close();
                        }
                        if ui.button(format!("Copy {what} and contents")).clicked() {
                            act = Some(OutlineAct::Edit(ti, OutlineEdit::Copy, targets.clone()));
                            ui.close();
                        }
                        if ui.button(format!("Delete {what} and contents")).clicked() {
                            act = Some(OutlineAct::Edit(ti, OutlineEdit::Delete, targets.clone()));
                            ui.close();
                        }
                        if targets.len() > 1 && ui.button(format!("Alphabetize {what}")).on_hover_text("Sorts the selected sections into the places they occupy").clicked() {
                            act = Some(OutlineAct::Edit(ti, OutlineEdit::Alphabetize, targets.clone()));
                            ui.close();
                        }
                        ui.separator();
                        // The toolbar's Doc and Card menus, acting on the clicked heading(s) and what is under them.
                        // Doc is for pockets, hats and blocks only (a tag is one card: the Card menu covers it).
                        let c = self.settings.colors.clone();
                        let hl_except = format!("Standardize Highlighting (except {})", cardmirror_core::colors::highlight_label(&c.highlight_exception));
                        let sh_except = format!("Standardize Background Color (except {})", cardmirror_core::colors::shading_label(&c.shading_exception));
                        let shrink_to = format!("Shrink to {} pt", self.settings.shrink_to_pt.unwrap_or(4.0));
                        if targets.iter().all(|&t| ed.doc.paras[t].kind.outline_level().is_some_and(|l| l < 4)) {
                            ui.menu_button("Doc", |ui| {
                                let sections: [(&str, Vec<(&'static str, String)>); 4] = [
                                    ("Cleanup", vec![("convertAnalyticsToTags", "Convert Analytics to Tags".into()), ("convertCitedAnalyticsToTags", "Convert Cited Analytics to Tags".into()), ("fixFormattingGaps", "Fix Formatting Gaps".into()), ("removeHyperlinks", "Remove Hyperlinks".into()), ("linkUrls", "Link URLs".into())]),
                                    ("Highlighting", vec![("standardizeHighlight", "Standardize Highlighting".into()), ("standardizeShading", "Standardize Background Color".into()), ("standardizeHighlightExcept", hl_except.clone()), ("standardizeShadingExcept", sh_except.clone())]),
                                    ("Select", vec![("selectSimilar", "Select Similar Formatting".into())]),
                                    ("Text size", vec![("shrinkAll", "Shrink All".into())]),
                                ];
                                for (k, (title, rows)) in sections.iter().enumerate() {
                                    if k > 0 {
                                        ui.separator();
                                    }
                                    ui.label(RichText::new(*title).small().weak());
                                    for (id, label) in rows {
                                        if ui.button(label).clicked() {
                                            act = Some(OutlineAct::Run(ti, targets.clone(), id));
                                            ui.close();
                                        }
                                    }
                                }
                            });
                        }
                        ui.menu_button("Card", |ui| {
                            let rehl = ed.offers_rehighlight();
                            let sections: [(&str, Vec<(&'static str, String)>); 5] = [
                                ("Condense", vec![("condenseDefault", "Condense".into()), ("condenseNoIntegrity", "Condense without paragraph integrity".into()), ("condenseNoIntegrityWithPilcrows", "Condense with pilcrows".into()), ("condenseWithWarning", "Condense with warning".into()), ("uncondense", "Uncondense".into())]),
                                ("Excerpt", vec![("createReference", "Create Reference".into()), ("extractUndertag", "Extract Undertag".into())]),
                                ("Export", vec![("@export", "Export as New File…".into())]),
                                ("Highlighting", vec![("lockHighlighting", "Lock Highlighting".into()), if rehl { ("rehighlightCard", "Rehighlight Card".into()) } else { ("unhighlightCard", "Unhighlight Card".into()) }, ("highlightToShading", "Highlight to Background".into()), ("shadingToHighlight", "Background to Highlight".into())]),
                                ("Shrink", vec![("shrink", "Shrink".into()), ("shrinkToSize", shrink_to.clone())]),
                            ];
                            for (k, (title, rows)) in sections.iter().enumerate() {
                                if k > 0 {
                                    ui.separator();
                                }
                                ui.label(RichText::new(*title).small().weak());
                                for (id, label) in rows {
                                    if ui.button(label).clicked() {
                                        act = Some(if *id == "@export" { OutlineAct::Export(ti, targets.clone()) } else { OutlineAct::Run(ti, targets.clone(), id) });
                                        ui.close();
                                    }
                                }
                            }
                        });
                        // How long the readers take over this much (their first two).
                        let readers: Vec<_> = self.settings.reading.readers.iter().take(2).cloned().collect();
                        if !readers.is_empty() {
                            ui.separator();
                            let key = egui::Id::new(("outline-read-times", ti, targets.clone(), ed.changes));
                            let counts = match ui.data(|d| d.get_temp::<cardmirror_core::readtime::ReadCounts>(key)) {
                                Some(c) => c,
                                None => {
                                    let mut c = cardmirror_core::readtime::ReadCounts::default();
                                    for r in ed.outer_sections(&targets) {
                                        let last = r.end - 1;
                                        c = c.add(cardmirror_core::readtime::range_counts(&ed.doc, cardmirror_core::Pos::new(r.start, 0), cardmirror_core::Pos::new(last, ed.doc.paras[last].len())));
                                    }
                                    ui.data_mut(|d| d.insert_temp(key, c));
                                    c
                                }
                            };
                            for r in &readers {
                                ui.label(RichText::new(format!("{}: {}", r.name, cardmirror_core::readtime::format_time_for(counts, r, ed.lay))).weak());
                            }
                        }
                        if it.kind != Kind::Pocket {
                            ui.separator();
                            if ui.button(if starred { "Unstar" } else { "Star" }).on_hover_text("Starred headings are what Save Starred Doc keeps").clicked() {
                                act = Some(OutlineAct::Star(ti, it.para));
                                ui.close();
                            }
                        }
                    });
                }
                if r.drag_started_by(egui::PointerButton::Primary) && self.settings.prefs.drag_rearrange && !dragging {
                    lift = Some(it.para);
                }
                if under && dragging {
                    let foldable = q.is_empty() && has_kids.contains(&it.para);
                    drag_row = Some((it.para, it.level, (foldable && shut).then_some(it.level >= max)));
                }
                if self.sdrag.as_ref().is_some_and(|d| d.win == win && d.takes_row(uid, it.para)) {
                    ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill.gamma_multiply(0.65));
                }
            }
            // Where a drag would land: between the rows, or past the last. A
            // search's rows aren't neighbours, so nothing lands between them.
            if let Some(d) = self.sdrag.as_mut().filter(|d| d.win == win && !d.absorb && search.is_none() && !ed.read_only && !ed.reader_view) {
                let zone = |k: usize| ed.doc.paras[items[k].para].zone;
                let mut slots: Vec<(usize, f32)> = Vec::new();
                for (k, it) in items.iter().enumerate() {
                    let at = match zone(k) {
                        // A linked copy is one thing: only the place above it.
                        Some(_) if k > 0 && zone(k - 1) == zone(k) => continue,
                        Some(z) => ed.doc.zone_range(z).map_or(it.para, |r| r.start),
                        None if d.any || it.level <= d.level => it.para,
                        None => continue,
                    };
                    slots.push((at, area.min.y + tops[k]));
                }
                slots.push((ed.doc.paras.len(), area.min.y + y));
                let view = ui.clip_rect();
                d.over_outline(ui.ctx(), uid, view, &slots);
                if let Some(p) = ui.input(|i| i.pointer.latest_pos()).filter(|p| view.contains(*p)) {
                    let step = 10.0 * ui.input(|i| i.stable_dt).min(0.1) * 60.0;
                    let by = if p.y < view.min.y + 30.0 { step } else if p.y > view.max.y - 30.0 { -step } else { 0.0 };
                    if by != 0.0 {
                        ui.scroll_with_delta_animation(egui::vec2(0.0, by), egui::style::ScrollAnimation::none());
                        ui.ctx().request_repaint();
                    }
                }
            }
        });
        let searching = search.is_some();
        let toggle = toggle.map(|(p, deep)| (key_of(p), deep));
        self.outline_sel_keys = if self.outline_sel.is_empty() && self.outline_anchor.is_none() {
            Vec::new()
        } else {
            self.outline_sel.iter().copied().chain([self.outline_anchor.unwrap_or(usize::MAX)]).map(|p| if p == usize::MAX { 0 } else { key_of(p) }).collect()
        };
        if let Some(para) = lift {
            if !self.outline_sel.contains(&para) {
                self.outline_sel.clear();
                self.outline_anchor = Some(para);
            }
            let starts = if self.outline_sel.is_empty() { vec![para] } else { self.outline_sel.clone() };
            self.begin_section_drag(ti, &starts, searching, false);
        } else if dragging {
            self.section_drag_folds(&ui.ctx().clone(), ti, drag_row);
        }
        if let Some((key, deep)) = toggle {
            self.flip_fold(key, deep);
        }
        act
    }

    /// Which cloud-sync service holds `path` (cached; symlinks resolved).
    fn cloud_for(&mut self, path: &Path) -> Option<cardmirror_core::cloud::Provider> {
        if let Some(c) = self.cloud_cache.get(path) {
            return *c;
        }
        let env = self.cloud_env();
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let shown = real.to_string_lossy().into_owned();
        // Windows' canonical form carries a \\?\ prefix the sync clients' paths don't.
        let hit = cardmirror_core::cloud::classify(shown.strip_prefix(r"\\?\").unwrap_or(&shown), env);
        self.cloud_cache.insert(path.to_path_buf(), hit);
        hit
    }

    fn cloud_env(&mut self) -> &cardmirror_core::cloud::CloudEnv {
        self.cloud_env.get_or_insert_with(|| {
            let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
            let home = var("HOME").or_else(|| var("USERPROFILE")).unwrap_or_default();
            let info: Option<serde_json::Value> = [var("APPDATA").map(|d| PathBuf::from(d).join("Dropbox/info.json")), var("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Dropbox/info.json")), Some(PathBuf::from(&home).join(".dropbox/info.json"))]
                .into_iter()
                .flatten()
                .find_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok());
            let dropbox_roots = info.as_ref().and_then(|v| v.as_object()).map(|o| o.values().filter_map(|a| a.get("path")?.as_str().map(String::from)).collect()).unwrap_or_default();
            cardmirror_core::cloud::CloudEnv {
                windows: cfg!(windows),
                mac: cfg!(target_os = "macos"),
                home,
                onedrive_roots: ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"].iter().filter_map(|k| var(k)).collect(),
                dropbox_roots,
            }
        })
    }

    /// A message posted without a clock goes once there was time to read it.
    fn time_status(&mut self, now: f64) {
        if let Some((msg, until)) = self.status.as_mut().filter(|s| s.1 == f64::INFINITY) {
            *until = now + notices::read_secs(msg);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.style_mut().override_font_id = Some(egui::FontId::new(12.8, egui::FontFamily::Name(fonts::UI_DIGITS.into())));
            let muted = crate::chrome::tokens_ui(ui).text_secondary;
            ui.visuals_mut().widgets.noninteractive.fg_stroke.color = muted;
            // The document's read time isn't the flow's.
            let flowing = self.flows.focused(self.win_id) && !self.settings.workspace;
            // With panes, each has its own in its footer.
            if !flowing && !self.settings.workspace {
                let t = crate::chrome::tokens_ui(ui);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(18.4, 18.4), egui::Sense::click());
                crate::chrome::button_face(ui, r, &resp, false, true);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Σ", egui::FontId::proportional(12.8), t.text);
                if resp.on_hover_text("Word count and every reader's read time").clicked() {
                    self.word_count_open = true;
                }
                let rs = self.settings.reading.clone();
                rs.readout_ui(ui, &mut self.tabs[self.active].editor, "Selection");
            }
            let e = &self.tabs[self.active].editor;
            let h = e.sel.head;
            // `showCursorColorNames`: the stored highlight and background at the cursor.
            if self.settings.prefs.cursor_color_names {
                let m = e.doc.paras[h.para].marks_at(h.offset.saturating_sub(if h.offset > 0 { 1 } else { 0 }));
                let name = |v: &Option<String>| v.as_deref().filter(|x| !x.is_empty()).map_or("none".to_string(), |x| {
                    let mut c = x.chars();
                    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
                });
                ui.label(format!("Hl: {} \u{b7} Sh: {}", name(&m.highlight), name(&m.shading)));
            }
            if e.read_mode {
                ui.separator();
                ui.label(RichText::new("Read mode").strong());
            }
            if e.reader_view {
                ui.separator();
                ui.label(RichText::new("Reading view").strong());
            }
            if let Some(h) = &self.tabs[self.active].collab {
                ui.separator();
                let what = if h.spectator { "Watching" } else { "Shared session" };
                let watching = if h.watchers > 0 && !h.spectator { format!(" · {} watching", h.watchers) } else { String::new() };
                ui.label(RichText::new(format!("{what}: {}{watching}", h.status)).strong());
                // Who's here: one dot each, you first (hover for the name).
                if !self.settings.hide_partner_cursors {
                    let me = self.settings.pairing_name.trim();
                    let me = if me.is_empty() { "Partner" } else { me };
                    let own = cardmirror_core::usercolor::hue_for_code(&self.sharing.keys.own_code()).unwrap_or(h.me.1);
                    let following = self.tabs[self.active].editor.follow.as_ref().map(|f| f.0.as_str());
                    let dots = std::iter::once((format!("{me} (you)"), own, 0, None)).chain(h.peers.iter().map(|p| {
                        let tip = if following == Some(p.peer.as_str()) {
                            format!("Following {}. Scroll, or click again, to stop.", p.name)
                        } else if p.away {
                            format!("{} (in another document right now). Click to follow them.", p.name)
                        } else {
                            format!("{}. Click to follow them.", p.name)
                        };
                        (tip, p.hue, if p.away { 2 } else { 1 }, Some(p))
                    }));
                    let mut picked = None;
                    for (name, hue, kind, peer) in dots {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), if peer.is_some() { egui::Sense::click() } else { egui::Sense::hover() });
                        let col = crate::editor::hsl(hue, 0.7, 0.45);
                        let (p, t) = (ui.painter(), crate::chrome::tokens_ui(ui));
                        match kind {
                            // Away: a faint fill inside a dashed ring.
                            2 => {
                                p.circle_filled(r.center(), 3.4, col.gamma_multiply(0.35));
                                let ring: Vec<egui::Pos2> = (0..=24).map(|i| r.center() + 3.4 * egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 24.0)).collect();
                                p.extend(egui::Shape::dashed_line(&ring, egui::Stroke::new(1.3_f32, col), 2.0, 1.4));
                            }
                            _ => {
                                p.circle_filled(r.center(), 4.0, col);
                                if kind == 0 {
                                    p.circle_stroke(r.center(), 5.5, egui::Stroke::new(1.0_f32, t.border));
                                }
                            }
                        }
                        if let Some(p) = peer {
                            let followed = following == Some(p.peer.as_str());
                            if followed || resp.hovered() {
                                p_ring(ui, r.center(), col, if followed { 6.2 } else { 5.8 });
                            }
                            // A small eye above the dot of the one followed.
                            if followed {
                                crate::chrome::paint_icon(ui, r.center() - egui::vec2(0.0, 10.5), 9.5, "eye", col);
                            }
                            let resp = if resp.hovered() { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
                            if resp.on_hover_text(name).clicked() {
                                picked = Some((p.peer.clone(), p.name.clone(), p.away, followed));
                            }
                        } else {
                            resp.on_hover_text(name);
                        }
                    }
                    if let Some((peer, name, away, followed)) = picked {
                        let msg = if followed {
                            format!("Stopped following {name}.")
                        } else if away {
                            format!("Following {name}. They're in another document; your view moves once they're back here.")
                        } else {
                            format!("Following {name}. Scroll to stop.")
                        };
                        self.tabs.iter_mut().for_each(|t| t.editor.follow = None);
                        self.tabs[self.active].editor.follow = (!followed).then_some((peer, name));
                        let ctx = ui.ctx().clone();
                        self.say(msg, &ctx);
                    }
                }
            }
            // With panes, each pane's footer has its own.
            if !self.settings.workspace {
                self.file_badge(ui, now, self.active);
            }
            {
                // The desktop's icon-only search pill.
                let t = crate::chrome::tokens_ui(ui);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(34.8, 17.2), egui::Sense::click());
                // Filled under the pointer (`#status-search-btn:hover`).
                let over = resp.hovered();
                ui.painter().rect(r, 8.6, if over { t.text_secondary } else { Color32::TRANSPARENT }, egui::Stroke::new(1.0_f32, t.text_secondary), egui::StrokeKind::Inside);
                crate::chrome::paint_icon(ui, r.center(), 15.2, "search", if !over { t.text_secondary } else if ui.visuals().dark_mode { t.bg } else { Color32::WHITE });
                if resp.on_hover_text("Search Everything (Ctrl+Shift+Space)").clicked() {
                    let ctx = ui.ctx().clone();
                    self.open_palette(&ctx);
                }
            }
            self.round_pill(ui);
            self.updater.chip(ui);
            self.cite_model_chip(ui);
            self.plugin_installer.chip(ui);
            self.notice_chip(ui);
            self.time_status(now);
            if let Some((msg, until)) = &self.status {
                if now < *until {
                    ui.separator();
                    // Room left for the button after it and the zoom at the end.
                    let room = (ui.available_width() - 130.0).max(60.0);
                    let text = egui::WidgetText::from(msg.as_str()).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, egui::TextStyle::Body);
                    let cut = text.elided;
                    let r = ui.label(text);
                    if cut {
                        r.on_hover_text(msg);
                    }
                    let mut undo_send = false;
                    if msg.starts_with("Sent to speech doc:") && self.sent_undo.is_some() && ui.small_button("Undo").clicked() {
                        undo_send = true;
                    }
                    if undo_send {
                        self.undo_send(ui.ctx());
                        return;
                    }
                    // `exportSaveUndo`: Undo moves the new copy to the trash (in place of Show in folder).
                    if msg.starts_with("Saved to ") && self.settings.prefs.export_save_undo && self.last_copy_file.is_some() {
                        if ui.small_button("Undo").clicked() {
                            if let Some(f) = self.last_copy_file.take() {
                                let m = match trash::delete(&f) {
                                    Ok(()) => "Moved the saved copy to the trash.".to_string(),
                                    Err(e) => format!("Couldn't move it to the trash: {e}"),
                                };
                                self.say(m, ui.ctx());
                                return;
                            }
                        }
                    } else if msg.contains(" saved: ") || msg.starts_with("Saved to ") {
                        if let Some(dir) = self.last_copy_folder.clone() {
                            if ui.small_button("Show in folder").clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("file://{}", dir.display())));
                            }
                        }
                    }
                    if *until == f64::MAX && ui.small_button("×").clicked() {
                        self.status = None;
                    }
                } else {
                    self.status = None;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // [-] 100% [+], the desktop's zoom controls.
                let t = crate::chrome::tokens_ui(ui);
                ui.spacing_mut().item_spacing.x = 6.4;
                let zbtn = |ui: &mut egui::Ui, name: &str, tip: &str| {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.4, 18.4), egui::Sense::click());
                    crate::chrome::button_face(ui, r, &resp, false, true);
                    crate::chrome::paint_icon(ui, r.center(), 12.8, name, t.text_secondary);
                    resp.on_hover_text(tip).clicked()
                };
                let flow = self.flows.zoom(self.win_id);
                if zbtn(ui, "plus", "Zoom in") && !self.flows.zoom_by(self.win_id, Some(10)) {
                    self.settings.display.zoom = (self.settings.display.zoom + 0.1).min(3.0);
                }
                let (r, resp) = ui.allocate_exact_size(egui::vec2(48.0, 18.0), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 3.0, t.hover);
                }
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("{:.0}%", flow.map_or(self.settings.display.zoom * 100.0, |z| z as f32)), egui::FontId::proportional(12.8), t.text_secondary);
                if resp.on_hover_text("Reset zoom").clicked() && !self.flows.zoom_by(self.win_id, None) {
                    self.settings.display.zoom = 1.0;
                }
                if zbtn(ui, "minus", "Zoom out") && !self.flows.zoom_by(self.win_id, Some(-10)) {
                    self.settings.display.zoom = (self.settings.display.zoom - 0.1).max(0.5);
                }
            });
        });
    }

    /// Where the document's file is (`createPaneDiskBadge`): a computer, or
    /// its sync service's mark; amber with a time when it changed on disk.
    fn file_badge(&mut self, ui: &mut egui::Ui, now: f64, i: usize) {
        use cardmirror_core::cloud::Provider;
        let Some(path) = self.tabs[i].path.clone() else { return };
        let cloud = self.cloud_for(&path);
        let t = crate::chrome::tokens_ui(ui);
        let (uid, disk) = (self.tabs[i].uid, &self.tabs[i].disk);
        const HINT: &str = if crate::os::CAN_DRAG_FILES { "Drag it into another app to share the file. Click to show it in its folder; right-click to copy its path." } else { "Click to show it in its folder; right-click to copy its path." };
        let (label, tip, changed) = match disk {
            crate::disk::State::Changed { since, .. } => {
                let when = crate::disk::relative_time(now - since);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(30));
                (when.clone(), format!("Changed on disk {when}: another device or program wrote it. Click to decide."), true)
            }
            crate::disk::State::KeptCopy { .. } => ("Copy".into(), "This is a copy saved beside the original because the original changed on disk. Click for the original.".into(), true),
            crate::disk::State::Local => (String::new(), cloud.map_or(format!("On this computer. {HINT}"), |p| format!("In {} \u{b7} as of last sync. {HINT}", p.label())), false),
        };
        let (icon, tint) = match cloud {
            None => ("disk-local", t.text_muted),
            Some(Provider::Dropbox) => ("disk-dropbox", Color32::WHITE),
            Some(Provider::OneDrive) => ("disk-onedrive", Color32::WHITE),
            Some(Provider::GoogleDrive) => ("disk-gdrive", Color32::WHITE),
            Some(Provider::ICloud) => ("disk-icloud", Color32::WHITE),
            #[allow(unreachable_patterns)]
            Some(_) => ("disk-cloud", t.text_muted),
        };
        let amber = matches!(disk, crate::disk::State::Changed { .. });
        let dark = ui.visuals().dark_mode;
        let color = if !amber { t.text_muted } else if dark { Color32::from_rgb(0xf0, 0xb4, 0x29) } else { Color32::from_rgb(0x8a, 0x5a, 0x00) };
        let g = ui.painter().layout_no_wrap(label, egui::FontId::proportional(10.9), color);
        let w = 23.0 + if g.size().x > 0.0 { g.size().x + 3.0 } else { 0.0 };
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 17.0), if crate::os::CAN_DRAG_FILES { egui::Sense::click_and_drag() } else { egui::Sense::click() });
        if resp.drag_started_by(egui::PointerButton::Primary) {
            crate::os::drag_file(ui.ctx(), &path);
        }
        if amber {
            let (fill, line) = if dark { (Color32::from_rgb(0x3a, 0x32, 0x20), Color32::from_rgb(0x6a, 0x5a, 0x30)) } else { (Color32::from_rgb(0xff, 0xf6, 0xdc), Color32::from_rgb(0xe0, 0xb2, 0x4a)) };
            ui.painter().rect(r, 8.5, fill, egui::Stroke::new(1.0_f32, line), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 8.5, t.hover);
        }
        crate::chrome::paint_icon(ui, egui::pos2(r.min.x + 11.5, r.center().y), 13.0, icon, if amber && cloud.is_none() { color } else { tint });
        ui.painter().galley(egui::pos2(r.min.x + 21.0, r.center().y - g.size().y / 2.0), g, color);
        let resp = resp.on_hover_text(tip);
        if resp.clicked() {
            if changed {
                self.disk_prompt = Some(uid);
            } else {
                reveal_path(path.parent().unwrap_or(&path));
            }
        }
        // In a synced folder, also the path as the provider writes it.
        let synced = cloud.and_then(|p| {
            let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            let shown = real.to_string_lossy().into_owned();
            let rel = cardmirror_core::cloud::relative_path(shown.strip_prefix(r"\\?\").unwrap_or(&shown), self.cloud_env())?;
            Some((if p == Provider::Other { "synced-folder file path".to_string() } else { format!("{} file path", p.label()) }, rel))
        });
        let mut copied = None;
        crate::chrome::context_menu(&resp, |ui| {
            if crate::chrome::menu_item(ui, "Copy file path", "", true).clicked() {
                ui.ctx().copy_text(path.display().to_string());
                copied = Some("file path".to_string());
                ui.close();
            }
            if crate::chrome::menu_item(ui, "Show in folder", "", true).clicked() {
                reveal_path(path.parent().unwrap_or(&path));
                ui.close();
            }
            if let Some((name, rel)) = &synced {
                if crate::chrome::menu_item(ui, &format!("Copy {name}"), "", true).clicked() {
                    ui.ctx().copy_text(rel.clone());
                    copied = Some(name.clone());
                    ui.close();
                }
            }
        });
        if let Some(what) = copied {
            let ctx = ui.ctx().clone();
            self.say(format!("Copied {what}"), &ctx);
        }
    }

    /// The ported desktop settings that act everywhere: each editor's
    /// options, interface color overrides, screen reader support.
    fn apply_prefs(&mut self, ctx: &egui::Context) {
        let pr = &self.settings.prefs;
        crate::chrome::set_colors(ctx, &pr.app_theme, &pr.color_overrides);
        let look = (!pr.system_title_bar).then(|| crate::chrome::title_bar(self.settings.display.dark, self.settings.display.theme == "system"));
        crate::os::title_bar(look.as_ref());
        crate::chrome::set_classic_icons(pr.icon_set == "classic");
        crate::chrome::set_color_vision(self.settings.display.color_vision);
        let reduce = match pr.reduce_motion.as_str() {
            "on" => true,
            "off" => false,
            _ => crate::chrome::os_reduce_motion(),
        };
        crate::editor::sections::set_pickup_chord(ctx, &pr.pickup_chord);
        let opts = crate::editor::EditorOpts {
            steady_caret: pr.steady_caret,
            drag_whole_words: pr.drag_whole_words,
            drag_rearrange: pr.drag_rearrange,
            reader_motion: !reduce && !pr.reader_reduce_motion,
            enter_after: pr.enter_after.clone(),
            enter_analytic: pr.enter_analytic,
            paste_cursor_tag: pr.paste_cursor == "tag",
            cite_preview: pr.cite_preview,
            find_order: pr.find_order.clone(),
            smart_paste: pr.smart_paste,
            insert_after_section: pr.insert_after_section,
        };
        for t in self.tabs.iter_mut().chain(self.others.iter_mut().flat_map(|w| w.tabs.iter_mut())) {
            t.editor.opts = opts.clone();
        }
        self.settings.reading.timer_compact = self.settings.prefs.timer_compact;
        // `pinAutoEnabled`: recent files and pins kept warm (checked once a minute).
        let now = ctx.input(|i| i.time);
        if now - self.warm_at > 60.0 || self.warm_at == 0.0 {
            self.warm_at = now.max(0.001);
            let mut files: Vec<PathBuf> = self.settings.file_search_pins.iter().map(PathBuf::from).collect();
            if self.settings.prefs.pin_auto {
                files.extend(self.settings.recent.iter().cloned());
            }
            crate::palette::warm::keep(files);
        }
                crate::pairing::POLL_SECS.store(self.settings.prefs.poll_secs as u64, std::sync::atomic::Ordering::Relaxed);
        // `autoMarkSpeechSlotDoc`: with no speech doc, the first document opened
        // or made in the speech doc side's slot becomes it (moving one there doesn't).
        let fresh: Vec<u64> = self.tabs.iter().map(|t| t.uid).filter(|u| !self.seen_tabs.contains(u)).collect();
        if self.settings.prefs.auto_mark_speech && self.settings.workspace && self.speech.is_none() {
            let side = if self.settings.arrange_speech_left { 0 } else { 2 };
            if let Some(u) = fresh.iter().find(|u| self.slot_of.get(u) == Some(&side)) {
                self.speech = Some(*u);
            }
        }
        // Remembered once placed (a new tab's slot is set the frame it opens).
        for u in fresh {
            if self.slot_of.contains_key(&u) || !self.settings.workspace {
                self.seen_tabs.insert(u);
            }
        }
        if pr.screen_reader {
            ctx.enable_accesskit();
        }
    }

    /// Menu bar clicks since the last frame.
    #[cfg(target_os = "macos")]
    fn menu_actions(&mut self, ctx: &egui::Context) {
        use crate::menu::MenuAction;
        let Some(bar) = &self.menu_bar else { return };
        for act in bar.take() {
            match act {
                MenuAction::Command(id) => self.exec(id, ctx),
                MenuAction::Url(u) => ctx.open_url(egui::OpenUrl::new_tab(u)),
                MenuAction::OpenRecent(p) => self.open_picked(&p),
                MenuAction::Edit(ev) => ctx.input_mut(|i| i.events.push(ev)),
                MenuAction::Quit => self.request_quit(ctx),
                MenuAction::CheckForUpdates => self.updater.check(true, ctx),
                MenuAction::CrashDumps => {
                    if let Some(d) = crate::persist::recovery_dir() {
                        let _ = std::fs::create_dir_all(&d);
                        reveal_path(&d);
                    }
                }
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut refont = false;
        let max_h = ctx.screen_rect().height() - 60.0;
        // Opened from Search Everything: scroll to that section.
        let jump = self.settings_jump.take();
        // Each section's heading reports where it is, so the sidebar can
        // light the one at the top of the view.
        let seen: std::cell::RefCell<Vec<(&'static str, f32)>> = Default::default();
        let head = |ui: &mut egui::Ui, name: &'static str| {
            if let Some(r) = crate::chrome::setting_head(ui, name) {
                seen.borrow_mut().push((name, r.rect.top()));
                if jump == Some(name) {
                    r.scroll_to_me(Some(egui::Align::TOP));
                }
            }
        };
        let picked: Option<&'static str> = None;
        let mut view_top = 0.0;
        let mut close_now = false;
        let size = egui::vec2((ctx.screen_rect().width() - 80.0).clamp(480.0, 1100.0), max_h.clamp(300.0, 800.0));
        let tk = crate::chrome::tokens(ctx);
        // The desktop's Settings dialog: a title row with a search box, a row
        // of category tabs, then the sections that belong to the open tab.
        if let Some(j) = jump {
            self.settings_tab = settings_tab_of(j);
        }
        let tab_cell = std::cell::Cell::new(self.settings_tab.min(SETTINGS_TABS.len() - 1));
        let keyboard_tab = SETTINGS_TABS.iter().position(|t| *t == "Keyboard").unwrap_or(4);
        let open_keys = std::cell::Cell::new(false);
        let mut query = std::mem::take(&mut self.settings_query);
        crate::chrome::set_settings_query(ctx, &query);
        // While searching, every tab's sections are candidates: an indexing
        // pass (drawn nowhere) finds the sections with a matching row, then
        // only those are drawn, each showing only its matching rows.
        let index_pass = std::cell::Cell::new(false);
        let show = |name: &str| {
            let q = crate::chrome::settings_query(ctx);
            if q.is_empty() {
                settings_tab_of(name) == tab_cell.get()
            } else {
                index_pass.get() || name.to_lowercase().contains(&q) || crate::chrome::settings_hits(ctx).contains(name)
            }
        };
        let shown = egui::Modal::new(Id::new("settings-modal")).backdrop_color(egui::Color32::from_black_alpha(90)).frame(egui::Frame::window(&ctx.style()).inner_margin(0).corner_radius(8)).show(ctx, |ui_outer| {
            // A fixed-size box: a wide row inside can't stretch the dialog.
            let (rect, _) = ui_outer.allocate_exact_size(size, egui::Sense::hover());
            let mut child = ui_outer.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::LEFT)));
            child.set_clip_rect(rect.intersect(ui_outer.clip_rect()));
            let ui = &mut child;
            ui.set_max_width(size.x);
            // The desktop's header: title 20 px in, search box and close on the right.
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.set_min_height(29.0);
                ui.add_space(20.0);
                ui.label(crate::chrome::bold("Settings").size(17.6).color(tk.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(20.0);
                    if crate::chrome::quiet_btn(ui, "\u{d7}", 22.0, tk.text_secondary, tk.text).on_hover_text("Close (Esc)").clicked() {
                        close_now = true;
                    }
                    ui.add_space(14.0);
                    let r = ui.add(egui::TextEdit::singleline(&mut query).hint_text("Search settings").desired_width(288.0 - 20.0).margin(egui::Margin::symmetric(10, 6)).font(egui::FontId::proportional(13.6)));
                    if r.changed() {
                        crate::chrome::set_settings_query(ui.ctx(), &query);
                    }
                });
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(16.0);
                for (i, name) in SETTINGS_TABS.iter().enumerate() {
                    let on = tab_cell.get() == i;
                    let font = egui::FontId::proportional(14.4);
                    let col = if on { tk.text } else { tk.text_secondary };
                    let g = ui.painter().layout_no_wrap(name.to_string(), font, col);
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(g.size().x + 26.0, 38.0), egui::Sense::click());
                    if r.hovered() && !on {
                        ui.painter().rect_filled(rect.shrink2(egui::vec2(2.0, 3.0)), 4.0, tk.hover);
                    }
                    ui.painter().galley(rect.center() - g.size() / 2.0, g, col);
                    if on {
                        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(rect.min.x + 8.0, rect.max.y - 2.0), egui::pos2(rect.max.x - 8.0, rect.max.y)), 1.0, tk.accent);
                    }
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        // The desktop's Keyboard tab opens the Keyboard shortcuts screen.
                        if i == keyboard_tab {
                            open_keys.set(true);
                        } else {
                            tab_cell.set(i);
                        }
                    }
                }
            });
            {
                let r = ui.max_rect();
                let y = ui.cursor().min.y;
                ui.painter().hline(r.x_range(), y, egui::Stroke::new(1.0_f32, tk.divider));
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let side_h = size.y - 116.0;
                let body_w = size.x - 40.0 - 14.0;
                egui::ScrollArea::vertical().id_salt("settings-body").auto_shrink([false, false]).max_height(side_h + 16.0).max_width(body_w + 40.0).show(ui, |ui| {
                    view_top = ui.clip_rect().top();
                    egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 20, top: 0, bottom: 24 }).show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        ui.set_width(body_w);
                        ui.set_max_width(body_w);
            let mut body = |ui: &mut egui::Ui| {
                if tab_cell.get() == keyboard_tab && crate::chrome::settings_query(ui.ctx()).is_empty() {
                    ui.add_space(32.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new("No settings in this section yet.").italics().color(tk.text_faint)));
                }
                self.settings_page(ui, ctx, &show, &head, &mut refont);
            };
            let searching = !crate::chrome::settings_query(ui.ctx()).is_empty();
            if searching {
                index_pass.set(true);
                crate::chrome::settings_begin_pass(ui.ctx(), true);
                let mut idx = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).sizing_pass().invisible());
                body(&mut idx);
                index_pass.set(false);
            }
            crate::chrome::settings_begin_pass(ui.ctx(), false);
            if searching {
                crate::chrome::settings_results_begin(ui);
                let mut sink = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).invisible());
                body(&mut sink);
                crate::chrome::settings_results_end(ui);
            } else {
                body(ui);
            }
            if searching && crate::chrome::settings_hits(ui.ctx()).is_empty() {
                ui.add_space(24.0);
                ui.label(RichText::new("No settings match your search.").color(tk.text_muted));
            }
                        });
                    });
                });
            });
        });
        if shown.should_close() {
            open = false;
        }
        if close_now || (open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) && ctx.memory(|m| m.focused().is_none())) {
            open = false;
        }
        // The section at the top of the view, for next frame's sidebar.
        if let Some(name) = picked {
            self.settings_jump = Some(name);
            self.settings_section = name;
        } else if let Some(j) = jump {
            self.settings_section = j;
        } else {
            let seen = seen.into_inner();
            if let Some((name, _)) = seen.iter().rev().find(|(_, y)| *y <= view_top + 60.0).or(seen.first()) {
                self.settings_section = name;
            }
        }
        self.settings_tab = tab_cell.get();
        if open_keys.get() {
            self.shortcuts_open = true;
        }
        self.settings_query = query;
        self.show_settings = open;
        if refont {
            self.settings_replaced(ctx);
        }
    }

    /// The fonts chosen in Settings, when they may have changed.
    fn settings_replaced(&mut self, ctx: &egui::Context) {
        let loaded = fonts::load(self.settings.display.font.as_deref(), self.settings.prefs.ui_font.as_deref());
        ctx.set_fonts(loaded.defs);
        self.font_family = loaded.family;
    }

    /// Selected text dragged and let go: moved within its document, or moved /
    /// copied (Ctrl/Cmd) into whichever pane is under the pointer.
    fn handle_text_drops(&mut self, ctx: &egui::Context) {
        let Some(src) = self.tabs.iter().position(|t| t.editor.drop_out.is_some()) else { return };
        let Some(drop) = self.tabs[src].editor.drop_out.take() else { return };
        let pass = ctx.cumulative_pass_nr();
        let Some(dst) = self.tabs.iter().position(|t| t.editor.drawn.is_some_and(|(r, p)| p == pass && r.contains(drop.pointer))) else { return };
        let display = self.settings.display.clone();
        let at = self.tabs[dst].editor.pos_at_screen(drop.pointer, &display);
        if dst == src {
            let range = (!drop.copy).then(|| (self.tabs[src].editor.sel.from(), self.tabs[src].editor.sel.to()));
            self.tabs[src].editor.drop_text(at, &drop.clip, range);
        } else {
            if self.tabs[dst].editor.locked() {
                self.say("That document can't be edited right now", ctx);
                return;
            }
            self.tabs[dst].editor.drop_text(at, &drop.clip, None);
            if !drop.copy {
                self.tabs[src].editor.remove_dragged();
            }
        }
    }

    /// A file that was saved from a co-editing session: rejoin it (the usual
    /// way out, also on Esc) or leave the session and keep the file as a copy.
    fn rejoin_offer_dialog(&mut self, ctx: &egui::Context) {
        let Some((uid, rec)) = self.rejoin_offer.clone() else { return };
        let detail = "It was saved from a live session. Editing it outside the session would split it into two diverging copies with the same name.";
        let cards = [("Rejoin session", "Reconnect: this document becomes the live session copy."), ("Leave session", "Forget the session here and keep this file as an independent copy.")];
        let choice = crate::chrome::ask(ctx, "rejoin", "This document has a co-editing session", detail, &cards, "Rejoin session").map(|c| c != Some(1));
        match choice {
            Some(true) => {
                self.rejoin_offer = None;
                self.rejoin_saved(&rec, ctx);
                // The session copy replaces the tab just opened from disk.
                if let Some(i) = self.tabs.iter().position(|t| t.uid == uid) {
                    if self.tabs.get(self.active).is_some_and(|a| a.collab.is_some()) && i < self.tabs.len() - 1 {
                        self.close_tab(i);
                        self.active = self.tabs.len() - 1;
                    }
                }
            }
            Some(false) => {
                crate::sessions::delete(&rec.room);
                self.rejoin_offer = None;
                self.say("Left the session. This copy is now independent.", ctx);
            }
            None => {}
        }
    }

    fn close_dialog(&mut self, ctx: &egui::Context) {
        let Some(req) = self.confirm_close else { return };
        if let CloseRequest::Session(i) = req {
            let (host, spectator) = self.tabs[i].collab.as_ref().map_or((false, false), |h| (h.host, h.spectator));
            let leave = if spectator { ("Stop watching", "Leave the session and close.") } else if host { ("End for everyone", "Close the session for all of you.") } else { ("Leave session", "Leave it for good, then close.") };
            let keep = ("Keep session", "Rejoin later from Collaborate, Join or rejoin a session… Offline edits sync when you do.");
            let choice = crate::chrome::ask(ctx, "close-session", "Keep the session?", "", &[keep, leave], "Cancel").map(|c| c.unwrap_or(2));
            match choice {
                Some(0) => {
                    // The session copy is saved for rejoining: no save prompt.
                    if let Some(h) = self.tabs[i].collab.take() {
                        let _ = h.tx.send(crate::collab::ToWorker::Leave { end_room: false, keep: true });
                    }
                    self.confirm_close = None;
                    self.close_tab(i);
                }
                Some(1) => {
                    self.leave_session(i, host);
                    self.confirm_close = if self.tabs[i].editor.dirty { Some(CloseRequest::Tab(i)) } else { None };
                    if self.confirm_close.is_none() {
                        self.close_tab(i);
                    }
                }
                Some(_) => self.confirm_close = None,
                None => {}
            }
            return;
        }
        let names: Vec<String> = match req {
            CloseRequest::Tab(i) => vec![self.tabs[i].title.clone()],
            CloseRequest::Window => self.tabs.iter().filter(|t| self.holds_up_close(t)).map(|t| t.title.clone()).collect(),
            CloseRequest::Session(_) => Vec::new(),
        };
        let docs: Vec<usize> = match req {
            CloseRequest::Tab(i) => vec![i],
            _ => (0..self.tabs.len()).filter(|&i| self.holds_up_close(&self.tabs[i])).collect(),
        };
        let question = match &names[..] {
            [one] => format!("\"{one}\" has unsaved changes. Save before closing?"),
            _ => format!("{} documents have unsaved changes. Save before closing?", names.len()),
        };
        let one = names.len() == 1;
        // A document that was never saved has no file to write to.
        let filed = !one || docs.iter().any(|&i| self.tabs[i].path.is_some());
        // Its file was moved, renamed or deleted: Save would have nowhere to go.
        let lost = one && docs.iter().any(|&i| self.tabs[i].path.as_ref().is_some_and(|p| !p.exists()));
        let mut cards = Vec::new();
        if lost {
            cards.push((1, "Bind new filepath\u{2026}", "Pick where this file lives now, then save and close."));
        } else if filed {
            cards.push((0, "Save", if one { "Write to the existing file, then close." } else { "Write each to its file, then close." }));
        }
        if one && !lost {
            cards.push((1, "Save As…", "Pick a location, then close."));
        }
        cards.push((2, "Don't save", "Discard changes and close."));
        let shown: Vec<(&str, &str)> = cards.iter().map(|c| (c.1, c.2)).collect();
        let list = if lost {
            "Its saved location can't be found \u{2014} it may have been moved, renamed, or deleted. Bind it to a new file to save your changes.".to_string()
        } else if one {
            String::new()
        } else {
            names.join(", ")
        };
        let Some(pick) = crate::chrome::ask(ctx, "close", &question, &list, &shown, "Cancel") else { return };
        match pick.map(|i| cards[i].0) {
            None => {
                self.confirm_close = None;
                self.cancel_quit();
                self.tabs[self.active].editor.request_focus = true;
            }
            Some(p) => {
                // A save that didn't happen leaves the question open.
                if p == 2 || docs.into_iter().all(|i| self.save(i, p == 1, ctx)) {
                    match req {
                        CloseRequest::Tab(i) => self.close_tab(i),
                        _ => self.window_answered(ctx),
                    }
                    self.confirm_close = None;
                }
            }
        }
    }

    /// This window's unsaved work is saved or given up: it closes, unless the
    /// whole app is quitting and other windows still have to be asked.
    fn window_answered(&mut self, ctx: &egui::Context) {
        self.allow_close = true;
        if self.quitting {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        } else {
            self.close_this_window(ctx);
        }
    }
}

impl eframe::App for App {

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        crate::os::fix_input(raw);
        self.testdrive.feed(ctx, raw);
        if let Some((verb, what)) = self.testdrive.ask.take() {
            match (verb.as_str(), what.split_once(' ')) {
                ("set", Some(("theme", v))) => self.settings.display.theme = v.to_string(),
                ("set", Some(("roots", v))) => self.settings.file_search.roots = v.split(';').map(str::to_string).collect(),
                // People and messages to draw the Send and Receive pills with.
                ("set", Some(("sharing", _))) => {
                    use crate::pairing::{Contact, InboxItem};
                    self.settings.pairing_enabled = true;
                    self.settings.show_dropzone = true;
                    let c = |n: &str, c: &str| Contact { name: n.into(), code: c.into(), starred: false, hidden: false };
                    self.settings.contacts = vec![c("Alex Chen", "CMPAIR1-AAAA"), c("Sam Rivera", "CMPAIR1-BBBB"), c("Coach", "CMPAIR1-CCCC")];
                    self.settings.groups = vec![cardmirror_core::sharing::Group { id: "g1".into(), label: "Policy team".into(), member_codes: vec!["CMPAIR1-AAAA".into(), "CMPAIR1-BBBB".into()] }];
                    let now = crate::reading::now_ms() as u64;
                    let it = |id: &str, kind: &str, label: &str, v: serde_json::Value, from: usize, ago: u64, read: bool| InboxItem { id: id.into(), item_type: kind.into(), label: label.into(), slice_json: v, sender_code: self.settings.contacts[from].code.clone(), received_at: now - ago * 60_000, read, ..Default::default() };
                    self.sharing.inbox = vec![
                        it("a", "card", "Capitalism causes extinction", serde_json::json!({"content": []}), 0, 2, false),
                        it("b", "room-invite", "1AC", serde_json::json!({"shareCode": "cmshare1.x.y", "title": "1AC vs Lexington.docx"}), 1, 60, true),
                        it("c", "timer-invite", "t", serde_json::json!({"code": "cmshare1.x.y", "guestPass": null, "from": "Sam"}), 1, 120, true),
                    ];
                }
                ("set", Some(("exclude", v))) => self.settings.file_search.exclusions = v.split(';').map(str::to_string).collect(),
                // Put a document (`{"content": […], "sel": [para, offset, para, offset]}`)
                // in the tab, and add what became of it to a file.
                ("set", Some(("doc", path))) => {
                    if let Some(v) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
                        let e = &mut self.tabs[self.active].editor;
                        let at = |i: usize| v["sel"][i].as_u64().unwrap_or(0) as usize;
                        e.start_over(cardmirror_core::native::paras_from_slice_json(&v), (at(0), at(1)), (at(2), at(3)));
                    }
                }
                ("set", Some(("dump", path))) => {
                    use std::io::Write;
                    let e = &self.tabs[self.active].editor;
                    let (s, h) = (e.sel.anchor, e.sel.head);
                    let out = serde_json::json!({ "content": cardmirror_core::native::doc_json(&e.doc)["content"], "sel": [s.para, s.offset, h.para, h.offset] });
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        let _ = writeln!(f, "{out}");
                    }
                }
                // Quit from the menu, then from the Dock.
                ("set", Some(("update", v))) => match v {
                    "check" => self.updater.check(true, ctx),
                    "download" => self.updater.download(ctx),
                    _ => self.updater.restart_now(),
                },
                // Windows that need something from outside before they open.
                // Any preference by its name here, its value as JSON.
                ("set", Some(("pref", v))) => {
                    if let (Some((k, v)), Ok(mut all)) = (v.split_once(' '), serde_json::to_value(&self.settings.prefs)) {
                        all[k] = serde_json::from_str(v).unwrap_or_else(|_| v.into());
                        match serde_json::from_value(all) {
                            Ok(p) => self.settings.prefs = p,
                            Err(e) => println!("pref {k}: {e}"),
                        }
                    }
                }
                ("set", Some(("show", v))) => match v {
                    "cut" => self.cut_panel = Some((String::new(), String::new())),
                    "join" => self.collab_join = Some(String::new()),
                    "full" => self.watch_offer = Some((0, String::new())),
                    "clod" => self.open_clod_customize(),
                    "alt" | "alt-keep" => {
                        let (uid, at, text) = (self.tabs[self.active].uid, self.tabs[self.active].editor.sel.head, "A chart of GDP by year".to_string());
                        if v == "alt" { self.ai.image.edit = Some((uid, at, text)) } else { self.ai.image.choose = Some((uid, at, text)) }
                    }
                    "whatsnew" => self.whats_new.show_sample("### Added\n\n- **The Inbox has filters.** Pick a sender, a date or a tag, and the list shows only those messages. See [the manual](https://github.com/BlueCheeseburger/cardmirror) for more.\n- **Tick several messages** to archive them at once with `Ctrl+E`.\n\n### Fixed\n\n- **The page jumped.** It stays where you left it now."),
                    // The system's own drag, with no button held: it ends at once.
                    "dragout" => {
                        let went = self.tabs[self.active].path.as_deref().is_some_and(|p| crate::os::start_drag(ctx, p));
                        println!("dragging out: {went}");
                    }
                    "tips" => self.tips_offer_later = false,
                    // "downfile:<what>": see `downfile_script`.
                    p if p.starts_with("downfile:") => self.downfile_script(&p[9..]),
                    // "partner:<para>": Alex joins with their caret there; "follow": the view follows them.
                    p if p.starts_with("partner:") => {
                        let at = Some(cardmirror_core::Pos { para: p[8..].parse().unwrap_or(0), offset: 3 });
                        let t = &mut self.tabs[self.active];
                        let (mut h, tx) = crate::collab::pretend();
                        h.sent = t.editor.changes;
                        let _ = tx.send(crate::collab::FromWorker::Peers(vec![
                            crate::collab::Peer { peer: "7".into(), name: "Alex".into(), hue: 120, away: false, anchor: at, head: at },
                            crate::collab::Peer { peer: "8".into(), name: "Kai".into(), hue: 20, away: true, anchor: None, head: None },
                        ]));
                        std::mem::forget(tx);
                        t.collab = Some(h);
                    }
                    "follow" => self.tabs[self.active].editor.follow = Some(("7".into(), "Alex".into())),
                    "lost" => self.lost_recent = Some("/nowhere/2AC Case.docx".into()),
                    "toast" => self.action_toast(self.win_id, "Moved \u{201c}Impact\u{201d} here from 1AC Warming, 2NC Politics.".into(), "Go back", notices::Act::Window(0, "1AC Warming".into())),
                    "notices" => {
                        self.notice(notices::Level::Info, "Reformat All Cites finished", "12 cites reformatted \u{b7} 2 already right.", "a", None);
                        self.notice(notices::Level::Warning, "Shared session", "You have been disconnected for about 5 minutes with 3 edits waiting to send. Edits are saved locally and keep retrying.", "b", None);
                        self.notice(notices::Level::Warning, "Shared session", "You have been disconnected for about 6 minutes with 3 edits waiting to send. Edits are saved locally and keep retrying.", "b", None);
                        let uid = self.tabs[self.active].uid;
                        self.notice(notices::Level::Error, "Autosave problem", "Autosave failed for \u{201c}Impact\u{201d}, so it's off for this document: it no longer exists at its saved location. Use Save As to pick a new one.", "autosave", Some(("Save As\u{2026}", notices::Act::SaveAs(uid))));
                    }
                    "crossex" => self.panels.confirm_trim = Some(412_000),
                    "macro" => {
                        let mut e = Editor::new(Doc::new(vec![cardmirror_core::model::Para::text_para(cardmirror_core::model::Kind::Normal, "Extend our evidence")]), egui::Id::new("macro-editor"));
                        e.request_focus = true;
                        self.macro_editor = Some(("m".into(), e));
                    }
                    v if v.starts_with("clean") => self.clean.show_sample(v),
                    v if v.starts_with("voice") => self.voice.show_sample(v),
                    v if v.starts_with("update") => self.updater.show_sample(v),
                    v => self.plugin_installer.show_sample(v),
                },
                ("set", Some(("quit-menu", _))) => self.request_quit(ctx),
                #[cfg(target_os = "macos")]
                ("set", Some(("quit", _))) => {
                    if let Some(m) = objc2::MainThreadMarker::new() {
                        let app = objc2_app_kit::NSApplication::sharedApplication(m);
                        // From the run loop, as the menu does; not mid-frame.
                        let () = unsafe { objc2::msg_send![&*app, performSelector: objc2::sel!(terminate:), withObject: std::ptr::null::<objc2::runtime::AnyObject>(), afterDelay: 0.05f64] };
                    }
                }
                ("set", Some(("bench", _))) => self.start_benchmark(ctx),
                ("set", Some(("panes", v))) => self.settings.workspace = v == "on",
                ("set", Some(("dropzone", v))) => self.settings.show_dropzone = v == "on",
                ("set", Some(("font", v))) => {
                    self.settings.display.font = Some(v.to_string());
                    let loaded = fonts::load(Some(v), self.settings.prefs.ui_font.as_deref());
                    ctx.set_fonts(loaded.defs);
                    self.font_family = loaded.family;
                }
                // Scroll the paragraph that starts with this text to the top.
                ("set", Some(("switching", v))) => self.show_switching(v),
                ("set", Some(("jump", v))) => {
                    let e = &mut self.tabs[self.active].editor;
                    if let Some(p) = e.doc.paras.iter().position(|p| p.text().trim_start().starts_with(v)) {
                        e.scroll_to_para = Some(p);
                    }
                }
                _ => self.exec(&what, ctx),
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let frame_start = std::time::Instant::now();
        self.keep_carried(frame);
        self.apply_prefs(ctx);
        #[cfg(target_os = "macos")]
        self.menu_actions(ctx);
        {
            // Settings saved before Chrome Scale existed load it as 0.
            if self.settings.chrome_scale_pct == 0 {
                self.settings.chrome_scale_pct = 100;
            }
            let z = self.settings.chrome_scale_pct.clamp(50, 300) as f32 / 100.0;
            if (ctx.zoom_factor() - z).abs() > 0.001 {
                ctx.set_zoom_factor(z);
            }
        }
        if self.dialog_win != self.win_id && !self.others.iter().any(|w| w.id == self.dialog_win) {
            self.dialog_win = self.win_id;
        }
        let dialogs = self.dialog_win;
        self.main_win = self.win_id;
        self.global_tick(ctx);
        if !self.downfile_here || self.downfiles.is_empty() {
            self.window_pass(ctx, dialogs);
        }
        if std::mem::take(&mut self.close_win) && !self.others.is_empty() {
            // The main window closes but others stay: it shows the next one.
            let mut w = self.others.remove(0);
            self.swap_win(&mut w);
            self.discard_window(w);
            self.main_win = self.win_id;
        }
        self.other_windows(ctx, dialogs);
        self.downfile_windows(ctx);
        self.switching_step(ctx);
        self.quit_step(ctx);
        if let Some(b) = &mut self.bench {
            b.worked(frame_start.elapsed().as_secs_f32() * 1000.0);
        }
        if std::env::var_os("CARDMIRROR_FRAME_TIMES").is_some() {
            // What asked for this frame (to track down idle redraws).
            let causes: Vec<String> = ctx.repaint_causes().iter().map(|c| c.to_string()).collect();
            eprintln!("frame {:?} causes {:?}", frame_start.elapsed(), causes);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.settings);
        if let Some(v) = &self.whats_new.seen {
            storage.set_string(crate::whatsnew::SEEN_KEY, v.clone());
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::launch::release();
        self.flows.finish_edits();
        self.home_on_exit();
        self.round_on_exit();
        self.external.close();
        // A child process outlives the app unless it is stopped.
        crate::citemodel::unload();
        self.flows.store();
        // A clean exit (unsaved changes were confirmed away) leaves no recovery
        // copies. If the system ended the app before anyone was asked, they stay.
        let answered = self.quit_ok || self.allow_close;
        for t in self.all_tabs().filter(|t| answered || !t.editor.dirty || t.collab.is_some()) {
            crate::persist::clear_recovery(t.uid);
        }
        self.updater.on_exit();
        self.switching_on_exit();
    }
}

/// The ring around a partner's dot in the status bar.
fn p_ring(ui: &egui::Ui, at: egui::Pos2, col: Color32, radius: f32) {
    ui.painter().circle_stroke(at, radius, egui::Stroke::new(1.5_f32, col));
}

/// A spreadsheet opens as the flow; anything else as a document.
fn is_flow_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
}

impl App {
    fn frame_inner(&mut self, ctx: &egui::Context, dialogs: bool) {
        // Files dropped onto the window.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        // Pictures go into the document, where they were let go; documents open in a tab.
        let (pictures, docs): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| cardmirror_core::Image::content_type_for(&p.to_string_lossy()).is_some());
        // Files opened from Finder or Explorer while the app runs.
        let (opened, forward) = crate::launch::take();
        if forward {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        for p in docs.into_iter().chain(opened) {
            if is_flow_file(&p) {
                self.open_flow_path(&p);
            } else {
                self.open_picked(&p);
            }
        }
        if !pictures.is_empty() {
            self.drop_pictures(&pictures, ctx);
        }
        // Co-edited tabs don't hold up quitting: their sessions stay saved.
        if !self.quit_ok && ctx.input(|i| i.viewport().close_requested()) {
            if !self.allow_close && self.tabs.iter().any(|t| self.holds_up_close(t)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm_close = Some(CloseRequest::Window);
            } else if self.others.is_empty() && self.downfile_unsaved() {
                // The last window: the app goes, and its Downfile windows with it.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.request_quit(ctx);
            } else if !self.others.is_empty() {
                // Other windows stay open: only this one goes.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_win = true;
            }
        }

        // Compare documents owns the window while it shows a comparison.
        if dialogs && self.compare.takeover() {
            self.background_saves(ctx);
            let font = self.settings.export_font.clone();
            self.compare.show_takeover(ctx, &font, APP_VERSION);
            self.compare.error_window(ctx);
            self.close_dialog(ctx);
            return;
        }
        if dialogs {
            self.learn.take_keys(ctx);
        }
        self.shortcuts(ctx);
        if self.settings.workspace {
            self.sync_slots();
        }
        self.background_saves(ctx);
        let brackets = match self.settings.warning_delim.as_str() {
            "[[" => ("[[", "]]"),
            "<" => ("<", ">"),
            "<<" => ("<<", ">>"),
            "{" => ("{", "}"),
            "{{" => ("{{", "}}"),
            _ => ("[", "]"),
        };
        let (pause, resume) = if self.settings.warning_delim == "custom" {
            (self.settings.warning_pause.clone(), self.settings.warning_resume.clone())
        } else {
            let (open, close) = brackets;
            (format!("{open}PARAGRAPH INTEGRITY PAUSES{close}"), format!("{open}PARAGRAPH INTEGRITY RESUMES{close}"))
        };
        // Custom markers stay full size too, like the built-in ones.
        let mut shrink_rules = self.settings.shrink_rules.clone();
        if self.settings.warning_delim == "custom" {
            shrink_rules.extend([&pause, &resume].into_iter().filter(|m| !m.is_empty()).map(|m| (m.clone(), false)));
        }
        // Read times and the timer: the marker label, each document's default
        // speed, and the pace bar on the document you're looking at.
        let now = crate::reading::now_ms();
        self.shared_timer_tick(now, ctx);
        let marker = self.settings.reading.timer.marker_elapsed(now);
        let target = self.active;
        for (k, t) in self.tabs.iter_mut().enumerate() {
            let path = t.path.as_ref().map(|p| p.to_string_lossy());
            if !t.editor.lay_initialized {
                let chosen = path.as_ref().and_then(|p| self.settings.lay_paths.get(&**p)).copied();
                t.editor.lay = chosen.unwrap_or(self.settings.reading.default_lay) && self.settings.reading.has_lay();
                t.editor.lay_initialized = true;
                t.lay_noted = t.editor.lay;
            } else if let Some(p) = path.filter(|_| t.lay_noted != t.editor.lay) {
                // Switched by hand: remembered for the file.
                self.settings.lay_paths.insert(p.into_owned(), t.editor.lay);
                t.lay_noted = t.editor.lay;
            }
            t.editor.marker_label = marker.clone();
            t.editor.pace = if k == target { self.settings.reading.pace_for(&t.editor, now) } else { None };
        }
        // Auto-Scroll stops when the clock is paused (with the link on) or
        // when another pane or tab takes focus.
        let running = self.settings.reading.timer.running;
        if let Some(k) = self.auto_scroll_tab {
            let paused = self.timer_was_running && !running && self.settings.reading.auto_scroll_with_timer;
            if k != self.active || paused || k >= self.tabs.len() {
                if let Some(t) = self.tabs.get_mut(k) {
                    t.editor.stop_auto_scroll();
                }
                self.auto_scroll_tab = None;
            } else if self.tabs[k].editor.auto_scroll.is_none() {
                self.auto_scroll_tab = None;
            }
        }
        self.timer_was_running = running;
        let mut msg = None;
        for t in &mut self.tabs {
            t.editor.paragraph_integrity = !self.settings.integrity_off;
            t.editor.highlight_pen = (!self.settings.colors.no_highlight).then(|| self.settings.display.highlight.clone());
            t.editor.shading_pen = self.settings.colors.shading.clone();
            t.editor.cite_nearest_only = self.settings.colors.cite_nearest_only;
            t.editor.gap_bridge = !self.settings.gap_bridge_off;
            t.editor.f9_clears = !self.settings.f9_keeps_formatting;
            t.editor.underlined_only = self.settings.highlight_underlined_only;
            if t.editor.acronyms != self.settings.acronym_patterns {
                t.editor.acronyms = self.settings.acronym_patterns.clone();
            }
            t.editor.gap_class = if self.settings.gap_whitespace_only { cardmirror_core::cleanup::GapClass::Whitespace } else { cardmirror_core::cleanup::GapClass::Both };
            t.editor.undertag_quotes = self.settings.undertag_quotes;
            t.editor.spell_skip_names = !self.settings.spell_check_names;
            t.editor.spell = if self.settings.spellcheck { self.speller.clone() } else { None };
            for w in t.editor.spell_added.drain(..) {
                if !self.settings.user_dictionary.contains(&w) {
                    self.settings.user_dictionary.push(w);
                }
            }
            t.editor.use_pilcrows = !self.settings.no_pilcrows;
            t.editor.heading_mode = self.settings.heading_mode;
            t.editor.warning_pause.clone_from(&pause);
            t.editor.warning_resume.clone_from(&resume);
            t.editor.autocorrect = self.settings.autocorrect.clone();
            if t.editor.shrink_rules != shrink_rules {
                t.editor.shrink_rules = shrink_rules.clone();
            }
            if let Some(m) = t.editor.last_message.take() {
                msg = Some(m);
            }
        }
        if let Some(m) = msg {
            self.say(m, ctx);
        }
        self.bench_tick(ctx);
        self.round_frame(ctx);
        self.collab_sync(ctx);
        let title = windows::window_title(self.win_name.as_deref(), &self.tabs[self.active].label());
        // Only on a change: every viewport command asks for another frame, so
        // sending the title each frame kept the app redrawing nonstop at idle.
        let key = egui::Id::new(("sent-title", ctx.viewport_id()));
        if ctx.data(|d| d.get_temp::<String>(key)).as_deref() != Some(title.as_str()) {
            ctx.data_mut(|d| d.insert_temp(key, title.clone()));
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        let home = self.home_open;
        let mut name_it = false;
        let mut clear_name = false;
        let mut save_layout = false;
        let named = self.win_name.is_some();
        if !home {
        let tk = crate::chrome::tokens(ctx);
        egui::TopBottomPanel::top("ribbon").frame(egui::Frame::new().fill(tk.surface).inner_margin(egui::Margin { left: 8, right: 8, top: 7, bottom: 8 })).show_separator_line(false).show(ctx, |ui| {
            // 64 px in all, with the rule along the bottom inside them.
            let r = ui.max_rect();
            let base = ui.clip_rect();
            crate::chrome::paint_wash(ui, r + egui::Margin { left: 8, right: 8, top: 7, bottom: 8 }, true);
            ui.painter().hline(base.x_range(), r.max.y.min(base.max.y) + 7.5, egui::Stroke::new(1.0_f32, tk.border_soft));
            // Right-click the ribbon's background to name this window.
            let scope = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
                self.ribbon(ui, ctx);
            });
            crate::chrome::context_menu(&scope.response, |ui| {
                // The desktop has no menu bar; its File and Collaborate items
                // live on the ribbon's right-click menu here.
                ui.menu_button("File", |ui| self.file_menu_items(ui, ctx));
                ui.menu_button("Collaborate", |ui| self.collab_menu_items(ui, ctx));
                ui.separator();
                if ui.button(if named { "Rename Window…" } else { "Name This Window…" }).clicked() {
                    name_it = true;
                    ui.close();
                }
                if named && ui.button("Clear Window Name").clicked() {
                    clear_name = true;
                    ui.close();
                }
                if ui.button("Save Current Layout").on_hover_text("Keep every open window and its documents on the Home screen, under Last workspace").clicked() {
                    save_layout = true;
                    ui.close();
                }
            });
        });
        }
        if name_it {
            self.name_prompt = Some(windows::NamePrompt { win: self.win_id, text: self.win_name.clone().unwrap_or_default(), focus: true });
        }
        if clear_name {
            self.win_name = None;
        }
        if save_layout {
            self.save_current_layout(ctx);
        }
        if dialogs {
            self.flow_answers(ctx);
            self.voice_tick(ctx);
            self.sync_plugins();
            self.plugin_timer_tick(ctx);
            self.external_dialogs(ctx);
            for act in self.learn.ui(ctx) {
                match act {
                    crate::learn::LearnAction::Say(m) => self.say(m, ctx),
                    crate::learn::LearnAction::ShowInContext { path, anchor } => self.show_in_context(&path, &anchor, ctx),
                    crate::learn::LearnAction::Stamp { path, doc_id } => self.stamp_doc_id(&path, &doc_id),
                }
            }
        }
        // Live views follow their source sections.
        self.tabs[self.active].editor.sync_live_views();
        // Linked copies: badge the ones whose source changed (advisory).
        if !self.tabs[self.active].editor.doc.zones.is_empty() && !self.tabs[self.active].editor.read_mode {
            let now = std::time::Instant::now();
            let ch = self.tabs[self.active].editor.changes;
            if (self.zone_check.0, self.zone_check.1) != (self.active, ch) {
                self.zone_check.0 = self.active;
                self.zone_check.1 = ch;
                self.zone_check.2 = Some(now + std::time::Duration::from_millis(500));
                self.zone_check.3 = now + std::time::Duration::from_secs(600);
            }
            let idle = now >= self.zone_check.3;
            if idle || self.zone_check.2.is_some_and(|d| now >= d) {
                self.zone_check.2 = None;
                if idle {
                    self.zone_check.3 = now + std::time::Duration::from_secs(600);
                }
                self.check_zones_scoped(self.active, !idle);
            } else {
                let next = self.zone_check.2.map_or(self.zone_check.3, |d| d.min(self.zone_check.3));
                ctx.request_repaint_after(next.saturating_duration_since(now));
            }
        }
        // This document's flashcards, highlighted (re-resolved when either changes).
        {
            let key = (self.tabs[self.active].editor.changes, self.learn.generation, self.tabs[self.active].editor.doc.doc_id.clone());
            let t = &mut self.tabs[self.active];
            if t.learn_key.as_ref() != Some(&key) {
                t.editor.learn_ranges = self.learn.ranges_for(&t.editor.doc);
                t.editor.note_ranges = self.learn.note_ranges_for(&t.editor.doc);
                t.editor.ai_thread_ranges = self.learn.ai_thread_ranges_for(&t.editor.doc);
                t.learn_key = Some(key);
            }
        }
        let display = self.settings.display.clone();
        if dialogs {
            if let Some(c) = self.dropzone.preview_ui(ctx, &display) {
                crate::clip::publish(ctx, &c, &display);
                self.clipboard = c;
                self.say("Copied.", ctx);
            }
        }
        if !home {
            self.find_bar(ctx, ctx.available_rect().min.y);
        }
        if !home && self.tabs[self.active].editor.repair.is_some() {
            egui::TopBottomPanel::top("repair").show(ctx, |ui| self.repair_bar(ui, ctx));
        }
        self.link_dialog_ui(ctx);
        if dialogs {
            self.timer_popout(ctx);
        }
        crate::reading::speed_card(ctx, &mut self.tabs[self.active].editor);
        if dialogs {
            self.speech_windows(ctx);
            self.shortcuts_window(ctx);
            self.tour_window(ctx);
            self.perf_window(ctx);
            self.picker_window(ctx);
            self.table_window(ctx);
        }
        if dialogs && self.word_count_open {
            let mut open = true;
            crate::reading::word_count_window(ctx, &mut open, &self.tabs[self.active].editor, &self.settings.reading);
            self.word_count_open = open;
        }
        let has_notes = self.tabs[self.active].editor.doc.doc_id.as_deref().is_some_and(|d| !self.learn.store.notes_for_doc(d).is_empty());
        let has_comments = !self.tabs[self.active].editor.doc.threads.is_empty() || self.editing_comment.is_some() || has_notes;
        self.tabs[self.active].editor.show_comments = !self.settings.hide_comments;
        // With panes the status bar runs the full width.
        if !home && self.settings.workspace {
            egui::TopBottomPanel::bottom("status").exact_height(28.8).frame(crate::chrome::strip_frame(ctx, 12, 0)).show(ctx, |ui| {
                crate::chrome::paint_wash(ui, ui.max_rect() + egui::Margin::symmetric(12, 0), false);
                self.status_bar(ui)
            });
        }
        let nav = self.settings.show_outline && (!self.settings.workspace || self.active_slots().iter().any(|s| !self.slot_nav_hidden[*s]));
        if !home && nav {
            egui::SidePanel::left("outline").default_width(300.0).resizable(true).show(ctx, |ui| {
                // Fill the panel, or it shrinks to its longest heading.
                ui.set_min_width(ui.available_width());
                self.outline(ui)
            });
        }
        if dialogs {
            self.recovery_panel(ctx);
        }
        // The status bar and the blue document title sit beside the outline,
        // under the ribbon, as on the desktop (the outline runs full height).
        // The flow and the comments are above the status bar.
        if !home && !self.settings.workspace {
            egui::TopBottomPanel::bottom("status").exact_height(28.8).frame(crate::chrome::strip_frame(ctx, 12, 0)).show(ctx, |ui| {
                crate::chrome::paint_wash(ui, ui.max_rect() + egui::Margin::symmetric(12, 0), false);
                self.status_bar(ui)
            });
        }
        // Expanded, the flow covers the documents and their title bar.
        let covered = !home && self.flow_panel(ctx);
        if !home && !covered {
            self.ai_panels_ui(ctx);
        }
        if !home && !covered && !self.settings.hide_comments && has_comments {
            egui::SidePanel::right("comments").default_width(300.0).resizable(true).show(ctx, |ui| self.comments_panel(ui));
        }
        if !home && !covered && !self.settings.workspace {
            egui::TopBottomPanel::top("tabs").exact_height(26.0).frame(egui::Frame::new()).show_separator_line(false).show(ctx, |ui| {
                let (full, i) = (ui.max_rect(), self.active);
                self.title_bar(ui, full, i, None);
            });
        }
        if let Some(q) = self.tabs[self.active].editor.search_request.take() {
            self.open_palette(ctx);
            self.palette.show_query(&q);
        }
        let page = self.settings.display.palette().page;
        if home {
            self.home_screen(ctx);
        } else if covered {
            // Nothing of the documents shows.
        } else if self.settings.workspace {
            let area = egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| self.workspace_panes(ui, ctx)).response.rect;
            self.pills(ctx, area.with_max_y(area.max.y - 26.0));
        } else {
            let area = egui::CentralPanel::default().frame(egui::Frame::new().fill(page)).show(ctx, |ui| {
                let display = self.settings.display.clone();
                let tab = &mut self.tabs[self.active];
                tab.editor.ui(ui, &display, &mut self.clipboard);
            }).response.rect;
            self.pills(ctx, area);
        }
        if dialogs {
            self.dialog_windows(ctx);
            self.name_prompt_ui(ctx);
            self.lost_recent_ui(ctx);
            if let Some(m) = self.updater.told() {
                self.say(m, ctx);
            }
            self.round_dialog(ctx);
            self.updater.dialog(ctx);
            if std::mem::take(&mut self.updater.show_notes) {
                self.whats_new.show(ctx);
            }
            if let Some(m) = self.whats_new.ui(ctx) {
                self.say(m, ctx);
            }
            self.plugin_install_dialogs(ctx);
        }
        self.flow_dialogs(ctx);
        self.shared_timer_dialogs(ctx);
        self.pill_dialogs(ctx);
        self.view_dialogs(ctx);
        self.rename_pass(ctx);
        self.doc_switcher_ui(ctx);
        self.close_dialog(ctx);
        self.handle_text_drops(ctx);
        self.section_drag_pass(ctx);
        self.doc_drag_pass(ctx);
        if crate::os::print_pass() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let bar = ctx.screen_rect();
        self.notices_ui(ctx, bar.with_min_y(bar.max.y - if home { 0.0 } else { 28.8 }));
        self.rejoin_offer_dialog(ctx);
    }

    /// The app's own dialogs, drawn in the window that has them.
    fn dialog_windows(&mut self, ctx: &egui::Context) {
        if self.show_settings {
            self.settings_window(ctx);
        } else {
            // Re-read the version-history disk usage next time Settings opens.
            self.history_usage = None;
        }
        self.note_editor(ctx);
        self.quick_card_windows(ctx);
        self.card_cutter(ctx);
        self.ai_frame(ctx);
        self.zone_windows(ctx);
        self.collab_windows(ctx);
        self.macro_editor_window(ctx);
        self.paint_strokes(ctx);
        self.modes_frame(ctx);
        self.clean.ui(ctx, &mut self.settings.clean_protected_styles);
        self.compare.picker(ctx);
        self.downfile_dialog(ctx);
        self.open_guards(ctx);
        self.palette_frame(ctx);
        self.sharing_frame(ctx);
        self.disk_prompt_window(ctx);
        self.confirm_reload_window(ctx);
        if let Some(d) = &mut self.save_as {
            match d.ui(ctx, &self.settings.presets, &mut self.settings.save_locations) {
                crate::save_as::Outcome::Open => {}
                crate::save_as::Outcome::Cancel => self.save_as = None,
                crate::save_as::Outcome::Save(choice) => {
                    self.save_as_uid = Some(d.tab_uid);
                    self.save_as = None;
                    self.perform_save_as(choice, ctx);
                }
            }
        }
        if self.versions.is_open() {
            let display = self.settings.display.clone();
            if let Some((title, doc)) = self.versions.ui(ctx, &display) {
                let id = self.fresh_id();
                let uid = self.next_id;
                let mut ed = Editor::new(doc, id);
                ed.dirty = true;
                self.tabs.push(Tab::new(ed, None, Format::Docx, title, uid, false));
                self.active = self.tabs.len() - 1;
            }
        }
    }

    fn open_palette(&mut self, ctx: &egui::Context) {
        self.qc.refresh();
        let scope = self.settings.file_search.clone();
        let now = ctx.input(|i| i.time);
        self.file_index.ensure(&scope, now, true, ctx);
        self.palette.show();
    }

    /// The settings this edition has, with what each is set to now.
    fn setting_rows(&mut self, ctx: &egui::Context) -> Vec<(&'static str, &'static str, crate::chrome::Probed)> {
        let id = Id::new("settings-probed");
        let stamp = serde_json::to_string(&self.settings).unwrap_or_default();
        if let Some((s, v)) = ctx.data(|d| d.get_temp::<(String, Vec<(&'static str, &'static str, crate::chrome::Probed)>)>(id)) {
            if s == stamp {
                return v;
            }
        }
        let v = self.probe_settings(ctx, None);
        ctx.data_mut(|d| d.insert_temp(id, (stamp, v.clone())));
        v
    }

    /// Run the Settings dialog's rows without drawing them, flipping `flip`.
    fn probe_settings(&mut self, ctx: &egui::Context, flip: Option<&str>) -> Vec<(&'static str, &'static str, crate::chrome::Probed)> {
        crate::chrome::set_settings_query(ctx, "");
        crate::chrome::settings_begin_pass(ctx, false);
        crate::chrome::probe_begin(ctx, flip.map(str::to_string));
        let head = |ui: &mut egui::Ui, name: &'static str| {
            crate::chrome::setting_head(ui, name);
        };
        let mut refont = false;
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let mut ui = egui::Ui::new(ctx.clone(), Id::new("settings-probe"), egui::UiBuilder::new().max_rect(rect).sizing_pass().invisible());
        self.settings_page(&mut ui, ctx, &|_| true, &head, &mut refont);
        let p = crate::chrome::probe_end(ctx);
        p.rows.into_iter().filter_map(|(k, s, v)| settings_page::SECTION_TABS.iter().find(|x| x.0 == s).map(|x| (k, x.0, v))).collect()
    }

    /// A header chosen in a file for a linked copy or a quick card.
    fn header_picked(&mut self, pick: crate::palette::Pick, path: PathBuf, para: usize, ctx: &egui::Context) {
        match crate::quick_cards::read_doc_file(&path) {
            Ok((source, src_paras, bytes)) => match pick {
                crate::palette::Pick::LinkedCopy => self.zone_pick = Some(ZonePick { source, src_paras, bytes, path: Some(path), filter: String::new(), live: false, chosen: Some(para) }),
                crate::palette::Pick::QuickCard => self.qc_file_pick = Some(QcFilePick { source, path, filter: String::new(), src_paras, bytes, chosen: Some(para) }),
            },
            Err(e) => self.say(format!("Couldn't open the file: {e}"), ctx),
        }
    }

    /// Search Everything: draw it and act on a pick.
    fn palette_frame(&mut self, ctx: &egui::Context) {
        use crate::palette::{Action, Sources};
        if let Some(r) = self.palette.logos.take_fetched() {
            match r {
                Ok(paras) if !paras.is_empty() => {
                    let e = &mut self.tabs[self.active].editor;
                    if self.logos_at_end {
                        let last = e.doc.paras.len() - 1;
                        let end = cardmirror_core::Pos::new(last, e.doc.paras[last].len());
                        e.sel = cardmirror_core::Selection::caret(end);
                    }
                    e.insert_paras(&paras);
                    // `logosImportCondense` / `logosImportShrink`: run on the card just inserted.
                    let (cond, shr) = (self.settings.prefs.logos_condense.clone(), self.settings.prefs.logos_shrink.clone());
                    if cond != "none" || shr != "none" {
                        let e = &mut self.tabs[self.active].editor;
                        let end = e.sel.head;
                        let first = end.para.saturating_sub(paras.len().saturating_sub(1));
                        let saved = e.sel.clone();
                        e.sel = cardmirror_core::Selection { anchor: cardmirror_core::Pos::new(first, 0), head: end };
                        if cond != "none" {
                            self.exec(&cond, ctx);
                        }
                        if shr != "none" {
                            self.exec(&shr, ctx);
                        }
                        let e = &mut self.tabs[self.active].editor;
                        e.sel = cardmirror_core::Selection { anchor: e.doc.clamp(saved.anchor), head: e.doc.clamp(saved.head) };
                    }
                    self.say("Inserted the card from Logos.", ctx);
                }
                Ok(_) => self.say("That Logos card came back empty.", ctx),
                Err(m) => self.say(format!("Couldn't load the card from Logos: {m}"), ctx),
            }
        }
        if !self.palette.open {
            return;
        }
        let display = self.settings.display.clone();
        let doc_dir = self.tabs[self.active].path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
        let plugin_commands = self.plugin_commands();
        let windows = self.window_rows();
        let settings = self.setting_rows(ctx);
        // Each Settings tab opens on its first section.
        let tabs: Vec<(&'static str, &'static str)> = SETTINGS_TABS.iter().filter_map(|t| settings_page::SECTION_TABS.iter().find(|s| s.1 == *t).map(|s| (*t, s.0))).collect();
        let dropbox = self.cloud_env().dropbox_roots.clone();
        let pasted = move |text: &str| -> Option<PathBuf> {
            let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
            let os = if cfg!(windows) { cardmirror_core::pastedpath::Os::Windows } else if cfg!(target_os = "macos") { cardmirror_core::pastedpath::Os::Mac } else { cardmirror_core::pastedpath::Os::Linux };
            cardmirror_core::pastedpath::candidates(text, &cardmirror_core::pastedpath::Env { os, home: &home, dropbox_roots: &dropbox }).into_iter().map(PathBuf::from).find(|p| p.is_file())
        };
        let attack_words = cardmirror_core::authorsearch::parse_attack_words(self.settings.author_attack_words.as_deref().filter(|w| *w != cardmirror_core::authorsearch::PREVIOUS_DEFAULT_ATTACK_WORDS).unwrap_or(cardmirror_core::authorsearch::DEFAULT_ATTACK_WORDS));
        let dive_kinds = self.settings.file_search_object_types.clone().unwrap_or_else(|| vec!["block".into(), "tag".into()]);
        let active_tags: Vec<String> = self.settings.quick_card_active_tags.iter().map(|t| t.to_lowercase()).collect();
        let src = Sources {
            quick: &self.qc.cards,
            active_tags: &active_tags,
            dropzone: self.settings.show_dropzone.then_some(&self.dropzone),
            index: &self.file_index,
            alphabetical: self.settings.file_search_alphabetical,
            doc_dir,
            key_overrides: &self.settings.key_overrides,
            custom_styles: &self.settings.custom_styles,
            plugin_commands: &plugin_commands,
            windows: &windows,
            attack_words: &attack_words,
            dive_kinds: &dive_kinds,
            dive_depth: self.settings.file_search_outline_depth.unwrap_or(3),
            highest: &self.settings.file_search_highest,
            preferred: &self.settings.file_search_preferred,
            pins: &self.settings.file_search_pins,
            settings: &settings,
            tabs: &tabs,
            tab_of: |s| SETTINGS_TABS[settings_tab_of(s)],
            pasted: &pasted,
        };
        // Logos previews show the Logos highlight color.
        let mut display = display;
        if !self.settings.prefs.logos_highlight.is_empty() {
            display.highlight = self.settings.prefs.logos_highlight.clone();
        }
        match self.palette.ui(ctx, &src, &display) {
            Action::None | Action::Close => {}
            Action::Insert { paras, at_end } => {
                let e = &mut self.tabs[self.active].editor;
                if at_end {
                    let last = e.doc.paras.len() - 1;
                    let end = cardmirror_core::Pos::new(last, e.doc.paras[last].len());
                    e.sel = cardmirror_core::Selection::caret(end);
                }
                e.insert_paras(&paras);
            }
            Action::Quick(i, at_end) => self.insert_quick_card(i, at_end, ctx),
            Action::Logos(id, at_end) => {
                // `logosImportHighlight`: its color, else the default highlight.
                let hl = if self.settings.prefs.logos_highlight.is_empty() { self.settings.display.highlight.clone() } else { self.settings.prefs.logos_highlight.clone() };
                self.palette.logos.start_fetch(&id, &hl, ctx);
                self.logos_at_end = at_end;
                self.say("Fetching the card from Logos\u{2026}", ctx);
            }
            Action::Run(c) => self.run_cmd(c, ctx),
            Action::RunStyle(id) => self.run_style(&id, ctx),
            Action::RunPlugin(id) => self.run_plugin(&id, ctx),
            Action::OpenSettings(section) => {
                self.show_settings = true;
                self.settings_jump = Some(section);
            }
            Action::OpenSetting(section, title) => {
                self.show_settings = true;
                self.settings_query.clear();
                self.settings_jump = settings_page::SECTION_TABS.iter().find(|s| s.0 == section).map(|s| s.0);
                crate::chrome::settings_scroll_to(ctx, title);
            }
            Action::FlipSetting(key) => {
                self.probe_settings(ctx, Some(key));
                let now = self.setting_rows(ctx);
                let title = crate::settings_meta::meta(key).0;
                let v = match now.iter().find(|s| s.0 == key).map(|s| &s.2) {
                    Some(crate::chrome::Probed::Toggle(on)) => if *on { "On" } else { "Off" }.to_string(),
                    Some(crate::chrome::Probed::Choice(v, _)) => v.clone(),
                    _ => String::new(),
                };
                self.say(format!("{title}: {v}"), ctx);
            }
            Action::OpenFile(p) => self.open_picked(&p),
            Action::OpenFlow(p) => self.open_flow_path(&p),
            Action::TogglePin(p) => {
                let p = p.to_string_lossy().into_owned();
                let pins = &mut self.settings.file_search_pins;
                match pins.iter().position(|x| *x == p) {
                    Some(i) => drop(pins.remove(i)),
                    None => pins.push(p),
                }
            }
            Action::Exclude(p) => {
                let p = p.to_string_lossy().into_owned();
                if !self.settings.file_search.exclusions.contains(&p) {
                    self.settings.file_search.exclusions.push(p);
                }
                let scope = self.settings.file_search.clone();
                let now = ctx.input(|i| i.time);
                self.file_index.ensure(&scope, now, true, ctx);
            }
            Action::Picked(pick, path, para) => self.header_picked(pick, path, para, ctx),
            Action::Toast(m) => self.say(m, ctx),
            Action::FocusWindow(id) => self.focus_window(id, ctx),
        }
    }

    /// A command picked in Search Everything: what its button or key does.
    fn run_cmd(&mut self, c: crate::palette::Cmd, ctx: &egui::Context) {
        use crate::palette::Cmd::*;
        let a = self.active;
        let mut say: Option<String> = None;
        match c {
            New => self.new_asked(),
            Open => self.open_dialog(None),
            Save => self.request_save(a, false, ctx),
            SaveAs => self.request_save(a, true, ctx),
            SaveSend => self.save_preset(Preset::Send, ctx),
            SaveRead => self.save_preset(Preset::Read, ctx),
            SaveMarked => self.save_preset(Preset::Marked, ctx),
            SaveStarred => self.save_preset(Preset::Starred, ctx),
            Print => self.print_doc(ctx),
            Reload => self.reload_from_disk_cmd(ctx),
            Recover => {
                let (doc, title) = (self.tabs[a].editor.doc.clone(), self.tabs[a].title.clone());
                if let Err(m) = self.versions.open(&doc, &title, ctx) {
                    say = Some(m);
                }
            }
            Compare => self.compare.open = true,
            Downfile => self.downfile_pick = Some(Default::default()),
            Clean => self.clean.open = true,
            CloseTab => self.request_close_tab(a),
            Settings => self.show_settings = true,
            AddQuickCard => self.open_qc_add(ctx),
            AddQuickCardFromFile => self.pick_qc_file(ctx),
            QuickCards => {
                self.open_palette(ctx);
                self.palette.show_query("q ");
            }
            ManageQuickCards => self.qc_manage = true,
            InsertFootnote => self.tabs[a].editor.insert_note(false),
            InsertEndnote => self.tabs[a].editor.insert_note(true),
            LinkedCopyFromFile => self.pick_zone_source(ctx, true),
            RefreshLinkedCopies => self.refresh_all_zones(ctx),
            ReadMode => {
                let jump = self.settings.prefs.read_mode_jump_top;
                let e = &mut self.tabs[a].editor;
                e.read_mode = !e.read_mode;
                // `jumpToDocTopOnReadModeToggle`.
                if jump {
                    e.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(0, 0));
                    e.scroll_to_para = Some(0);
                }
            }
            ReadingView => self.tabs[a].editor.toggle_reader_view(),
            Timer => {
                let v = self.settings.reading.timer.visible;
                self.settings.reading.timer.set_visible(!v, crate::reading::now_ms());
            }
            AutoScroll => self.toggle_auto_scroll(ctx),
            SendToSpeech => self.send_to_speech(ctx),
            Find => self.open_find("openFind"),
            Outline => self.settings.show_outline = !self.settings.show_outline,
            Panes => self.settings.workspace = !self.settings.workspace,
            DarkMode => self.exec("cycleTheme", ctx),
            CardNumbering => self.settings.display.show_numbering = !self.settings.display.show_numbering,
            Comments => self.settings.hide_comments = !self.settings.hide_comments,
            Dropzone => {
                if self.settings.show_dropzone {
                    self.dropzone.open = !self.dropzone.open;
                } else {
                    say = Some("Turn on the dropzone in Settings → Files first.".into());
                }
            }
            MarkCard => say = self.tabs[a].editor.mark_card().map(Into::into),
            CopyPreviousCite => say = self.tabs[a].editor.copy_previous_cite().map(Into::into),
            ExtractCard => say = Some(self.tabs[a].editor.extract_card().into()),
            ExtractUndertag => say = self.tabs[a].editor.extract_undertag().map(Into::into),
            LockHighlighting => {
                if !self.tabs[a].editor.lock_highlighting() {
                    say = Some("Nothing highlighted to lock here".into());
                }
            }
            ConvertAnalytics => say = self.tabs[a].editor.analytics_to_tags(false).map(Into::into),
            SelectSimilar => return self.exec("selectSimilar", ctx),
            CreateFlashcard => return self.exec("createFlashcard", ctx),
            Run(id) => return self.exec(id, ctx),
            ManageFlashcards => return self.exec("manageFlashcards", ctx),
            FixFormattingGaps => {
                let d = self.settings.display.clone();
                say = self.tabs[a].editor.fix_formatting_gaps(&|m| d.run_pt(Kind::Normal, m)).map(Into::into);
            }
            RemoveHyperlinks => say = self.tabs[a].editor.remove_links().map(Into::into),
            LinkUrls => say = Some(self.tabs[a].editor.link_urls()),
            SendToStarred => self.send_to_starred(ctx),
            SendToRecipient => {
                if self.settings.pairing_enabled {
                    self.sharing.send_open = true;
                } else {
                    say = Some("Turn on collaboration in Settings → Collaboration first.".into());
                }
            }
            OpenInbox => self.sharing.inbox_view = Some(Default::default()),
            InsertLatestReceived => self.insert_latest_received(false, ctx),
            RebuildIndex => {
                let _ = std::fs::remove_file(eframe::storage_dir("CardMirror").map(|d| d.join("cmir-tagline-index.json")).unwrap_or_default());
                self.file_index = Default::default();
                say = Some("Rebuilding the file search index…".into());
            }
        }
        if let Some(m) = say {
            self.say(m, ctx);
        }
    }

    /// The password prompt and the damaged-file Repair offer.
    fn open_guards(&mut self, ctx: &egui::Context) {
        use crate::damaged::*;
        if let Some(p) = &mut self.password_prompt {
            match password_ui(ctx, p) {
                PasswordAction::None => {}
                PasswordAction::Cancel => self.password_prompt = None,
                PasswordAction::Opened(pkg) => {
                    let path = self.password_prompt.take().unwrap().path;
                    match import_docx(&pkg) {
                        // It opens onto its own file; saving writes it unencrypted.
                        Ok((doc, _)) => self.open_doc(&path, Format::Docx, doc, String::new()),
                        Err(e) => self.problem("Couldn't open a file", format!("Couldn't open {}: {e}", path.display())),
                    }
                }
            }
        }
        if let Some(d) = self.damaged.first_mut() {
            match damaged_ui(ctx, d) {
                DamagedAction::None => {}
                DamagedAction::Cancel => drop(self.damaged.remove(0)),
                DamagedAction::OpenRepaired => {
                    let d = self.damaged.remove(0);
                    let title = d.repaired_name();
                    let id = self.fresh_id();
                    let uid = self.next_id;
                    let mut ed = Editor::new(d.doc, id);
                    ed.dirty = true;
                    // No path: the first save asks where, so the damaged original stays as it is.
                    let tab = Tab::new(ed, None, Format::Cmir, title, uid, false);
                    // Replace a pristine untitled tab, as opening a file does.
                    if self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].editor.dirty && self.tabs[0].editor.doc.plain_text().is_empty() {
                        self.tabs[0] = tab;
                        self.active = 0;
                    } else {
                        self.tabs.push(tab);
                        self.active = self.tabs.len() - 1;
                    }
                }
            }
        }
    }

}

/// Show a folder in the system file manager (Open Containing Folder, Open
/// Crash-Recovery Journals Folder).
pub(crate) fn reveal_path(dir: &Path) {
    use std::process::Command;
    let _ = if cfg!(target_os = "windows") {
        Command::new("explorer").arg(dir).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(dir).spawn()
    } else {
        Command::new("xdg-open").arg(dir).spawn()
    };
}

/// Whether `theme` ("system" / "light" / "dark") shows dark right now.
fn theme_is_dark(theme: &str, ctx: &egui::Context) -> bool {
    match theme {
        "light" => false,
        "dark" => true,
        _ => ctx.system_theme().map_or(true, |t| t == egui::Theme::Dark),
    }
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    crate::chrome::apply(ctx, dark);
}

/// Commands that edit or move in the document: their keys belong to the
/// document only while it has the keyboard.
fn editor_scoped(id: &str) -> bool {
    if id == "arrangeWindows" || id == "newWindow" || id == "goHome" || id == "saveWorkspace" || id == "reopenWorkspace" || crate::placement::request_for(id).is_some() {
        return false;
    }
    !matches!(
        id,
        "newDocument" | "openFile" | "save" | "saveAs" | "saveSendDoc" | "saveReadDoc" | "saveMarkedCards" | "saveStarredDoc" | "printDocument"
            | "reloadFromDisk" | "recoverPreviousVersion" | "closeDocOrWindow" | "openSettings" | "openQuickCardSearch" | "openFind"
            | "openFindReplace" | "zoomIn" | "zoomOut" | "zoomReset" | "toggleReadMode" | "toggleReaderView" | "timerToggleVisible"
            | "wordCountSelection" | "alphabetizeSelectedHeadings" | "toggleAutosave" | "toggleParagraphIntegrity" | "cycleTheme" | "checkForUpdates" | "openDownfile" | "toggleRoundMode" | "roundModeHistory" | "exportRoundModeLog" | "joinSharedFlow" | "openJournalsFolder" | "openContainingFolder" | "setNavDepth1" | "setNavDepth2" | "setNavDepth3" | "setNavDepth4"
            | "focusSlot1" | "focusSlot2" | "focusSlot3" | "sendDocToSlot1" | "sendDocToSlot2" | "sendDocToSlot3" | "toggleSlotExpand" | "hideSlot" | "revealAllSlots"
            | "toggleNavPane" | "toggleCommentsVisible" | "cycleDocNext" | "cycleDocPrev" | "switchWindow" | "minimizeWindow" | "openInbox" | "collabStartSession" | "collabJoinSession"
            | "collabCopyShareCode" | "collabCopyInviteLink" | "collabCopyViewCode" | "collabCopyViewLink" | "collabEndSession"
            | "refreshFileSearchIndex" | "manageQuickCards" | "openCardCutter" | "timerStartPause" | "timerPreset1" | "timerPreset2"
            | "timerPreset3" | "timerStartAffPrep" | "timerStartNegPrep" | "timerReset" | "cycleTimerPreset" | "togglePaintbrushHighlight"
            | "togglePaintbrushShading"
    )
}

/// Where the part of a heading that stays when its middle is cut starts: its
/// last seven non-blank characters (`navLabelTailStart`). 0 = too short.
fn nav_label_tail(text: &str) -> usize {
    text.char_indices().rev().filter(|(_, c)| !c.is_whitespace()).nth(6).map_or(0, |(i, _)| i)
}

/// The Settings sections, in the order the window lists them (its sidebar).
/// The Settings dialog's tabs, in the desktop's order.
const SETTINGS_TABS: &[&str] = &["General", "Files", "Appearance", "Editing", "Keyboard", "Flow", "Comments & AI", "Collaboration", "Plugins", "Accessibility"];

/// Which tab a section lives on.
fn settings_tab_of(section: &str) -> usize {
    let name = settings_page::SECTION_TABS.iter().find(|(s, _)| *s == section).map(|(_, t)| *t).unwrap_or(match section {
        // Older section names (Search Everything's settings rows).
        "Updates" | "Read times" => "General",
        "Files" | "Saving" | "Speech documents" => "Files",
        "Appearance" => "Appearance",
        "Editing" | "Typing aids" => "Editing",
        "Keyboard" => "Keyboard",
        "You" | "Card cutter" | "AI" => "Comments & AI",
        _ => "General",
    });
    SETTINGS_TABS.iter().position(|t| *t == name).unwrap_or(0)
}


/// Custom ribbon buttons (`MAX_RIBBON_CUSTOM_BUTTONS`).
const MAX_RIBBON_BUTTONS: usize = 10;

/// The icons a custom ribbon button can have (`CUSTOM_BUTTON_ICONS`).
const RIBBON_ICONS: [&str; 54] = [
    "star", "bookmark", "flag", "check", "heart", "zap", "lightbulb", "bell", "bold",
    "italic", "underline", "list", "edit", "highlight", "tag", "link", "search", "copy",
    "scissors", "trash", "download", "upload", "printer", "timer", "rocket", "target", "globe",
    "compass", "calendar", "mail", "send", "camera", "music", "palette", "megaphone", "book",
    "pin", "shield", "lock", "key", "sun", "moon", "smile", "thumbs-up", "trophy",
    "gift", "puzzle", "filter", "tool", "coins", "archive", "infinity", "anchor", "hash",
];

/// A custom ribbon button: a command and one of `RIBBON_ICONS`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RibbonButton {
    pub command: String,
    pub icon: String,
}

impl Settings {
    /// Settings an earlier version kept another way.
    fn carry_over(mut self) -> Self {
        let old = std::mem::take(&mut self.ribbon_buttons);
        if self.ribbon_custom.is_empty() {
            self.ribbon_custom = old.into_iter().filter(|b| !b.0.is_empty()).map(|b| RibbonButton { command: b.0, icon: String::new() }).collect();
        }
        let d = &mut self.display;
        if (d.page_width - 780.0).abs() >= 0.5 && d.max_text_px == 0 {
            d.max_text_px = d.page_width.round() as u32;
        }
        d.page_width = 780.0;
        for b in &mut self.ribbon_custom {
            if !RIBBON_ICONS.contains(&b.icon.as_str()) {
                b.icon = RIBBON_ICONS[0].into();
            }
        }
        self
    }
}

/// A button showing `icon`, opening a grid of the others.
fn icon_picker(ui: &mut egui::Ui, icon: &mut String) {
    let b = crate::chrome::icon_btn(ui, icon, 30.0, 24.0, 15.0, false, true).on_hover_text(format!("Icon: {icon}. Click to choose another."));
    crate::dlg::popup(&b, 9.0 * 30.0 + 12.0, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
        for row in RIBBON_ICONS.chunks(9) {
            ui.horizontal(|ui| {
                for name in row {
                    if crate::chrome::icon_btn(ui, name, 28.0, 28.0, 16.0, icon == name, true).on_hover_text(*name).clicked() {
                        *icon = name.to_string();
                        egui::Popup::close_all(ui.ctx());
                    }
                }
            });
        }
    });
}

/// The default warning lines around "Shrink to N pt" text.
const SHRINK_TO_BEFORE: &str = "<<TEXT CONDENSED, NONE OMITTED>>";
const SHRINK_TO_AFTER: &str = "<<PARAGRAPH BREAKS RESUME>>";

/// What a captured key binds to (Settings → Keyboard).
#[derive(Clone, Debug, PartialEq)]
enum KeyTarget {
    Command(&'static str),
    /// A custom style's command id.
    Style(String),
    Macro(usize),
    /// A key for selecting without dragging: hover select's four, the chunk
    /// key, the precision key for mouse drags.
    Mode(usize),
}

impl App {
    /// Settings → Keyboard is listening: the next key press binds (Esc cancels).
    fn capture_key(&mut self, ctx: &egui::Context) {
        let pressed = ctx.input_mut(|i| {
            let pos = i.events.iter().position(|e| matches!(e, egui::Event::Key { pressed: true, key, .. } if !matches!(key, Key::F35)))?;
            let egui::Event::Key { key, modifiers, .. } = i.events.remove(pos) else { return None };
            i.events.retain(|e| !matches!(e, egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            Some((key, modifiers))
        });
        let Some((key, m)) = pressed else { return };
        let target = self.key_capture.take().unwrap();
        if key == Key::Escape && !m.any() {
            return;
        }
        let combo = crate::keymap::combo_of(key, m);
        if let KeyTarget::Mode(k) = target {
            // Any key will do: these only count while a mode or a drag is on.
            let spec = if matches!(key, Key::Backspace | Key::Delete) { String::new() } else { crate::keymap::spec(&combo) };
            let p = &mut self.settings.prefs.modes;
            match k {
                4 => p.chunk_key = spec,
                5 => p.drag_key = spec,
                _ => {
                    p.custom.iter_mut().filter(|c| **c == spec).for_each(String::clear);
                    p.custom[k] = spec;
                }
            }
            return;
        }
        if !crate::keymap::bindable(&combo) {
            self.key_note = Some("Letters, numbers and symbols need Ctrl, ⌘ or Alt (on their own they'd stop you typing them).".into());
            self.key_capture = Some(target);
            return;
        }
        let spec = crate::keymap::spec(&combo);
        let shown = crate::keymap::display(&spec);
        let mut notes = Vec::new();
        match target {
            KeyTarget::Command(id) => {
                let taken = crate::keymap::assign(&mut self.settings.key_overrides, &mut self.settings.keyboard_macros, id, &spec);
                for t in taken {
                    notes.push(format!("Took {shown} from {}.", self.command_label(&t)));
                }
            }
            KeyTarget::Style(id) => {
                let taken = crate::keymap::assign(&mut self.settings.key_overrides, &mut self.settings.keyboard_macros, &id, &spec);
                for t in taken {
                    notes.push(format!("Took {shown} from {}.", self.command_label(&t)));
                }
            }
            KeyTarget::Mode(_) => {}
            KeyTarget::Macro(i) => {
                // A macro key wins over a command; take it from any command (and other macro).
                let mut o = self.settings.key_overrides.clone();
                let ids: Vec<&str> = crate::keymap::commands().filter(|c| crate::keymap::keys_for(c.0, &o).iter().any(|k| crate::keymap::parse(k) == Some(combo))).map(|c| c.0).collect();
                for id in ids {
                    crate::keymap::unbind(&mut o, id, &spec);
                    notes.push(format!("Took {shown} from {}.", crate::keymap::label(id)));
                }
                self.settings.key_overrides = o;
                for (k, m) in self.settings.keyboard_macros.iter_mut().enumerate() {
                    if k != i && crate::keymap::parse(&m.key) == Some(combo) {
                        m.key.clear();
                        notes.push(format!("Took {shown} from another macro."));
                    }
                }
                if let Some(m) = self.settings.keyboard_macros.get_mut(i) {
                    m.key = spec.clone();
                }
            }
        }
        if let Some(w) = crate::keymap::mac_reserved_warning(&combo) {
            notes.push(format!("{w} It may not reach CardMirror unless you remap it in System Settings."));
        }
        self.key_note = (!notes.is_empty()).then(|| notes.join(" "));
    }

    /// A command's name, custom styles included.
    fn command_label(&self, id: &str) -> String {
        match id.strip_prefix(cardmirror_core::custom_styles::COMMAND_PREFIX) {
            Some(sid) => format!("Style: {}", self.settings.custom_styles.iter().find(|s| s.id == sid).map(|s| s.name.as_str()).unwrap_or(sid)),
            None => crate::keymap::label(id).to_string(),
        }
    }

    /// Settings → Keyboard: every command with its keys, and the macros.
    fn keyboard_settings(&mut self, ui: &mut egui::Ui) {
        // The keyboard map first, as the desktop's screen opens on it.
        self.kbmap.ui(ui, &mut self.settings.key_overrides, &mut self.settings.keyboard_macros, &self.settings.custom_styles);
        ui.separator();
        ui.label("Click + to add a key, × to remove one, ↺ to restore a command's defaults. A macro's key beats a command on the same key.");
        crate::chrome::setting_row(ui, "Search", None, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.key_filter).hint_text("command or key").desired_width(240.0));
        });
        if let Some(n) = &self.key_note {
            ui.label(RichText::new(n).small().color(Color32::from_rgb(0xB0, 0x6A, 0x00)));
        }
        let q = self.key_filter.trim().to_lowercase();
        let mut groups: Vec<&str> = Vec::new();
        for c in crate::keymap::commands() {
            if !groups.contains(&c.2) {
                groups.push(c.2);
            }
        }
        let mut act: Option<(KeyTarget, Option<String>, bool)> = None; // (target, key to remove, reset)
        egui::ScrollArea::vertical().id_salt("keyboard-list").min_scrolled_height(300.0).max_height(360.0).show(ui, |ui| {
            for g in &groups {
                let rows: Vec<_> = crate::keymap::commands()
                    .filter(|c| c.2 == *g)
                    .map(|c| (c, crate::keymap::keys_for(c.0, &self.settings.key_overrides)))
                    .filter(|(c, keys)| q.is_empty() || c.1.to_lowercase().contains(&q) || keys.iter().any(|k| crate::keymap::display(k).to_lowercase().contains(&q)))
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                ui.label(RichText::new(*g).strong());
                for (c, keys) in rows {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(280.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(280.0);
                            ui.add(egui::Label::new(c.1).truncate());
                        });
                        for k in &keys {
                            if ui.small_button(format!("{} ×", crate::keymap::display(k))).on_hover_text("Remove this key").clicked() {
                                act = Some((KeyTarget::Command(c.0), Some(k.clone()), false));
                            }
                        }
                        let listening = self.key_capture == Some(KeyTarget::Command(c.0));
                        if listening {
                            ui.label(RichText::new("Press a key… (Esc cancels)").italics());
                        } else if ui.small_button("+").on_hover_text("Add a key").clicked() {
                            self.key_capture = Some(KeyTarget::Command(c.0));
                            self.key_note = None;
                        }
                        if self.settings.key_overrides.contains_key(c.0) && ui.small_button("↺").on_hover_text("Restore this command's default keys").clicked() {
                            act = Some((KeyTarget::Command(c.0), None, true));
                        }
                    });
                }
            }
        });
        if let Some((KeyTarget::Command(id), key, reset)) = act {
            if reset {
                self.settings.key_overrides.remove(id);
            } else if let Some(k) = key {
                crate::keymap::unbind(&mut self.settings.key_overrides, id, &k);
            }
        }
        // Custom styles: a "Style: …" command each, no default keys.
        let styles: Vec<(String, String)> = self.settings.custom_styles.iter().map(|st| (st.command_id(), format!("Style: {}", st.name))).filter(|(_, l)| q.is_empty() || l.to_lowercase().contains(&q)).collect();
        if !styles.is_empty() {
            ui.label(RichText::new("Custom styles").strong());
            let mut remove: Option<(String, String)> = None;
            for (cid, l) in &styles {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(280.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(280.0);
                        ui.add(egui::Label::new(l).truncate());
                    });
                    for k in crate::keymap::keys_for(cid, &self.settings.key_overrides) {
                        if ui.small_button(format!("{} ×", crate::keymap::display(&k))).on_hover_text("Remove this key").clicked() {
                            remove = Some((cid.clone(), k.clone()));
                        }
                    }
                    if self.key_capture == Some(KeyTarget::Style(cid.clone())) {
                        ui.label(RichText::new("Press a key… (Esc cancels)").italics());
                    } else if ui.small_button("+").on_hover_text("Add a key").clicked() {
                        self.key_capture = Some(KeyTarget::Style(cid.clone()));
                        self.key_note = None;
                    }
                });
            }
            if let Some((cid, k)) = remove {
                crate::keymap::unbind(&mut self.settings.key_overrides, &cid, &k);
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Restore all defaults").clicked() {
                self.settings.key_overrides.clear();
                self.key_note = None;
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Keyboard macros").strong());
        ui.label(RichText::new("A macro types its text when you press its key.").small().weak());
        let mut remove = None;
        let mut format = None;
        for (i, m) in self.settings.keyboard_macros.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let formatted = crate::keymap::is_formatted(m);
                if formatted {
                    macro_preview(ui, m, 240.0);
                } else {
                    ui.add(egui::TextEdit::singleline(&mut m.text).hint_text("Text to type").desired_width(240.0));
                }
                if ui.small_button(if formatted { "Edit formatting" } else { "Format…" }).on_hover_text("Type it with styles and emphasis").clicked() {
                    format = Some(m.id.clone());
                }
                if m.key.is_empty() {
                    if self.key_capture == Some(KeyTarget::Macro(i)) {
                        ui.label(RichText::new("Press a key… (Esc cancels)").italics());
                    } else if ui.small_button("+").on_hover_text("Set its key").clicked() {
                        self.key_capture = Some(KeyTarget::Macro(i));
                        self.key_note = None;
                    }
                } else if ui.small_button(format!("{} ×", crate::keymap::display(&m.key))).on_hover_text("Remove its key").clicked() {
                    m.key.clear();
                }
                if ui.small_button("🗑").on_hover_text("Delete this macro").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.settings.keyboard_macros.remove(i);
            self.key_capture = None;
        }
        if let Some(id) = format {
            if let Some(m) = self.settings.keyboard_macros.iter().find(|m| m.id == id) {
                let mut e = Editor::new(Doc::new(crate::keymap::macro_paras(m)), egui::Id::new(("macro-editor", id.clone())));
                e.request_focus = true;
                self.macro_editor = Some((id, e));
            }
        }
        if ui.button("+ Add macro").clicked() {
            let id = format!("m{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
            self.settings.keyboard_macros.push(crate::keymap::Macro { id, ..Default::default() });
        }
    }
}

/// The style and mark commands, on any editor: the document's, or the
/// formatted-macro editor's (whose buttons and keys run the same commands).
fn edit_cmd(e: &mut crate::editor::Editor, id: &str, strip_highlight: bool) -> bool {
    match id {
            "setPocket" => e.set_kind(Kind::Pocket),
            "setHat" => e.set_kind(Kind::Hat),
            "setBlock" => e.set_kind(Kind::Block),
            "setTag" => e.set_kind(Kind::Tag),
            "setAnalytic" => e.set_kind(Kind::Analytic),
            "setUndertag" => e.set_kind(Kind::Undertag),
            "undo" => e.undo(),
            "redo" => e.redo(),
            "toggleBold" => {
                if e.doc.paras[e.sel.from().para].kind.bold_by_default() {
                    e.toggle_mark(|m| m.bold_off, |m, on| m.bold_off = on);
                } else {
                    e.toggle_mark(|m| m.bold, |m, on| m.bold = on);
                }
            }
            "toggleItalic" => e.toggle_mark(|m| m.italic, |m, on| m.italic = on),
            "toggleStrikethrough" => e.toggle_mark(|m| m.strike, |m, on| m.strike = on),
            "toggleSuperscript" => e.toggle_mark(|m| m.superscript, |m, on| {
                m.superscript = on;
                if on {
                    m.subscript = false;
                }
            }),
            "toggleSubscript" => e.toggle_mark(|m| m.subscript, |m, on| {
                m.subscript = on;
                if on {
                    m.superscript = false;
                }
            }),
            "applyCite" => e.toggle_evidence(Evidence::Cite),
            "applyUnderline" => e.toggle_evidence(Evidence::Underline),
            "toggleUnderlineTyping" => e.underline_typing(),
            "applyEmphasis" => e.toggle_evidence(Evidence::Emphasis),
            "removeEmphasis" => {
                e.remove_emphasis();
            }
            "nextPocket" | "prevPocket" | "nextHat" | "prevHat" | "nextBlock" | "prevBlock" | "nextTag" | "prevTag" => {
                let kind = match &id[4..] {
                    "Pocket" => Kind::Pocket,
                    "Hat" => Kind::Hat,
                    "Block" => Kind::Block,
                    _ => Kind::Tag,
                };
                e.go_to_heading(kind, id.starts_with("next"));
            }
            "selectCurrentHeading" => {
                e.select_current_heading();
            }
            "deleteCurrentHeading" => {
                e.delete_current_heading();
            }
            "moveContainerUp" => {
                e.move_container(true);
            }
            "moveContainerDown" => {
                e.move_container(false);
            }
            "emphasizeAcronym" => {
                e.acronym(cardmirror_core::named::AcronymMark::Emphasis);
            }
            "underlineAcronym" => {
                e.acronym(cardmirror_core::named::AcronymMark::Underline);
            }
            "highlightAcronym" => {
                let pen = e.highlight_pen.clone();
                e.acronym(cardmirror_core::named::AcronymMark::Highlight(pen));
            }
            // Highlight with white: covers any other highlight; again removes it.
            "applyHighlightWhite" => {
                e.toggle_highlight(Some("white"));
            }
            "clearToNormal" => e.clear_formatting(strip_highlight),
            _ => return false,
    }
    true
}

/// A formatted macro's one-line preview (`renderMacroPreview`): its text
/// with the marks it will type, lines joined by ¶ (⏎ in the desktop; the UI
/// font has no ⏎), headings and tags bold.
fn macro_preview(ui: &mut egui::Ui, m: &crate::keymap::Macro, width: f32) {
    use cardmirror_core::Evidence;
    let mut job = egui::text::LayoutJob::default();
    let base = egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: ui.visuals().text_color(), ..Default::default() };
    for (k, p) in crate::keymap::macro_paras(m).iter().enumerate() {
        if k > 0 {
            job.append(" ¶ ", 0.0, egui::TextFormat { color: ui.visuals().weak_text_color(), ..base.clone() });
        }
        let structural = p.kind.is_structural();
        for r in &p.runs {
            let mut f = base.clone();
            let ev = r.marks.evidence;
            if structural || r.marks.bold || matches!(ev, Some(Evidence::Emphasis | Evidence::Cite)) {
                f.font_id = egui::FontId::new(13.0, egui::FontFamily::Name("bold".into()));
                if !ui.fonts(|fo| fo.families().contains(&egui::FontFamily::Name("bold".into()))) {
                    f.font_id = egui::FontId::proportional(13.0);
                    f.color = ui.visuals().strong_text_color();
                }
            }
            if matches!(ev, Some(Evidence::Underline | Evidence::Emphasis)) {
                f.underline = egui::Stroke::new(1.0_f32, f.color);
            }
            f.italics = r.marks.italic;
            if let Some(h) = r.marks.highlight.as_deref() {
                if let Some(c) = cardmirror_core::docx_import::highlight_hex(h).and_then(crate::display::hex) {
                    f.background = c;
                }
            }
            job.append(&r.text, 0.0, f);
        }
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.add_sized([width, 18.0], egui::Label::new(job).truncate());
}

impl App {
    /// The formatted-macro editor (`macro-editor-ui.ts`): type the macro,
    /// style it with the buttons or the usual keys, Save macro (Ctrl+Enter)
    /// or Cancel (Esc).
    fn macro_editor_window(&mut self, ctx: &egui::Context) {
        let Some((id, _)) = self.macro_editor.as_ref() else { return };
        let id = id.clone();
        let key = self.settings.keyboard_macros.iter().find(|m| m.id == id).map(|m| m.key.clone()).unwrap_or_default();
        let display = self.settings.display.clone();
        let strip = self.settings.strip_highlight_on_clear;
        let hints: Vec<(&str, &str, String)> = [
            ("setPocket", "Pocket"), ("setHat", "Hat"), ("setBlock", "Block"), ("setTag", "Tag"), ("setAnalytic", "Analytic"), ("setUndertag", "Undertag"),
            ("applyCite", "Cite"), ("applyUnderline", "Underline"), ("applyEmphasis", "Emphasis"), ("applyHighlight", "Highlight"),
            ("toggleBold", "B"), ("toggleItalic", "I"), ("clearToNormal", "Clear"),
        ]
        .into_iter()
        .map(|(c, l)| (c, l, crate::keymap::keys_for(c, &self.settings.key_overrides).first().map(|k| format!("{l} ({})", crate::keymap::display(k))).unwrap_or_else(|| l.to_string())))
        .collect();
        let (mut save, mut cancel, mut open) = (false, false, true);
        let mut clip = RichClipboard::default();
        let paper = display.palette().page;
        let ((), stay) = crate::dlg::form(ctx, "macro-editor", "Formatted macro", 640.0, |ui| {
            use crate::dlg;
            let e = &mut self.macro_editor.as_mut().unwrap().1;
            dlg::text(ui, "Type what this macro should type. Use the buttons or your usual shortcuts to style it.");
            dlg::blurb(ui, &if key.is_empty() { "No shortcut yet; set one in the list when you are done.".to_string() } else { format!("Shortcut: {}", crate::keymap::display(&key)) });
            for (title, range) in [("Style", 0..6), ("Emphasis and marks", 6..13)] {
                dlg::label(ui, title);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
                    ui.spacing_mut().button_padding = egui::vec2(9.6, 4.0);
                    for (c, l, tip) in &hints[range] {
                        if crate::chrome::small_button(ui, l, 13.1, None, 0.0).on_hover_text(tip).clicked() {
                            edit_cmd(e, c, strip);
                            e.request_focus = true;
                        }
                    }
                });
            }
            let (page, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 180.0), egui::Sense::hover());
            dlg::page(ui, page, paper, |ui| {
                e.ui(ui, &display, &mut clip);
            });
            dlg::blurb(ui, "A single plain paragraph types into the line you are on. With styles or several lines, it is inserted the way a paste would be.");
            dlg::footer(ui, |ui| {
                save = dlg::primary(ui, "Save macro", true, false).clicked();
                cancel = dlg::btn(ui, "Cancel").clicked();
            });
            save |= ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.command);
        });
        open = stay;
        if save {
            let paras = self.macro_editor.as_ref().unwrap().1.doc.paras.clone();
            if let Some(m) = self.settings.keyboard_macros.iter_mut().find(|m| m.id == id) {
                match crate::keymap::macro_content(&paras) {
                    Some((json, text)) => {
                        m.content_json = Some(json);
                        m.text = text;
                    }
                    // Nothing typed: back to an empty plain-text macro.
                    None => {
                        m.content_json = None;
                        m.text.clear();
                    }
                }
            }
            self.macro_editor = None;
        } else if cancel || !open {
            self.macro_editor = None;
        }
    }
}

/// "3 min ago", "2 h ago", "4 days ago".
fn ago(ms: u64) -> String {
    let s = crate::sessions::now_ms().saturating_sub(ms) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

impl App {
    /// Settings → Editing → Custom styles (`custom-styles-ui.ts`): one
    /// dropdown per style with its controls and a live sample, Add style,
    /// and Edit as JSON for the whole list.
    fn custom_styles_settings(&mut self, ui: &mut egui::Ui) {
        use cardmirror_core::custom_styles::{self as cs, CustomStyle};
        if let Some((text, err)) = self.styles_json.as_mut() {
            ui.add(egui::TextEdit::multiline(text).code_editor().desired_rows(10).desired_width(f32::INFINITY));
            if let Some(e) = err {
                ui.label(RichText::new(e.as_str()).color(Color32::from_rgb(0xC0, 0x30, 0x30)));
            }
            let (mut apply, mut cancel) = (false, false);
            ui.horizontal(|ui| {
                apply = ui.button("Apply").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            if apply {
                match cs::parse_json(text) {
                    Ok(list) => {
                        self.settings.custom_styles = list;
                        self.styles_json = None;
                    }
                    Err(e) => *err = Some(e),
                }
            } else if cancel {
                self.styles_json = None;
            }
            return;
        }
        let mut remove = None;
        let n = self.settings.custom_styles.len();
        for (i, st) in self.settings.custom_styles.iter_mut().enumerate() {
            let header = egui::CollapsingHeader::new(RichText::new(st.name.clone())).id_salt(("custom-style", st.id.clone()));
            header.show(ui, |ui| {
                crate::chrome::setting_row(ui, "Name", None, |ui| {
                    let mut name = st.name.clone();
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(200.0)).changed() {
                        st.name = name.chars().take(40).collect();
                    }
                    if ui.small_button("🗑").on_hover_text("Delete this style").clicked() {
                        remove = Some(i);
                    }
                });
                let f = &mut st.format;
                ui.horizontal(|ui| {
                    crate::chrome::setting_check(ui, &mut f.bold, "Bold", None);
                    crate::chrome::setting_check(ui, &mut f.italic, "Italic", None);
                    crate::chrome::setting_check(ui, &mut f.strikethrough, "Strikethrough", None);
                    if crate::chrome::setting_check(ui, &mut f.superscript, "Superscript", None).changed() && f.superscript {
                        f.subscript = false;
                    }
                    if crate::chrome::setting_check(ui, &mut f.subscript, "Subscript", None).changed() && f.subscript {
                        f.superscript = false;
                    }
                });
                crate::chrome::setting_block(ui, "Text colour", None, |ui| {
                    let mut has = f.color.is_some();
                    if crate::chrome::setting_check(ui, &mut has, "", None).changed() {
                        f.color = has.then(|| "C00000".to_string());
                    }
                    if let Some(c) = f.color.as_mut() {
                        let mut rgb = crate::display::hex(c).unwrap_or(Color32::BLACK);
                        if ui.color_edit_button_srgba(&mut rgb).changed() {
                            *c = format!("{:02X}{:02X}{:02X}", rgb.r(), rgb.g(), rgb.b());
                        }
                    }
                    ui.label("Highlight");
                    egui::ComboBox::from_id_salt(("cs-hl", i)).selected_text(f.highlight.clone().unwrap_or_else(|| "None".into())).show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.highlight, None, "None");
                        for h in cs::HIGHLIGHTS {
                            ui.selectable_value(&mut f.highlight, Some(h.to_string()), *h);
                        }
                    });
                });
                crate::chrome::setting_row(ui, "Font", None, |ui| {
                    let mut font = f.font.clone().unwrap_or_default();
                    if ui.add(egui::TextEdit::singleline(&mut font).hint_text("unchanged").desired_width(140.0)).changed() {
                        let t: String = font.trim().chars().take(64).collect();
                        f.font = (!t.is_empty()).then_some(t);
                    }
                    ui.label("Size");
                    let mut has = f.size.is_some();
                    if crate::chrome::setting_check(ui, &mut has, "", None).changed() {
                        f.size = has.then_some(11.0);
                    }
                    if let Some(sz) = f.size.as_mut() {
                        ui.add(egui::DragValue::new(sz).range(1.0..=200.0).speed(0.5).suffix(" pt"));
                        *sz = (*sz * 2.0).round() / 2.0;
                    }
                });
                // The live sample.
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Sample:").small().weak());
                    let mut t = RichText::new("The quick brown fox");
                    if f.bold {
                        t = t.strong();
                    }
                    if f.italic {
                        t = t.italics();
                    }
                    if f.strikethrough {
                        t = t.strikethrough();
                    }
                    if let Some(c) = f.color.as_deref().and_then(crate::display::hex) {
                        t = t.color(c);
                    }
                    if let Some(h) = f.highlight.as_deref().and_then(cardmirror_core::docx_import::highlight_hex).and_then(crate::display::hex) {
                        t = t.background_color(h);
                    }
                    if let Some(sz) = f.size {
                        t = t.size((sz as f32).clamp(8.0, 22.0));
                    }
                    if f.superscript || f.subscript {
                        t = t.small_raised();
                    }
                    ui.label(t);
                });
            });
        }
        if let Some(i) = remove {
            let gone = self.settings.custom_styles.remove(i);
            self.settings.key_overrides.remove(&gone.command_id());
        }
        ui.horizontal(|ui| {
            if n < cs::MAX_CUSTOM_STYLES && ui.button("Add style").clicked() {
                let name = format!("Style {}", n + 1);
                let id = cs::unique_id(&name, &self.settings.custom_styles);
                self.settings.custom_styles.push(CustomStyle { id, name, format: Default::default() });
            }
            if ui.button("Edit as JSON").on_hover_text("The whole list as raw JSON, to paste styles between machines").clicked() {
                self.styles_json = Some((cs::to_json(&self.settings.custom_styles), None));
            }
            if n >= cs::MAX_CUSTOM_STYLES {
                ui.label(RichText::new(format!("Up to {}.", cs::MAX_CUSTOM_STYLES)).small().weak());
            }
        });
    }
}

/// The fields of a settings file that didn't read last launch (shown once).
static SETTINGS_TROUBLE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Read the settings, keeping every field that parses. eframe's own
/// `get_value` drops the whole struct to defaults when any one field is bad
/// (a damaged file, or one written by another version); here only the bad
/// fields fall back to their defaults, the damaged text is kept beside the
/// settings file, and the app says which settings were reset.
fn load_settings(storage: Option<&dyn eframe::Storage>) -> Option<Settings> {
    let raw = storage?.get_string(SETTINGS_KEY)?;
    let (settings, bad) = settings_from_ron(&raw)?;
    if !bad.is_empty() {
        if let Some(d) = eframe::storage_dir("CardMirror") {
            let _ = std::fs::write(d.join("settings-damaged.ron"), &raw);
        }
        if let Ok(mut t) = SETTINGS_TROUBLE.lock() {
            *t = bad;
        }
    }
    Some(settings.carry_over())
}

/// Settings from RON text, field by field: (settings, the fields that
/// didn't read). None when the text isn't a settings record at all. The
/// record's top-level `name: value` pieces are tested as written (a trip
/// through `ron::Value` would lose enums and number kinds).
fn settings_from_ron(raw: &str) -> Option<(Settings, Vec<String>)> {
    if let Ok(s) = ron::from_str::<Settings>(raw) {
        return Some((s, Vec::new()));
    }
    let fields = ron_fields(raw)?;
    let mut good = Vec::new();
    let mut bad = Vec::new();
    for (name, piece) in fields {
        if ron::from_str::<Settings>(&format!("({piece})")).is_ok() {
            good.push(piece);
        } else {
            bad.push(name);
        }
    }
    let s = ron::from_str::<Settings>(&format!("({})", good.join(","))).ok()?;
    Some((s, bad))
}

/// The top-level fields of a RON struct `( a: …, b: … )`: (name, "a: …").
fn ron_fields(raw: &str) -> Option<Vec<(String, String)>> {
    let t = raw.trim();
    let body = t.strip_prefix('(')?.strip_suffix(')')?;
    let mut out = Vec::new();
    let (mut depth, mut start, mut in_str, mut esc) = (0i32, 0usize, false, false);
    let push = |piece: &str, out: &mut Vec<(String, String)>| {
        let piece = piece.trim();
        if piece.is_empty() {
            return;
        }
        let name = piece.split(':').next().unwrap_or("").trim().to_string();
        out.push((name, piece.to_string()));
    };
    for (i, c) in body.char_indices() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                push(&body[start..i], &mut out);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(&body[start..], &mut out);
    (depth == 0 && !in_str).then_some(out)
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn custom_ribbon_buttons_get_icons() {
        let old = settings_from_ron("(ribbon_buttons:[(\"openSettings\",\"Set\"),(\"\",\"\")])").unwrap();
        assert!(old.1.is_empty());
        let s = old.0.carry_over();
        assert_eq!(s.ribbon_custom, [RibbonButton { command: "openSettings".into(), icon: "star".into() }]);
        let mut s = s;
        s.ribbon_custom[0].icon = "rocket".into();
        let back = settings_from_ron(&ron::to_string(&s).unwrap()).unwrap().0.carry_over();
        assert_eq!(back.ribbon_custom, s.ribbon_custom, "a chosen icon is kept");
        for i in RIBBON_ICONS {
            assert!(crate::icons_data::ICONS.iter().any(|x| x.0 == i), "{i} can be drawn");
        }
    }

    #[test]
    fn one_bad_field_keeps_the_rest() {
        let mut s = Settings { pairing_name: "Sam".into(), relay_token: "tok".into(), ..Default::default() };
        s.key_overrides.insert("setHat".into(), vec!["F5".into(), "F4".into()]);
        let good = ron::to_string(&s).unwrap();
        assert_eq!(settings_from_ron(&good).unwrap().1, Vec::<String>::new());
        // An Option written without Some(...): eframe alone would reset everything.
        let broken = good.replacen("relay_url:\"\"", "relay_url:42", 1).replacen("custom_styles:[]", "custom_styles:[(id:\"x\",name:\"X\",format:(color:\"C00000\"))]", 1);
        assert!(ron::from_str::<Settings>(&broken).is_err());
        let (back, bad) = settings_from_ron(&broken).unwrap();
        assert_eq!(bad, ["relay_url", "custom_styles"]);
        assert_eq!(back.pairing_name, "Sam");
        assert_eq!(back.relay_token, "tok");
        assert_eq!(back.key_overrides.get("setHat").map(Vec::len), Some(2));
        assert!(back.custom_styles.is_empty());
        assert!(settings_from_ron("not ron at all").is_none());
    }
}

impl App {
    /// Settings → Editing → Custom acronym letters (`buildAcronymPatternsEditor`):
    /// a phrase per row, and its letters to click; the picked letters are
    /// what Alt+F10 / Alt+F11 / Underline Acronym mark when the selection is
    /// exactly that phrase.
    fn acronym_settings(&mut self, ui: &mut egui::Ui) {
        let mut remove = None;
        for (i, p) in self.settings.acronym_patterns.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.add(egui::TextEdit::singleline(&mut p.phrase).hint_text("phrase").desired_width(220.0)).changed() {
                    *p = p.sanitized();
                }
                if ui.small_button("🗑").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let chars: Vec<char> = p.phrase.chars().collect();
                for (k, c) in chars.iter().enumerate() {
                    if c.is_whitespace() {
                        ui.label(" ");
                        continue;
                    }
                    let on = p.chars.contains(&k);
                    if ui.selectable_label(on, RichText::new(c.to_string()).monospace().strong()).clicked() {
                        if on {
                            p.chars.retain(|&x| x != k);
                        } else {
                            p.chars.push(k);
                        }
                        *p = p.sanitized();
                    }
                }
            });
        }
        if let Some(i) = remove {
            self.settings.acronym_patterns.remove(i);
        }
        if ui.small_button("+ Add phrase").clicked() {
            self.settings.acronym_patterns.push(Default::default());
        }
    }
}

impl App {
    /// F11 / Ctrl+Shift+F11 / the ribbon buttons (`highlightOrArmPaintbrush`):
    /// the toggle on a selection; on a bare cursor, arm or put down the brush.
    /// Run a format command across the shadow selection. True when it ran.
    fn on_shadow(&mut self, id: &str) -> bool {
        let strip = self.settings.strip_highlight_on_clear;
        let e = &mut self.tabs[self.active].editor;
        let cell = e.cell_at_caret().is_some();
        if !cell && (!e.sel.is_empty() || e.shadow.matches.is_empty()) {
            return false;
        }
        let kind = match id {
            "setPocket" => Some(Kind::Pocket),
            "setHat" => Some(Kind::Hat),
            "setBlock" => Some(Kind::Block),
            "setTag" => Some(Kind::Tag),
            "setAnalytic" => Some(Kind::Analytic),
            "setUndertag" => Some(Kind::Undertag),
            _ => None,
        };
        if let Some(k) = kind {
            // A cell holds body paragraphs only.
            return cell || e.reapply_on_shadow(k);
        }
        match id {
            "toggleBold" | "toggleItalic" | "toggleStrikethrough" | "toggleSuperscript" | "toggleSubscript" | "applyCite" | "applyUnderline"
            | "applyEmphasis" | "removeEmphasis" | "applyHighlightWhite" | "clearToNormal" | "toggleUnderlineTyping" => e.run_on_shadow(|e| {
                edit_cmd(e, id, strip);
            }),
            "applyHighlight" | "applyShading" => {
                let shading = id == "applyShading";
                let pen = if shading { e.shading_pen.clone() } else { e.highlight_pen.clone() };
                e.run_on_shadow(|e| {
                    e.paint_toggle(shading, pen.as_deref());
                })
            }
            _ => false,
        }
    }

    /// Put a new flashcard's document id into its file now, so the card
    /// finds the file again even if this edit is never saved. Only the id
    /// changes on disk; a file that already has one keeps it.
    fn stamp_doc_id(&mut self, path: &Path, doc_id: &str) {
        let Ok(bytes) = std::fs::read(path) else { return };
        let docx = Format::of(path) == Format::Docx;
        if cardmirror_core::docid::read_doc_id(&bytes, docx).is_some() {
            return;
        }
        let Ok(out) = cardmirror_core::docid::stamp_doc_id(&bytes, docx, doc_id) else { return };
        let tmp = path.with_extension("cm-stamp.tmp");
        if std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, path).is_ok() {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.path.as_deref() == Some(path)) {
                t.disk_base = crate::disk::baseline_of(path, &out);
            }
        }
    }

    /// Settings → Plugins: what's installed (by the desktop app, or loaded
    /// from a file), on / off, load errors, and each plugin's own settings.
    /// The install / update / uninstall confirmations and Browse; what they did
    /// changes the plugin list (and the set of enabled plugins).
    fn plugin_install_dialogs(&mut self, ctx: &egui::Context) {
        let relay = self.settings.relay_url.clone();
        let list = self.plugin_list.clone();
        for o in self.plugin_installer.dialogs(ctx, &relay, &list) {
            // Re-read the folder and reload what is enabled (an update replaces a plugin's code).
            self.plugins_key = None;
            if let crate::plugin_install::Outcome::Uninstalled(id) = o {
                self.settings.plugins_enabled.retain(|x| x != &id);
            }
        }
    }

    fn plugin_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let relay = self.settings.relay_url.clone();
        self.plugin_installer.install_box(ui, &ctx, &relay);
        ui.add_space(4.0);
        let list = self.plugin_list.clone();
        if list.is_empty() {
            ui.label(RichText::new("No plugins installed.").weak());
        }
        let mut remove_file = None;
        for p in &list {
            ui.horizontal(|ui| {
                let mut on = self.settings.plugins_enabled.contains(&p.id);
                let mut label = if p.version.is_empty() { p.name.clone() } else { format!("{} {}", p.name, p.version) };
                if !p.author.is_empty() {
                    label.push_str(&format!(" — {}", p.author));
                }
                if ui.add_enabled(p.incompatible.is_none(), egui::Checkbox::new(&mut on, label)).changed() {
                    if on {
                        self.settings.plugins_enabled.push(p.id.clone());
                    } else {
                        self.settings.plugins_enabled.retain(|x| x != &p.id);
                    }
                }
                if let Some(v) = &p.incompatible {
                    ui.label(RichText::new(format!("needs CardMirror {v}")).small().weak());
                }
                if p.from_file && ui.small_button("Remove").clicked() {
                    remove_file = Some(p.bundle.clone());
                }
                self.plugin_installer.row_buttons(ui, &ctx, p);
            });
            if !p.description.is_empty() {
                ui.label(RichText::new(&p.description).small().weak());
            }
            if let Some(e) = self.plugin_errors.get(&p.id) {
                ui.label(RichText::new(format!("Couldn't load: {e}")).small().color(egui::Color32::from_rgb(0xC0, 0x40, 0x30)));
            }
        }
        if let Some(f) = remove_file {
            let id = format!("file:{}", f.display());
            self.settings.plugin_files.retain(|x| x != &f);
            self.settings.plugins_enabled.retain(|x| x != &id);
        }
        if ui.small_button("Load a plugin bundle from a file…").clicked() {
            if let Some(f) = rfd::FileDialog::new().add_filter("Plugin bundle", &["js"]).pick_file() {
                if !self.settings.plugin_files.contains(&f) {
                    self.settings.plugins_enabled.push(format!("file:{}", f.display()));
                    self.settings.plugin_files.push(f);
                }
            }
        }
        // Each loaded plugin's own settings (`plugin-settings-modal.ts`).
        let Some(host) = self.plugins.as_ref() else { return };
        for r in host.registered() {
            if r.settings.is_empty() {
                continue;
            }
            ui.label(RichText::new(format!("{} settings", r.name)).strong());
            for d in &r.settings {
                let key = d["key"].as_str().unwrap_or("").to_string();
                let label = d["label"].as_str().unwrap_or("");
                let cur = host.setting(&r.id, d);
                let mut new = None;
                match d["type"].as_str().unwrap_or("") {
                    "boolean" => {
                        let mut b = cur.as_bool().unwrap_or(false);
                        if ui.checkbox(&mut b, label).changed() {
                            new = Some(serde_json::json!(b));
                        }
                    }
                    "number" => {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            let mut n = cur.as_f64().unwrap_or(0.0);
                            if ui.add(egui::DragValue::new(&mut n)).changed() {
                                new = Some(serde_json::json!(n));
                            }
                        });
                    }
                    "select" => {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            for o in d["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str()) {
                                if ui.selectable_label(cur.as_str() == Some(o), o).clicked() {
                                    new = Some(serde_json::json!(o));
                                }
                            }
                        });
                    }
                    "text" | "multiline" => {
                        ui.label(label);
                        let mut t = cur.as_str().unwrap_or("").to_string();
                        let w = if d["type"] == "multiline" { egui::TextEdit::multiline(&mut t).desired_rows(3) } else { egui::TextEdit::singleline(&mut t) };
                        if ui.add(w.desired_width(360.0)).changed() {
                            new = Some(serde_json::json!(t));
                        }
                    }
                    _ => {
                        egui::CollapsingHeader::new(label).id_salt((&r.id, &key)).show(ui, |ui| {
                            ui.label(RichText::new(d["body"].as_str().unwrap_or("")).small());
                        });
                    }
                }
                if let Some(desc) = d["description"].as_str() {
                    ui.label(RichText::new(desc).small().weak());
                }
                if let Some(v) = new {
                    host.set_setting(&r.id, &key, v);
                }
            }
        }
    }

    /// Settings → Appearance → Custom ribbon buttons (`ribbonCustomButtons`).
    fn ribbon_button_settings(&mut self, ui: &mut egui::Ui) {
        let plugin_cmds: Vec<(String, String)> = self.plugin_commands().into_iter().map(|c| (c.id, c.label)).collect();
        let list = &mut self.settings.ribbon_custom;
        let mut all: Vec<(String, String)> = crate::keymap::commands().map(|c| (c.0.to_string(), c.1.to_string())).collect();
        all.extend(plugin_cmds);
        all.sort_by_key(|c| c.1.to_lowercase());
        if list.is_empty() {
            ui.label(RichText::new("No custom buttons yet. Add one to place it on the ribbon.").weak());
        }
        let (mut remove, mut swap) = (None, None);
        let n = list.len();
        for (k, b) in list.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.push_id(("ribbon-btn", k), |ui| {
                    icon_picker(ui, &mut b.icon);
                    let shown = all.iter().find(|c| c.0 == b.command).map_or_else(|| format!("{} (unavailable)", b.command), |c| c.1.clone());
                    egui::ComboBox::from_id_salt("command").width(260.0).selected_text(shown).show_ui(ui, |ui| {
                        for (id, label) in &all {
                            ui.selectable_value(&mut b.command, id.clone(), label);
                        }
                    });
                    let mut tool = |icon: &str, tip: &str, on: bool| crate::chrome::icon_btn(ui, icon, 24.0, 24.0, 13.0, false, on).on_hover_text(tip).clicked();
                    if tool("chevron-up", "Move up", k > 0) {
                        swap = Some((k - 1, k));
                    }
                    if tool("chevron-down", "Move down", k + 1 < n) {
                        swap = Some((k, k + 1));
                    }
                    if tool("close", "Remove button", true) {
                        remove = Some(k);
                    }
                });
            });
        }
        if let Some((a, b)) = swap {
            list.swap(a, b);
        }
        if let Some(k) = remove {
            list.remove(k);
        }
        if list.len() < MAX_RIBBON_BUTTONS && ui.small_button("+ Add button").clicked() {
            if let Some(c) = all.first() {
                list.push(RibbonButton { command: c.0.clone(), icon: RIBBON_ICONS[0].into() });
            }
        }
    }

    /// Settings → Editing: Shrink to N pt and your own Shrink protections.
    fn shrink_settings(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        crate::chrome::setting_row(ui, "Shrink to size (points)", Some("The size the Card menu's \"Shrink to N pt\" row shrinks a card's text to (default 4, from 1 to 20). It merges the card's body paragraphs into one, removes every highlight, underline and emphasis from it, shrinks all of the text to this size, and puts a warning line above and below (the two settings below)."), |ui| {
            let mut pt = s.shrink_to_pt.unwrap_or(4.0);
            if ui.add(egui::DragValue::new(&mut pt).range(1.0..=20.0).speed(0.5)).on_hover_text("The size the Card menu's \"Shrink to N pt\" shrinks a card's text to. It merges the card's body paragraphs into one, removes every highlight, underline and emphasis from it, shrinks all of the text to this size, and puts a warning line above and below.").changed() {
                s.shrink_to_pt = Some(pt);
            }
        });
        for (label, field, default) in [
            ("Shrink to size: warning before", &mut s.shrink_to_before, SHRINK_TO_BEFORE),
            ("Shrink to size: warning after", &mut s.shrink_to_after, SHRINK_TO_AFTER),
        ] {
            crate::chrome::setting_row(ui, label, Some("Leave empty for no line. It stays at normal size."), |ui| {
                let mut t = field.clone().unwrap_or_else(|| default.to_string());
                if ui.add(egui::TextEdit::singleline(&mut t).desired_width(260.0)).changed() {
                    *field = Some(t);
                }
            });
        }
        ui.label("Shrink also leaves this text full size (your own rules):");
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
        if ui.small_button("Add rule").clicked() {
            s.shrink_rules.push((String::new(), false));
        }
    }

    /// Verbatim Flow answers (`runSendToFlow` / `runPullFromFlow` / …), and
    /// the overwrite question.
    /// Voice control's news this frame: commands, dictation, messages.
    fn voice_tick(&mut self, ctx: &egui::Context) {
        for act in self.voice.tick(ctx, &mut self.settings.voice) {
            match act {
                crate::voice::Action::Command { raw, verb } => self.voice_command(&raw, verb, ctx),
                crate::voice::Action::Dictation(text) => self.voice_heard(&text, ctx),
                crate::voice::Action::Toast(m) => self.say(m, ctx),
            }
        }
    }

    /// `applyVoiceCommand`: a mark word marks the selection, or with none
    /// arms (or disarms) the pen for the next dictation; the other words run
    /// the same commands as their keys.
    fn voice_command(&mut self, raw: &str, verb: &'static str, ctx: &egui::Context) {
        use crate::voice::Pen;
        let a = self.active;
        let snap = |e: &crate::editor::Editor| (e.changes, e.sel.anchor, e.sel.head);
        let before = snap(&self.tabs[a].editor);
        let empty = self.tabs[a].editor.sel.is_empty();
        let mut echo = raw.to_string();
        let mut ok = true;
        let pen = match verb {
            "line" => Some(Pen::Underline),
            "box" => Some(Pen::Emphasis),
            "glow" => Some(Pen::Highlight),
            _ => None,
        };
        let run = |app: &mut Self, id: &str| {
            app.exec(id, ctx);
            app.tabs.get(a).is_some_and(|t| snap(&t.editor) != before)
        };
        if let Some(p) = pen {
            if !empty {
                ok = run(self, match p {
                    Pen::Underline => "applyUnderline",
                    Pen::Emphasis => "applyEmphasis",
                    Pen::Highlight => "applyHighlight",
                });
            } else {
                let armed = if self.voice.pen == Some(p) { None } else { Some(p) };
                self.voice.pen = armed;
                echo = format!("{raw} — {}", if armed.is_some() { "pen armed" } else { "pen off" });
            }
        } else {
            match verb {
                "bare" if !empty => ok = self.tabs[a].editor.clear_pen_marks(),
                "bare" => self.voice.pen = None,
                "shrink" => ok = run(self, "shrink"),
                "condense" => ok = run(self, "condenseDefault"),
                "chunk" => ok = run(self, "selectCurrentHeading"),
                "ship" => self.exec("sendToSpeechAtEnd", ctx),
                "tag" => ok = run(self, "setTag"),
                "cite" => ok = run(self, "applyCite"),
                "card" => ok = self.tabs[a].editor.insert_empty_card(),
                "return" => self.tabs[a].editor.enter(false),
                "undo" => ok = run(self, "undo"),
                "delete" if empty => ok = false,
                "delete" => self.tabs[a].editor.backspace(false),
                _ => {
                    ok = false;
                    echo = format!("(unknown) {raw}");
                }
            }
        }
        self.voice.echo(echo, ok);
    }

    /// `landDictation`: spoken punctuation, paragraph breaks, sentence
    /// capitals and a joining space, typed through the typing aids with
    /// the armed pen on.
    fn voice_dictation(&mut self, text: &str) {
        let pen = self.voice.pen;
        crate::voice::land(&mut self.tabs[self.active].editor, text, &self.settings.voice.dash_style, pen);
    }

    fn flow_answers(&mut self, ctx: &egui::Context) {
        use crate::flow::Purpose;
        use cardmirror_core::flow::error_message;
        if self.settings.flow_host_on_launch && cfg!(windows) && self.flow.is_none() {
            self.flow.get_or_insert_with(crate::flow::Bridge::new).request(Purpose::Start { silent: true }, false);
        }
        let answers: Vec<(Purpose, serde_json::Value)> = self.flow.as_ref().map(|b| b.rx.try_iter().collect()).unwrap_or_default();
        if self.flow.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        for (purpose, res) in answers {
            let ok = res["ok"].as_bool() == Some(true);
            let err = || error_message(res["error"].as_str().unwrap_or("unknown error"));
            match purpose {
                Purpose::Send(cells) => {
                    if res["needsConfirm"].as_bool() == Some(true) {
                        self.flow_confirm = Some((cells, res["cell"].as_str().unwrap_or("").to_string()));
                    } else if ok {
                        let n = res["written"].as_u64().map_or(cells.len(), |n| n as usize);
                        self.say(format!("Sent {n} {} to Flow.", if n == 1 { "entry" } else { "entries" }), ctx);
                    } else {
                        self.say(err(), ctx);
                    }
                }
                Purpose::Pull => {
                    if !ok {
                        self.say(err(), ctx);
                        continue;
                    }
                    // PowerShell collapses a one-element array to a scalar.
                    let cells: Vec<String> = match &res["cells"] {
                        serde_json::Value::Array(a) => a.iter().map(|c| c.as_str().map_or_else(|| c.to_string(), str::to_string)).collect(),
                        serde_json::Value::Null => Vec::new(),
                        v => vec![v.as_str().map_or_else(|| v.to_string(), str::to_string)],
                    };
                    let cells: Vec<String> = cells.into_iter().filter(|c| !c.trim().is_empty()).collect();
                    if cells.is_empty() {
                        self.say("Select the cells to pull in your Flow first.", ctx);
                        continue;
                    }
                    self.tabs[self.active].editor.paste_plain(&cells.join("\n"));
                    self.say(format!("Pulled {} {} from Flow.", cells.len(), if cells.len() == 1 { "cell" } else { "cells" }), ctx);
                }
                Purpose::Create => {
                    if !ok {
                        self.say(err(), ctx);
                    }
                }
                Purpose::Start { silent } => {
                    if !silent {
                        self.say(if ok { "Flow connection ready.".to_string() } else { err() }, ctx);
                    }
                }
            }
        }
        if let Some((cells, cell)) = self.flow_confirm.clone() {
            let where_ = if cell.is_empty() { String::new() } else { format!(" ({cell})") };
            let answer = crate::chrome::confirm(ctx, "flow-overwrite", "Send to Flow", &format!("There's already text where you're sending{where_}. Overwrite?"), "Overwrite", "Cancel");
            if let Some(yes) = answer {
                self.flow_confirm = None;
                if yes {
                    self.flow.get_or_insert_with(crate::flow::Bridge::new).request(Purpose::Send(cells), true);
                }
                self.refocus_editor = true;
            }
        }
    }

    /// Review → Show in context: open the card's file and select its text.
    fn show_in_context(&mut self, path: &Path, anchor: &cardmirror_core::learn::Anchor, ctx: &egui::Context) {
        if !path.exists() {
            self.say(format!("Couldn't find {}.", path.display()), ctx);
            return;
        }
        self.open_path(path);
        let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) else { return };
        self.active = i;
        let e = &mut self.tabs[i].editor;
        let flat = cardmirror_core::learn::flatten(&e.doc);
        match cardmirror_core::learn::resolve(&flat, anchor) {
            Some((a, b, _)) => {
                e.sel = cardmirror_core::Selection { anchor: a, head: b };
                e.scroll_to_cursor = true;
                self.refocus_editor = true;
            }
            None => self.say("The card's text isn't in this file any more.", ctx),
        }
    }

    fn highlight_or_arm(&mut self, shading: bool, ctx: &egui::Context) {
        let e = &mut self.tabs[self.active].editor;
        let pen = if shading { e.shading_pen.clone() } else { e.highlight_pen.clone() };
        if e.paint_toggle(shading, pen.as_deref()) || !e.sel.is_empty() {
            return;
        }
        self.toggle_paintbrush(shading, ctx);
    }

    fn toggle_paintbrush(&mut self, shading: bool, ctx: &egui::Context) {
        if self.paintbrush == Some(shading) {
            self.paintbrush = None;
            self.status = None;
        } else {
            self.disarm();
            self.paintbrush = Some(shading);
            let strip = if cfg!(target_os = "macos") { "Control" } else { "Alt" };
            let what = if shading { "Background brush" } else { "Highlighter" };
            self.status = Some((format!("{what} on: select text to paint it ({strip} while selecting removes instead). Esc stops."), f64::MAX));
            let _ = ctx;
        }
    }

    /// After the editors drew: paint any finished stroke while the brush is
    /// armed, then put the cursor at its end (Word's "lift the brush").
    fn paint_strokes(&mut self, ctx: &egui::Context) {
        let armed = self.paintbrush;
        for t in &mut self.tabs {
            let Some(strip) = t.editor.paint_stroke.take() else { continue };
            let Some(shading) = armed else { continue };
            if t.editor.sel.is_empty() {
                continue;
            }
            let pen = if strip { None } else if shading { t.editor.shading_pen.clone() } else { t.editor.highlight_pen.clone() };
            t.editor.paint_toggle(shading, pen.as_deref());
            let end = t.editor.sel.to();
            t.editor.sel = cardmirror_core::Selection::caret(end);
        }
        if armed.is_some() && ctx.output(|o| o.cursor_icon == egui::CursorIcon::Text) {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
    }
}
