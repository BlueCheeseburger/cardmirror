//! Search Everything (Ctrl+Shift+Space; `quick-card-search-ui.ts`): one box
//! over quick cards, the cards in your files, the dropzone, commands,
//! settings and files. No prefix blends them; a one-letter prefix and a
//! space narrows to one source (`e` / `q` my cards, `d` dropzone, `c`
//! commands, `s` settings, `f` files, `w` other windows, `/` browse the
//! search folders).
//! Results show 50 at a time.

use std::path::{Path, PathBuf};

use std::collections::HashMap;

use cardmirror_core::authorsearch::{self, AuthorRow, Role};
use cardmirror_core::logos::LogosResult;
use cardmirror_core::search::{self, FileEntry, FlowFile, TaglineRow};
use cardmirror_core::{Doc, Para};
use eframe::egui::{self, Key};

use crate::chrome::Probed;
use crate::display::Display;
use crate::editor::{Editor, RichClipboard};
use crate::settings_meta::SEARCH;

mod view;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    New,
    Open,
    Save,
    SaveAs,
    SaveSend,
    SaveRead,
    SaveMarked,
    SaveStarred,
    Print,
    Reload,
    Recover,
    Compare,
    Downfile,
    Clean,
    CloseTab,
    Settings,
    AddQuickCard,
    AddQuickCardFromFile,
    QuickCards,
    ManageQuickCards,
    InsertFootnote,
    InsertEndnote,
    LinkedCopyFromFile,
    RefreshLinkedCopies,
    ReadMode,
    ReadingView,
    Timer,
    AutoScroll,
    SendToSpeech,
    Find,
    Outline,
    Panes,
    DarkMode,
    CardNumbering,
    Comments,
    Dropzone,
    MarkCard,
    CopyPreviousCite,
    ExtractCard,
    ExtractUndertag,
    LockHighlighting,
    ConvertAnalytics,
    FixFormattingGaps,
    SelectSimilar,
    CreateFlashcard,
    ManageFlashcards,
    /// Any key-table command, by id.
    Run(&'static str),
    RemoveHyperlinks,
    LinkUrls,
    RebuildIndex,
    SendToStarred,
    SendToRecipient,
    OpenInbox,
    InsertLatestReceived,
}

/// (command, label, key-table id for its shortcut, extra search words).
pub const COMMANDS: &[(Cmd, &str, &str, &str)] = &[
    (Cmd::New, "New Document", "newDocument", "blank"),
    (Cmd::Open, "Open…", "openFile", "file"),
    (Cmd::Save, "Save", "save", ""),
    (Cmd::SaveAs, "Save As…", "saveAs", "copy format"),
    (Cmd::SaveSend, "Save Send Doc", "saveSendDoc", "send"),
    (Cmd::SaveRead, "Save Read Doc", "saveReadDoc", ""),
    (Cmd::SaveMarked, "Save Marked Cards", "saveMarkedCards", "marked"),
    (Cmd::SaveStarred, "Save Starred Doc", "saveStarredDoc", "stars"),
    (Cmd::Print, "Print…", "printDocument", "pdf"),
    (Cmd::Reload, "Reload From Disk", "reloadFromDisk", "refresh revert"),
    (Cmd::Recover, "Recover Previous Version", "recoverPreviousVersion", "history versions backup"),
    (Cmd::Compare, "Compare Documents", "", "diff merge"),
    (Cmd::Downfile, "Downfile…", "openDownfile", "compare files merge canon canon file diff sync from canon update my copy"),
    (Cmd::Clean, "Clean .docx Files", "", "stylepox styles"),
    (Cmd::CloseTab, "Close Tab", "closeDocOrWindow", ""),
    (Cmd::Settings, "Settings", "openSettings", "preferences options"),
    (Cmd::AddQuickCard, "Add Quick Card", "addQuickCard", ""),
    (Cmd::AddQuickCardFromFile, "Add Quick Card from File", "addQuickCardFromFile", ""),
    (Cmd::QuickCards, "Quick Cards (with tags)", "", "search"),
    (Cmd::ManageQuickCards, "Manage Quick Cards", "manageQuickCards", ""),
    (Cmd::InsertFootnote, "Insert Footnote", "insertFootnote", "note"),
    (Cmd::InsertEndnote, "Insert Endnote", "", "note"),
    (Cmd::LinkedCopyFromFile, "Insert Linked Copy from a File", "insertLiveZone", "transclusion"),
    (Cmd::RefreshLinkedCopies, "Refresh All Linked Copies", "refreshAllLiveZones", "transclusion"),
    (Cmd::ReadMode, "Read Mode", "toggleReadMode", "dim"),
    (Cmd::ReadingView, "Reading View", "toggleReaderView", "paged columns"),
    (Cmd::Timer, "Timer", "timerToggleVisible", "speech prep clock"),
    (Cmd::AutoScroll, "Auto-Scroll", "toggleAutoScroll", "teleprompter"),
    (Cmd::SendToSpeech, "Send to Speech", "sendToSpeechAtCursor", "speech doc"),
    (Cmd::Find, "Find and Replace", "openFindReplace", "search"),
    (Cmd::Outline, "Show / Hide Outline", "toggleNavPane", "navigation"),
    (Cmd::Panes, "Three-Pane Workspace", "", "slots"),
    (Cmd::DarkMode, "Cycle Theme", "", "theme light dark system mode"),
    (Cmd::CardNumbering, "Show Card Numbering", "", "numbers"),
    (Cmd::Comments, "Show Comments", "toggleCommentsVisible", "sidebar"),
    (Cmd::Dropzone, "Dropzone Shelf", "", "parked"),
    (Cmd::MarkCard, "Mark Card", "markCards", "reading marker"),
    (Cmd::CopyPreviousCite, "Copy Previous Cite", "copyPreviousCite", ""),
    (Cmd::ExtractCard, "Extract Card", "extractCard", ""),
    (Cmd::ExtractUndertag, "Extract Undertag", "extractUndertag", ""),
    (Cmd::LockHighlighting, "Lock Highlighting", "lockHighlighting", ""),
    (Cmd::ConvertAnalytics, "Convert Analytics to Tags", "convertAnalyticsToTags", ""),
    (Cmd::FixFormattingGaps, "Fix Formatting Gaps", "fixFormattingGaps", ""),
    (Cmd::SelectSimilar, "Select Similar Formatting", "selectSimilar", "shadow matches same format"),
    (Cmd::CreateFlashcard, "Create Flashcard From Selection", "createFlashcard", "learn study review"),
    (Cmd::ManageFlashcards, "Manage Flashcards", "manageFlashcards", "learn study review deck"),
    (Cmd::Run("switchWindow"), "Switch Window", "switchWindow", "alt tab go to window jump to window other window window switcher next window"),
    (Cmd::Run("minimizeWindow"), "Minimize Window", "minimizeWindow", "minimize hide window window menu"),
    (Cmd::Run("newWindow"), "New Window", "newWindow", "new view second view split view open another view of this document duplicate window"),
    (Cmd::Run("goHome"), "Go to Home Screen", "goHome", "start screen welcome screen dashboard"),
    (Cmd::Run("saveWorkspace"), "Save Current Layout", "saveWorkspace", "save workspace save layout save session save open documents remember open documents"),
    (Cmd::Run("reopenWorkspace"), "Reopen Last Workspace", "reopenWorkspace", "restore session reopen session open previous session reopen last session restore workspace"),
    (Cmd::Run("arrangeWindows"), "Arrange Windows", "arrangeWindows", "window arranger arrange for speech tile windows speech doc side by side split screen organize windows"),
    (Cmd::Run("moveWindowLeft"), "Move Window Left", "moveWindowLeft", "snap left window left win left tile left move left"),
    (Cmd::Run("moveWindowRight"), "Move Window Right", "moveWindowRight", "snap right window right win right tile right move right"),
    (Cmd::Run("moveWindowUp"), "Move Window Up", "moveWindowUp", "snap up window up win up tile up move up"),
    (Cmd::Run("moveWindowDown"), "Move Window Down", "moveWindowDown", "snap down window down win down tile down move down"),
    (Cmd::Run("windowLeftHalf"), "Window: Left Half", "windowLeftHalf", "snap window left half half left tile window"),
    (Cmd::Run("windowRightHalf"), "Window: Right Half", "windowRightHalf", "snap window right half half right tile window"),
    (Cmd::Run("windowTopLeft"), "Window: Top Left Corner", "windowTopLeft", "snap window top left corner quarter upper left"),
    (Cmd::Run("windowTopRight"), "Window: Top Right Corner", "windowTopRight", "snap window top right corner quarter upper right"),
    (Cmd::Run("windowBottomLeft"), "Window: Bottom Left Corner", "windowBottomLeft", "snap window bottom left corner quarter lower left"),
    (Cmd::Run("windowBottomRight"), "Window: Bottom Right Corner", "windowBottomRight", "snap window bottom right corner quarter lower right"),
    (Cmd::Run("windowLeftThird"), "Window: Left Third", "windowLeftThird", "snap window left third third thirds"),
    (Cmd::Run("windowMiddleThird"), "Window: Middle Third", "windowMiddleThird", "snap window middle third center third centre third third thirds"),
    (Cmd::Run("windowRightThird"), "Window: Right Third", "windowRightThird", "snap window right third third thirds"),
    (Cmd::Run("windowLeftTwoThirds"), "Window: Left Two Thirds", "windowLeftTwoThirds", "snap window left two thirds two thirds thirds"),
    (Cmd::Run("windowRightTwoThirds"), "Window: Right Two Thirds", "windowRightTwoThirds", "snap window right two thirds two thirds thirds"),
    (Cmd::Run("windowTopLeftSixth"), "Window: Top Left Sixth", "windowTopLeftSixth", "snap window top left sixth sixth sixths"),
    (Cmd::Run("windowTopMiddleSixth"), "Window: Top Middle Sixth", "windowTopMiddleSixth", "snap window top middle sixth top center sixth sixth sixths"),
    (Cmd::Run("windowTopRightSixth"), "Window: Top Right Sixth", "windowTopRightSixth", "snap window top right sixth sixth sixths"),
    (Cmd::Run("windowBottomLeftSixth"), "Window: Bottom Left Sixth", "windowBottomLeftSixth", "snap window bottom left sixth sixth sixths"),
    (Cmd::Run("windowBottomMiddleSixth"), "Window: Bottom Middle Sixth", "windowBottomMiddleSixth", "snap window bottom middle sixth bottom center sixth sixth sixths"),
    (Cmd::Run("windowBottomRightSixth"), "Window: Bottom Right Sixth", "windowBottomRightSixth", "snap window bottom right sixth sixth sixths"),
    (Cmd::Run("maximizeWindow"), "Maximize Window", "maximizeWindow", "maximize maximise full size zoom window fill screen"),
    (Cmd::Run("restoreWindow"), "Restore Window Size", "restoreWindow", "restore unmaximize unsnap un-snap previous size free window"),
    (Cmd::Run("shrinkToSize"), "Shrink to Size With Warnings", "shrinkToSize", "shrink to 4 pt tiny text condensed none omitted"),
    (Cmd::Run("shrinkAll"), "Shrink All", "shrinkAll", "shrink document whole doc everything"),
    (Cmd::Run("condenseAndShrink"), "Condense With Warning and Shrink", "condenseAndShrink", "fast condense"),
    (Cmd::Run("sendToFlowColumn"), "Send to Flow (one cell per line)", "sendToFlowColumn", "verbatim flow excel"),
    (Cmd::Run("sendToFlowCell"), "Send to Flow (single cell)", "sendToFlowCell", "verbatim flow excel"),
    (Cmd::Run("sendHeadingsToFlowColumn"), "Send Headings to Flow (one cell per line)", "sendHeadingsToFlowColumn", "verbatim flow excel tags"),
    (Cmd::Run("sendHeadingsToFlowCell"), "Send Headings to Flow (single cell)", "sendHeadingsToFlowCell", "verbatim flow excel tags"),
    (Cmd::Run("pullFromFlow"), "Pull Selection from Flow", "pullFromFlow", "verbatim flow excel"),
    (Cmd::Run("createFlow"), "Create New Flow", "createFlow", "verbatim flow excel"),
    (Cmd::Run("startFlowHost"), "Start Flow Connection", "startFlowHost", "verbatim flow excel warm"),
    (Cmd::Run("toggleVoice"), "Toggle voice control", "toggleVoice", "voice speech microphone dictation dictate talk"),
    (Cmd::Run("calibrateVoice"), "Calibrate voice control…", "calibrateVoice", "voice microphone train calibration"),
    (Cmd::Run("pasteCondensed"), "Paste and Destructively Condense", "pasteCondensed", "paste condense"),
    (Cmd::RemoveHyperlinks, "Remove Hyperlinks", "removeHyperlinks", "links"),
    (Cmd::LinkUrls, "Link URLs", "linkUrls", "links"),
    (Cmd::RebuildIndex, "Rebuild File Search Index", "refreshFileSearchIndex", "refresh files cards"),
    (Cmd::SendToStarred, "Send to Starred", "sendToStarred", "share card recipient"),
    (Cmd::SendToRecipient, "Send to Recipient", "sendToRecipient", "share card"),
    (Cmd::OpenInbox, "Open Inbox", "openInbox", "received cards"),
    (Cmd::InsertLatestReceived, "Insert Latest Received Card", "insertReceivedAtCursor", "receive"),
];

/// An author search's groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    Responses,
    By,
    Logos,
}

#[derive(Clone, Debug)]
enum Row {
    Quick(usize, Option<String>),
    /// A card in the user's files; `true` when it is in an excluded folder.
    FileCard(TaglineRow, bool),
    Dropzone(u64),
    Command(Cmd),
    /// A custom style's "Style: …" command (its id).
    Style(String),
    /// A plugin command (its id).
    Plugin(String),
    /// A Settings tab or one of the dialog's own sections: name, right-hand text, section.
    SettingsTab(String, String, &'static str),
    /// A setting, by the desktop's key.
    Setting(&'static str),
    /// "Toggle …" / "Cycle …" a setting in place.
    Flip(&'static str),
    /// A file; whether it is pinned, and whether it is in an excluded folder.
    File(FileEntry, bool, bool),
    Flow(FlowFile),
    /// A folder or file while browsing, and where it sits below the folder shown.
    Folder(PathBuf, String),
    /// "Show N results from excluded folders" (cards, how many).
    ExcludedToggle(bool, usize),
    /// Another window (its id), from the `w` source.
    Window(u64),
    /// A Logos card (from the web); inserted after it is fetched.
    Logos(LogosResult),
    /// Search Logos for this: name, right-hand text, query, and whether it
    /// looks for an author's own cards and lists them in place.
    LogosSearch(String, &'static str, String, bool),
    /// An author-search result: a card by them, or a heading answering them.
    Author(AuthorRow, String),
    /// An author-search group's heading: name, how many, right-hand text.
    AuthorGroup(Group, String, usize, &'static str),
    /// Inside a file: an outline row (index, foldable, folded).
    Outline(usize, bool, bool),
    /// Inside a file: a search hit (index into the objects).
    Object(usize),
}

struct Item {
    /// A heading drawn above the row.
    section: Option<String>,
    row: Row,
}

impl From<Row> for Item {
    fn from(row: Row) -> Self {
        Item { section: None, row }
    }
}

/// What a header is being picked for (`pickFileOnly`): the bar then lists
/// files and folders only, and a file is something to look inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    LinkedCopy,
    QuickCard,
}

/// What the app should do with a pick.
pub enum Action {
    None,
    Close,
    /// Insert these paragraphs (at the cursor, or the end of the document).
    Insert { paras: Vec<Para>, at_end: bool },
    /// A quick card, by its place in the list (one kept in a file is read first).
    Quick(usize, bool),
    Run(Cmd),
    /// Run a custom style (its id).
    RunStyle(String),
    /// Run a plugin command (its id).
    RunPlugin(String),
    OpenSettings(&'static str),
    /// Open Settings at one setting (its section and its title).
    OpenSetting(&'static str, &'static str),
    /// Flip or cycle a setting (the desktop's key).
    FlipSetting(&'static str),
    OpenFile(PathBuf),
    OpenFlow(PathBuf),
    TogglePin(PathBuf),
    Exclude(PathBuf),
    /// A header chosen in a file: its paragraph.
    Picked(Pick, PathBuf, usize),
    Toast(String),
    /// Bring this window to the front (restoring it if minimized).
    FocusWindow(u64),
    /// Fetch this Logos card and insert it (id, at the end of the document).
    Logos(String, bool),
}

/// Another window, for the `w` source (`WindowListEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRow {
    pub id: u64,
    pub label: String,
    /// The window's OS title (its name, else "<doc> — CardMirror").
    pub title: String,
    pub speech: bool,
    pub minimized: bool,
}

/// A window's row label (`windowLabel`): its saved documents' names, else
/// its title without the app suffix (a blank or home window is untitled).
pub fn window_list_label(doc_names: &[String], title: &str) -> String {
    if !doc_names.is_empty() {
        return doc_names.join(" · ");
    }
    let t = title.trim();
    let t = t.strip_suffix("CardMirror").map(|r| r.trim_end().trim_end_matches('—').trim()).unwrap_or(t);
    if t.is_empty() { "Untitled window".into() } else { t.to_string() }
}

/// `searchWindowSource`: every query word must be in the label or title; the
/// order is the one given (most recently focused first).
pub fn search_windows(windows: &[WindowRow], query: &str) -> Vec<u64> {
    let tokens: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    windows
        .iter()
        .filter(|w| {
            let hay = format!("{} {}", w.label, w.title).to_lowercase();
            tokens.iter().all(|t| hay.contains(t))
        })
        .map(|w| w.id)
        .collect()
}

pub struct Sources<'a> {
    pub quick: &'a [crate::quick_cards::QuickCard],
    /// Quick cards need one of these tags, lower case (none = all).
    pub active_tags: &'a [String],
    pub dropzone: Option<&'a crate::dropzone::Dropzone>,
    pub index: &'a crate::file_index::FileIndex,
    pub alphabetical: bool,
    /// The active document's folder (`/c`).
    pub doc_dir: Option<PathBuf>,
    /// Settings → Keyboard, for the shortcuts shown beside commands.
    pub key_overrides: &'a HashMap<String, Vec<String>>,
    pub custom_styles: &'a [cardmirror_core::custom_styles::CustomStyle],
    /// Loaded plugins' commands: (id, label, keywords, default keys).
    pub plugin_commands: &'a [crate::plugins::Command],
    /// Every other window, most recently focused first (`w`).
    pub windows: &'a [WindowRow],
    /// Author search's attack words.
    pub attack_words: &'a [String],
    /// Searching inside a file (Tab): the kinds searched (pocket, hat, block, tag, cite, analytic) and the depth the outline opens to.
    pub dive_kinds: &'a [String],
    pub dive_depth: u8,
    /// Folder priorities for file results.
    pub highest: &'a [String],
    pub preferred: &'a [String],
    /// Files kept at the top of the `f` list.
    pub pins: &'a [String],
    /// The settings this edition has: (key, Settings section, value now).
    pub settings: &'a [(&'static str, &'static str, Probed)],
    /// Settings' tabs, with the section each one opens on.
    pub tabs: &'a [(&'static str, &'static str)],
    pub tab_of: fn(&str) -> &'static str,
    pub pasted: &'a dyn Fn(&str) -> Option<PathBuf>,
}

#[derive(Default)]
struct Found {
    items: Vec<Item>,
    empty: String,
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    selected: usize,
    shown: usize,
    focus: bool,
    preview: Option<(String, String, Editor, Vec<Para>)>,
    /// `/` browsing: the folder being shown (None: the search folders).
    browse_dir: Option<PathBuf>,
    /// Switch Window pressed again while open: rows to move the highlight by.
    step_by: i32,
    /// Inside one file (Tab on a file): its outline and searchable objects.
    in_file: Option<InFile>,
    /// The Logos source (`g`, `e g`, and after your own cards on `e`).
    pub logos: crate::logos::State,
    pub pick: Option<Pick>,
    /// The search last run, and what it answered.
    found: Found,
    found_for: u64,
    last_query: String,
    /// The excluded folders' lists opened for this query (files, cards).
    excluded_open: [bool; 2],
    /// Author groups folded shut, and whether their Logos cards were asked for.
    closed: Vec<Group>,
    author_logos: bool,
    /// A file asked to be excluded, waiting for a yes.
    excluding: Option<(PathBuf, String)>,
    /// When the bar opened (its blue ring fades out).
    opened_at: Option<f64>,
    scroll: f32,
    reveal: bool,
}

/// A file opened for searching inside (`f` → Tab).
struct InFile {
    path: PathBuf,
    name: String,
    doc: Doc,
    /// Every heading, in order (the outline browse).
    outline: Vec<Head>,
    /// The searchable objects of the enabled kinds, in document order.
    objects: Vec<Obj>,
    /// Outline rows folded shut.
    collapsed: std::collections::HashSet<usize>,
    /// The query before diving, put back on Esc.
    saved_query: String,
}

struct Head {
    level: u8,
    kind: &'static str,
    label: String,
    range: std::ops::Range<usize>,
}

struct Obj {
    kind: &'static str,
    label: String,
    cite: String,
    /// The outline row it belongs to.
    outline: usize,
    range: std::ops::Range<usize>,
}

fn kind_word(k: cardmirror_core::Kind) -> &'static str {
    use cardmirror_core::Kind::*;
    match k {
        Pocket => "pocket",
        Hat => "hat",
        Block => "block",
        Tag => "tag",
        _ => "analytic",
    }
}

/// `extractFile`: the outline and the objects of the enabled kinds. A tag is
/// found by its label or its card's cite; `cite` adds a row per cite.
fn extract_file(doc: &Doc, kinds: &[String]) -> (Vec<Head>, Vec<Obj>) {
    let on = |k: &str| kinds.iter().any(|x| x == k);
    let rec = search::extract_taglines(doc);
    let mut cites = rec.cites.iter();
    let (mut outline, mut objects) = (Vec::new(), Vec::new());
    for (i, p) in doc.paras.iter().enumerate() {
        let Some(level) = p.kind.outline_level() else { continue };
        let label = p.text().replace('\u{FFFC}', "").trim().to_string();
        let kind = kind_word(p.kind);
        let range = doc.section_range(i);
        let cite = if p.kind == cardmirror_core::Kind::Tag { cites.next().cloned().unwrap_or_default() } else { String::new() };
        outline.push(Head { level, kind, label: label.clone(), range: range.clone() });
        let at = outline.len() - 1;
        if on(kind) && !label.is_empty() {
            objects.push(Obj { kind, label: label.clone(), cite: cite.clone(), outline: at, range: range.clone() });
        }
        if on("cite") && !cite.is_empty() {
            objects.push(Obj { kind: "cite", label: cite.clone(), cite: String::new(), outline: at, range });
        }
    }
    (outline, objects)
}

impl InFile {
    /// Outline rows not hidden by a folded heading: (index, foldable, folded).
    fn visible(&self) -> Vec<(usize, bool, bool)> {
        let mut out = Vec::new();
        let mut hide_below: Option<u8> = None;
        for (i, e) in self.outline.iter().enumerate() {
            if hide_below.is_some_and(|l| e.level <= l) {
                hide_below = None;
            }
            if hide_below.is_some() {
                continue;
            }
            let foldable = e.level <= 3 && self.outline.get(i + 1).is_some_and(|n| n.level > e.level);
            let folded = self.collapsed.contains(&i);
            out.push((i, foldable, folded));
            if foldable && folded {
                hide_below = Some(e.level);
            }
        }
        out
    }
}

/// Results drawn per page.
const PAGE: usize = 50;
/// Most files or cards listed from excluded folders (the row counts them all).
const EXCLUDED_LIMIT: usize = 200;
const PLACEHOLDER: &str = "Search\u{2026}";
const PICK_PLACEHOLDER: &str = "Find a file, then pick a header\u{2026}";

fn load_file_card(r: &TaglineRow) -> Result<Vec<Para>, String> {
    let bytes = std::fs::read(&r.path).map_err(|e| e.to_string())?;
    let doc: Doc = if r.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        cardmirror_core::import_docx(&bytes).map_err(|e| e.to_string())?.0
    } else {
        cardmirror_core::parse_native(&bytes).map_err(|e| e.to_string())?.doc
    };
    let range = search::find_card(&doc, r.ord, &r.text).ok_or("that card is no longer in the file")?;
    Ok(doc.paras[range].to_vec())
}

/// `label`'s rank for a query: where its first word sits (a match only in
/// the extra words comes last), then by name. None when a word is missing.
fn word_rank(label: &str, extra: &str, tokens: &[String]) -> Option<usize> {
    let l = label.to_lowercase();
    let hay = format!("{l} {}", extra.to_lowercase());
    tokens.iter().all(|t| hay.contains(t.as_str())).then(|| tokens.first().map_or(0, |t| l.find(t.as_str()).unwrap_or(usize::MAX)))
}

/// Words that find a command whose label has another word of the same group.
const SYNONYMS: [&[&str]; 2] = [&["fix", "repair", "restore"], &["delete", "remove"]];

fn ranked<T>(items: impl Iterator<Item = (T, String, String)>, tokens: &[String]) -> Vec<T> {
    let mut v: Vec<(usize, String, T)> = items.filter_map(|(t, label, extra)| word_rank(&label, &extra, tokens).map(|r| (r, label.to_lowercase(), t))).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().map(|x| x.2).collect()
}

/// "de la cruz" → "De La Cruz".
pub fn display_name(words: &[String]) -> String {
    let mut up = true;
    words
        .join(" ")
        .chars()
        .map(|c| {
            let o = if up { c.to_uppercase().next().unwrap_or(c) } else { c };
            up = c == ' ' || c == '-';
            o
        })
        .collect()
}

/// The folder part of a path inside a search folder.
fn dir_name(rel: &str) -> String {
    rel.rfind(['/', '\\']).map_or(String::new(), |i| rel[..i].to_string())
}

impl Palette {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.browse_dir = None;
        self.focus = true;
        self.selected = 0;
        self.shown = PAGE;
        self.step_by = 0;
        self.in_file = None;
        self.pick = None;
        self.found_for = 0;
        self.opened_at = None;
        self.scroll = 0.0;
    }

    /// Open on the `w` source (Switch Window).
    pub fn show_windows(&mut self) {
        self.show();
        self.query = "w ".into();
    }

    /// Open on a search already typed.
    pub fn show_query(&mut self, query: &str) {
        self.show();
        self.query = query.into();
    }

    /// Open to find a file and choose a header in it.
    pub fn show_pick(&mut self, pick: Pick) {
        self.show();
        self.pick = Some(pick);
    }

    /// Whether the bar is open on the `w` source (`isInWindowMode`).
    pub fn in_window_mode(&self) -> bool {
        self.open && self.pick.is_none() && self.query.trim_start().split_once(' ').map_or(self.query.trim_start() == "w", |(p, _)| p == "w")
    }

    /// Move the highlight (wrapping) the next time it is drawn.
    pub fn step(&mut self, by: i32) {
        self.step_by += by;
    }

    /// The bar's text as its one-letter source and the words after it.
    fn prefix(&self) -> (&'static str, &str) {
        if self.pick.is_some() && !self.query.starts_with('/') {
            return ("f", self.query.trim());
        }
        let q = self.query.as_str();
        if q.eq_ignore_ascii_case("/") || q.eq_ignore_ascii_case("/c") {
            return ("pending", "");
        }
        for p in ["/c", "/", "q", "d", "c", "s", "f", "g", "w", "e"] {
            if let Some(r) = q.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| &q[p.len()..]) {
                if r.starts_with(char::is_whitespace) {
                    // "e g " is the Logos search with nothing typed yet.
                    return (p, if p == "e" { r.trim_start() } else { r.trim() });
                }
            }
        }
        ("", q.trim())
    }

    fn browsing(&self) -> bool {
        self.in_file.is_none() && matches!(self.prefix().0, "/" | "/c")
    }

    /// The query the Logos source should be answering, if the bar is on it:
    /// `g text`, `e g text`, `e text` (your own cards first, Logos after), or
    /// an author whose Logos cards were asked for.
    fn logos_query(&self) -> Option<String> {
        if self.in_file.is_some() {
            return None;
        }
        let (prefix, rest) = self.prefix();
        match prefix {
            "g" => Some(rest.to_string()),
            "e" => match evidence_sub(rest) {
                Some((None, q)) | Some((Some('g'), q)) => Some(q.to_string()),
                Some((Some('a'), q)) if self.author_logos => authorsearch::parse_author_query(q).map(|a| a.words.join(" ")),
                _ => None,
            },
            _ => None,
        }
        .filter(|s| !s.trim().is_empty())
    }

    fn logos_rows(&self, query: &str, empty: &mut String) -> Vec<Item> {
        use crate::logos::Answer;
        match self.logos.answer(query) {
            Answer::Rows(rows) => {
                *empty = "No matching cards on Logos.".into();
                rows.iter().cloned().map(|r| Row::Logos(r).into()).collect()
            }
            Answer::Searching => {
                *empty = "Searching Logos\u{2026}".into();
                Vec::new()
            }
            Answer::Failed(m) => {
                *empty = format!("Couldn't reach Logos: {m}");
                Vec::new()
            }
        }
    }

    /// What the search depends on: it runs again when this changes.
    fn search_key(&self, src: &Sources) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.query, &self.browse_dir, self.excluded_open, &self.closed, self.author_logos, self.logos.rev, self.pick.is_some()).hash(&mut h);
        src.index.data.lock().map(|d| d.rev).unwrap_or(0).hash(&mut h);
        (src.quick.len(), src.active_tags, src.dropzone.map(|d| d.items.len()), src.pins, src.windows.iter().map(|w| w.id).collect::<Vec<_>>()).hash(&mut h);
        for (k, _, v) in src.settings {
            (k, format!("{v:?}")).hash(&mut h);
        }
        if let Some(f) = &self.in_file {
            let mut c: Vec<_> = f.collapsed.iter().collect();
            c.sort();
            (&f.path, c).hash(&mut h);
        }
        h.finish().max(1)
    }

    fn search(&self, src: &Sources) -> Found {
        if let Some(f) = &self.in_file {
            let q = self.query.trim();
            if q.is_empty() {
                return Found { items: f.visible().into_iter().map(|(i, fo, fd)| Row::Outline(i, fo, fd).into()).collect(), empty: "No headings in this file.".into() };
            }
            let items: Vec<usize> = (0..f.objects.len()).collect();
            let items = search::rank(&items, q, |&i| f.objects[i].label.to_lowercase(), |&i| f.objects[i].cite.to_lowercase(), |_, _| std::cmp::Ordering::Equal).into_iter().map(|i| Row::Object(i).into()).collect();
            return Found { items, empty: if f.objects.is_empty() { "No searchable objects in this file." } else { "No matching objects in this file." }.into() };
        }
        let (prefix, query) = self.prefix();
        let tokens = search::tokenize_query(query);
        let data = src.index.data.lock().ok();
        let Some(d) = data.as_deref() else { return Found::default() };
        let no_roots = d.scope.roots.is_empty();

        let quick = |q: &str| -> Vec<Item> { crate::quick_cards::search(src.quick, q, src.active_tags).into_iter().map(|r| Row::Quick(r.index, r.snippet).into()).collect() };
        let dz = |q: &str| -> Vec<Item> {
            let t = search::tokenize_query(q);
            let Some(d) = src.dropzone else { return Vec::new() };
            d.items.iter().rev().filter(|i| t.iter().all(|t| i.label.to_lowercase().contains(t.as_str()))).map(|i| Row::Dropzone(i.id).into()).collect()
        };
        let cmds = || -> Vec<Item> {
            let known: std::collections::HashSet<&str> = COMMANDS.iter().map(|c| c.2).collect();
            let synonyms = |label: &str, words: &str| -> String {
                let l = label.to_lowercase();
                let mut w = words.to_string();
                for g in SYNONYMS.iter().filter(|g| g.iter().any(|x| l.contains(x))) {
                    w.push(' ');
                    w.push_str(&g.join(" "));
                }
                w
            };
            let all = COMMANDS
                .iter()
                .map(|c| (Row::Command(c.0), c.1.to_string(), synonyms(c.1, c.3)))
                .chain(crate::keymap::commands().filter(|c| !known.contains(c.0) && (c.0 != "exportRoundModeLog" || crate::round::active()) && !c.0.starts_with("custom-style.")).map(|c| (Row::Command(Cmd::Run(c.0)), c.1.to_string(), {
                    let more = crate::aliases::of(c.0).join(" ");
                    synonyms(c.1, &format!("{} {more}", c.2))
                })))
                .chain(src.custom_styles.iter().map(|s| (Row::Style(s.id.clone()), format!("Style: {}", s.name), "custom style format".to_string())))
                .chain(src.plugin_commands.iter().map(|c| (Row::Plugin(c.id.clone()), c.label.clone(), c.keywords.join(" "))));
            ranked(all, &tokens).into_iter().map(Item::from).collect()
        };
        let meta = |key: &str| SEARCH.iter().find(|m| m.0 == key);
        // "Toggle …" rows first, then "Cycle …", as the desktop lists them.
        let flips = || -> Vec<Item> {
            let of = |cycle: bool| {
                let all = src.settings.iter().filter(move |s| matches!(s.2, Probed::Choice(..)) == cycle && s.2 != Probed::Other).filter_map(|s| {
                    let m = meta(s.0).filter(|m| !m.2.is_empty())?;
                    let words = if cycle { format!("cycle {} {}", m.1, m.3) } else { format!("toggle {} on off enable disable {}", m.1, m.3) };
                    // Ranked by the setting's own name.
                    Some((Row::Flip(s.0), crate::settings_meta::meta(s.0).0.to_string(), words))
                });
                ranked(all, &tokens)
            };
            of(false).into_iter().chain(of(true)).map(Item::from).collect()
        };
        let sets = || -> Vec<Item> {
            let mut v: Vec<Item> = Vec::new();
            let q = tokens.join(" ");
            let mut extra = |keys: &[&str], name: String, side: &str, at: &'static str| {
                if !q.is_empty() && keys.iter().any(|k| k.starts_with(&q) || q.starts_with(k)) {
                    v.push(Row::SettingsTab(name, side.into(), at).into());
                }
            };
            let app = format!("CardMirror Native {}", crate::app::APP_VERSION);
            extra(&["keyboard macros", "keyboard macro", "macro", "macros", "snippet", "text expansion"], "Keyboard macros".into(), "Keyboard", "Keyboard");
            extra(&["update", "updates", "check for updates", "upgrade"], app.clone(), "Check for updates", "Updates");
            extra(&["cardmirror native", "native", "go back to cardmirror", "switch", "electron"], app.clone(), "CardMirror Native", "Go back to CardMirror");
            extra(&["version", "about this install", "about", "release"], app, "About this install", "Updates");
            v.extend(src.tabs.iter().filter(|t| tokens.iter().all(|w| t.0.to_lowercase().contains(w.as_str()))).map(|t| Row::SettingsTab(t.0.into(), "Section".into(), t.1).into()));
            let all = src.settings.iter().filter_map(|s| meta(s.0).map(|m| (Row::Setting(s.0), crate::settings_meta::meta(s.0).0.to_string(), m.3.to_string())));
            v.extend(ranked(all, &tokens).into_iter().map(Item::from));
            v
        };
        let pinned = |f: &FileEntry| src.pins.iter().any(|p| Path::new(p) == f.path);
        let files = |pins_first: bool| -> Vec<Item> {
            let v = search::search_files_by_priority(&d.files, query, src.alphabetical, src.highest, src.preferred);
            let (a, b): (Vec<_>, Vec<_>) = v.into_iter().map(|f| (pinned(&f), f)).partition(|x| pins_first && x.0);
            a.into_iter().chain(b).map(|(p, f)| Row::File(f, p, false).into()).collect()
        };
        // Nothing matched: names a typo away, then what the excluded folders hold.
        let instead = |out: &mut Vec<Item>, guess: bool| {
            if tokens.is_empty() {
                return;
            }
            if guess {
                for (i, f) in search::suggest_files(&d.files, query, 3).into_iter().enumerate() {
                    let p = pinned(&f);
                    out.push(Item { section: (i == 0).then(|| "No matching files. Did you mean:".into()), row: Row::File(f, p, false) });
                }
            }
            let hidden = search::search_files_by_priority(&d.excluded, query, src.alphabetical, src.highest, src.preferred);
            if !hidden.is_empty() {
                let head = out.is_empty().then(|| "No matching files outside your excluded folders".to_string());
                out.push(Item { section: head, row: Row::ExcludedToggle(false, hidden.len()) });
                if self.excluded_open[0] {
                    out.extend(hidden.into_iter().take(EXCLUDED_LIMIT).map(|f| Row::File(f, false, true).into()));
                }
            }
        };
        let progress = d.status.running.then(|| format!("Indexing cards in your files\u{2026} {} of {} files", d.status.indexed, d.status.files));
        let my_cards = |q: &str| -> (Vec<Item>, String) {
            let mut v = quick(q);
            let none = if src.quick.is_empty() { "No quick cards yet." } else { "No matching cards." };
            if q.trim().is_empty() || no_roots {
                let empty = match (src.quick.is_empty(), no_roots) {
                    (true, true) => "No quick cards yet. Add a file-search folder in Settings \u{2192} Files to search the cards in your files.",
                    (true, false) => "Type words from a card\u{2019}s tagline to search your quick cards and the cards in your files.",
                    _ => none,
                };
                return (v, empty.into());
            }
            let mine = search::search_taglines(&d.taglines, q, 300).0;
            if v.is_empty() && mine.is_empty() {
                let (rows, total) = search::search_taglines(&d.excluded_taglines, q, EXCLUDED_LIMIT);
                if total > 0 {
                    v.push(Item { section: Some("No matching cards outside your excluded folders".into()), row: Row::ExcludedToggle(true, total) });
                    if self.excluded_open[1] {
                        v.extend(rows.into_iter().map(|r| Row::FileCard(r, true).into()));
                    }
                }
            }
            v.extend(mine.into_iter().map(|r| Row::FileCard(r, false).into()));
            let empty = match &progress {
                Some(p) => format!("No matching cards yet. {p}"),
                None if d.status.capped => "No matching cards (the oldest files are not indexed).".into(),
                None => "No matching cards.".into(),
            };
            (v, empty)
        };
        const LOGOS_EMPTY: &str = "Type to search Logos \u{2014} cards from the round docs teams open-source on opencaselist (college and HS policy).";
        let mut empty = String::new();
        let items: Vec<Item> = match prefix {
            "pending" => {
                empty = "Add a space: \"/ \" browses your file-search folders, \"/c \" starts in the current document\u{2019}s folder.".into();
                Vec::new()
            }
            "e" => match evidence_sub(query) {
                None => {
                    empty = "Searching all evidence\nAdd a letter to narrow your search \u{b7} q my cards \u{b7} g Logos (web) \u{b7} a authors".into();
                    Vec::new()
                }
                Some((Some('g'), q)) => {
                    empty = LOGOS_EMPTY.into();
                    if q.is_empty() { Vec::new() } else { self.logos_rows(q, &mut empty) }
                }
                Some((Some('a'), q)) => {
                    let (v, e) = self.author_rows(d, no_roots, q, src, progress.as_deref());
                    empty = e;
                    v
                }
                Some((Some(_), q)) => {
                    let (v, e) = my_cards(q);
                    empty = e;
                    v
                }
                // No letter: your own cards, then the web's.
                Some((None, q)) => {
                    let (mut v, e) = my_cards(q);
                    let mut note = String::new();
                    v.extend(self.logos_rows(q, &mut note));
                    empty = match self.logos.answer(q) {
                        crate::logos::Answer::Searching => "Searching your cards and Logos\u{2026}".into(),
                        crate::logos::Answer::Failed(m) => format!("{e} Couldn\u{2019}t reach Logos: {m}"),
                        _ => e,
                    };
                    v
                }
            },
            "q" => {
                let (v, e) = my_cards(query);
                empty = e;
                v
            }
            "g" => {
                empty = LOGOS_EMPTY.into();
                if query.is_empty() { Vec::new() } else { self.logos_rows(query, &mut empty) }
            }
            "d" => {
                empty = match src.dropzone {
                    None => "The dropzone is off \u{2014} turn it on in Settings \u{2192} Appearance.",
                    Some(d) if d.items.is_empty() => "The dropzone is empty.",
                    _ => "No matching dropzone items.",
                }
                .into();
                dz(query)
            }
            "c" => {
                empty = "No matching commands.".into();
                cmds().into_iter().chain(flips()).collect()
            }
            "s" => {
                empty = "No matching settings.".into();
                sets().into_iter().chain(flips()).collect()
            }
            "f" => {
                if no_roots {
                    empty = "Add a file-search folder in Settings \u{2192} Files.".into();
                    return Found { items: Vec::new(), empty };
                }
                empty = if query.is_empty() && d.files.is_empty() { "No files in the search folder." } else { "No matching files." }.into();
                let mut v = files(true);
                if v.is_empty() {
                    instead(&mut v, true);
                }
                v
            }
            "w" => {
                empty = if src.windows.is_empty() { "No other CardMirror windows are open." } else { "No matching windows." }.into();
                search_windows(src.windows, query).into_iter().map(|id| Row::Window(id).into()).collect()
            }
            "/" | "/c" => {
                let roots: Vec<PathBuf> = d.scope.roots.iter().map(PathBuf::from).collect();
                empty = if query.is_empty() { "This folder has no documents or folders." } else { "Nothing in this folder matches." }.into();
                if self.browse_dir.is_none() && roots.is_empty() {
                    empty = "Add a file-search folder in Settings \u{2192} Files.".into();
                }
                browse(&roots, self.browse_dir.as_deref(), query, &d.files)
            }
            _ if query.is_empty() => {
                empty = format!("Type to search everything \u{b7} / browse \u{b7} c commands{} \u{b7} e evidence \u{b7} f files \u{b7} s settings \u{b7} w windows", if src.dropzone.is_some() { " \u{b7} d dropzone" } else { "" });
                Vec::new()
            }
            _ => {
                empty = "No matches.".into();
                let mut v = quick(query);
                v.extend(dz(query));
                v.extend(cmds());
                v.extend(flips());
                v.extend(sets());
                for (i, f) in search::search_flows(&d.flows, query, 8).into_iter().enumerate() {
                    v.push(Item { section: (i == 0).then(|| "Flows".into()), row: Row::Flow(f) });
                }
                let f = files(false);
                let nothing = v.is_empty();
                if f.is_empty() {
                    instead(&mut v, nothing);
                    // The everything search leaves Logos out: offer it.
                    if nothing {
                        let head = v.is_empty().then(|| "No matches".to_string());
                        v.push(Item { section: head, row: Row::LogosSearch(format!("Search Logos for \u{201C}{query}\u{201D}"), "cards from opencaselist", query.to_string(), false) });
                    }
                }
                v.extend(f);
                v
            }
        };
        Found { items, empty }
    }

    /// `e a <name>`: the headings that answer the author, their own cards,
    /// then their cards on Logos when asked for.
    fn author_rows(&self, d: &crate::file_index::Data, no_roots: bool, name: &str, src: &Sources, progress: Option<&str>) -> (Vec<Item>, String) {
        let Some(q) = authorsearch::parse_author_query(name) else {
            return (Vec::new(), "Type an author\u{2019}s last name. Add a year to narrow it, like \u{201C}stein 21\u{201D}.".into());
        };
        if no_roots {
            return (Vec::new(), "Author search reads the cards in your files: add a file-search folder in Settings \u{2192} Files.".into());
        }
        let res = authorsearch::search_authors(&d.taglines, name, src.attack_words, 100);
        let who = display_name(&q.words);
        let mut out: Vec<Item> = Vec::new();
        let mut group = |g: Group, label: String, total: usize, rows: Vec<Row>, side: &'static str| {
            if !rows.is_empty() {
                out.push(Row::AuthorGroup(g, label, total, side).into());
                if !self.closed.contains(&g) {
                    out.extend(rows.into_iter().map(Item::from));
                }
            }
        };
        let by = |v: Vec<AuthorRow>| v.into_iter().map(|r| Row::Author(r, who.clone())).collect::<Vec<_>>();
        group(Group::Responses, format!("Responses to {who}"), res.total_responses, by(res.responses), "strongest first");
        group(Group::By, format!("Cards by {who}"), res.total_by, by(res.by), "newest first");
        let plain = q.words.join(" ");
        let logos = |name: String, side, own| Row::LogosSearch(name, side, plain.clone(), own).into();
        if !self.author_logos {
            out.push(logos(format!("Search Logos for cards by {who}"), "cards from opencaselist", true));
        } else {
            use crate::logos::Answer;
            match self.logos.answer(&plain) {
                Answer::Searching => out.push(logos(format!("Searching Logos for cards by {who}\u{2026}"), "", true)),
                Answer::Failed(m) => out.push(logos(format!("Couldn\u{2019}t reach Logos: {m}"), "Enter to try again", true)),
                Answer::Rows(rows) => {
                    let own: Vec<Row> = rows.iter().filter(|r| authorsearch::cite_names_author(&r.cite, name)).cloned().map(Row::Logos).collect();
                    if own.is_empty() {
                        out.push(logos(format!("No cards by {who} on Logos. Search Logos for \u{201C}{plain}\u{201D}"), "any card that mentions them", false));
                    } else {
                        out.push(Row::AuthorGroup(Group::Logos, format!("Logos cards by {who}"), own.len(), "opencaselist").into());
                        if !self.closed.contains(&Group::Logos) {
                            out.extend(own.into_iter().map(Item::from));
                        }
                    }
                }
            }
        }
        (out, format!("No cards by {who} and no responses to {who} in your files.{}", progress.map(|p| format!(" {p}")).unwrap_or_default()))
    }

    /// Tab on a file (or Enter while picking a header): read it and search
    /// inside it.
    fn dive(&mut self, path: PathBuf, name: String, src: &Sources) {
        let Some(doc) = warm::read(&path) else { return };
        let (outline, objects) = extract_file(&doc, src.dive_kinds);
        // Headings at or deeper than the default depth start folded.
        let collapsed = outline.iter().enumerate().filter(|(_, e)| e.level >= src.dive_depth).map(|(i, _)| i).collect();
        self.in_file = Some(InFile { path, name, doc, outline, objects, collapsed, saved_query: std::mem::take(&mut self.query) });
        self.selected = 0;
        self.shown = PAGE;
        self.focus = true;
    }

    /// Right-click in a file: fold or unfold an outline row; on a search hit,
    /// clear the query and show it in the outline, its ancestors opened.
    fn toggle_or_reveal(&mut self, row: &Row) {
        let Some(f) = self.in_file.as_mut() else { return };
        match row {
            Row::Outline(i, true, _) => {
                if !f.collapsed.remove(i) {
                    f.collapsed.insert(*i);
                }
            }
            Row::Object(o) => {
                let Some(target) = f.objects.get(*o).map(|o| o.outline) else { return };
                let mut level = f.outline[target].level;
                for i in (0..target).rev() {
                    if level <= 1 {
                        break;
                    }
                    if f.outline[i].level < level {
                        f.collapsed.remove(&i);
                        level = f.outline[i].level;
                    }
                }
                self.query.clear();
                let at = f.visible().iter().position(|(i, ..)| *i == target).unwrap_or(0);
                self.selected = at;
                self.shown = self.shown.max(at + PAGE);
            }
            _ => {}
        }
    }

    fn preview_ui(&mut self, ctx: &egui::Context, display: &Display) -> Option<Action> {
        let (title, sub, _, _) = self.preview.as_ref()?;
        let (title, sub) = (title.clone(), sub.clone());
        let mut insert = false;
        let paper = display.palette().page;
        let ((), open) = crate::dlg::sheet(ctx, "palette-preview", &title, 16.8, crate::dlg::wide(ctx, 760.0, 560.0), |_| {}, |ui| {
            use crate::dlg;
            dlg::strip(ui, egui::Margin::symmetric(20, 8), true, egui::Color32::TRANSPARENT, |ui| {
                ui.horizontal(|ui| {
                    insert = dlg::tool(ui, "add", "Insert at cursor", true, dlg::Look::Accent).clicked();
                    if !sub.is_empty() {
                        ui.add_space(4.0);
                        dlg::blurb(ui, &sub);
                    }
                });
            });
            let r = egui::Rect::from_min_max(egui::pos2(ui.max_rect().min.x, ui.cursor().min.y), ui.max_rect().max).shrink(6.0);
            let e = &mut self.preview.as_mut().unwrap().2;
            let mut scratch = RichClipboard::default();
            dlg::page(ui, r, paper, |ui| {
                e.ui(ui, display, &mut scratch);
            });
        });
        if insert {
            let paras = self.preview.take().unwrap().3;
            self.focus = true;
            return Some(Action::Insert { paras, at_end: false });
        }
        if !open {
            self.preview = None;
            self.focus = true;
        }
        Some(Action::None)
    }
}

/// After `e `: the letter that narrows it (if any) and the words. None while
/// only the prefix, or a lone letter, is typed.
fn evidence_sub(rest: &str) -> Option<(Option<char>, &str)> {
    let mut it = rest.chars();
    let first = it.next()?.to_ascii_lowercase();
    if "qga".contains(first) {
        let r = it.as_str();
        if r.is_empty() {
            // "e q" may go on: "e q " with nothing after is the whole source.
            return None;
        }
        if r.starts_with(char::is_whitespace) {
            return Some((Some(first), r.trim()));
        }
    }
    Some((None, rest))
}

/// A response / mention row's paragraphs: the whole section for a block or
/// above, the card for a tag (`headingIndex` in the desktop, with the same
/// fall-back to the heading's text when the file changed).
fn load_heading(r: &AuthorRow) -> Result<Vec<Para>, String> {
    let bytes = std::fs::read(&r.path).map_err(|e| e.to_string())?;
    let doc: Doc = if r.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        cardmirror_core::import_docx(&bytes).map_err(|e| e.to_string())?.0
    } else {
        cardmirror_core::parse_native(&bytes).map_err(|e| e.to_string())?.doc
    };
    let heads: Vec<usize> = doc.paras.iter().enumerate().filter(|(_, p)| p.kind.outline_level().is_some()).map(|(i, _)| i).collect();
    let same = |i: usize| doc.paras[i].text().replace('\u{FFFC}', "").trim().chars().take(search::MAX_HEAD_CHARS).collect::<String>() == r.text;
    let at = heads.get(r.idx).copied().filter(|&i| same(i)).or_else(|| heads.iter().copied().find(|&i| same(i))).ok_or("that heading is no longer in the file")?;
    Ok(doc.paras[doc.section_range(at)].to_vec())
}

fn card_paras(row: &Row, src: &Sources) -> Option<(String, Vec<Para>)> {
    match row {
        Row::Quick(i, _) => src.quick.get(*i).map(|c| (c.name.clone(), c.paras())),
        Row::Dropzone(id) => src.dropzone?.items.iter().find(|i| i.id == *id).map(|i| (i.label.clone(), i.paras.clone())),
        Row::FileCard(r, _) => load_file_card(r).ok().map(|p| (r.text.clone(), p)),
        Row::Author(r, _) if r.role == Role::By => load_file_card(&TaglineRow { path: r.path.clone(), rel_path: r.rel_path.clone(), name: r.name.clone(), mtime_ms: r.mtime_ms, ord: r.idx, text: r.text.clone(), cite: r.cite.clone(), also_in: r.also_in }).ok().map(|p| (r.text.clone(), p)),
        Row::Author(r, _) => load_heading(r).ok().map(|p| (r.text.clone(), p)),
        _ => None,
    }
}

/// `/` browsing: the search folders, or the folder being shown (its folders
/// first, then its documents). With words typed, everything below it counts.
fn browse(roots: &[PathBuf], dir: Option<&Path>, filter: &str, files: &[FileEntry]) -> Vec<Item> {
    let base = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tokens = search::tokenize_query(filter);
    let Some(dir) = dir else {
        let mut v: Vec<Item> = roots.iter().filter(|r| tokens.iter().all(|t| base(r).to_lowercase().contains(t.as_str()))).map(|r| Row::Folder(r.clone(), r.parent().map(|p| p.display().to_string()).unwrap_or_default()).into()).collect();
        if !tokens.is_empty() {
            for f in search::search_files(files, filter, false) {
                let lead = roots.iter().find(|r| f.path.starts_with(r)).map(|r| base(r)).unwrap_or_default();
                let sub = [lead, dir_name(&f.rel_path)].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" / ");
                v.push(Row::Folder(f.path, sub).into());
            }
        }
        return v;
    };
    if !tokens.is_empty() {
        let under: Vec<FileEntry> = files
            .iter()
            .filter(|f| f.path.starts_with(dir))
            .map(|f| FileEntry::new(f.path.clone(), f.path.strip_prefix(dir).unwrap_or(&f.path).to_string_lossy().into_owned(), f.mtime_ms))
            .collect();
        let mut folders: Vec<PathBuf> = under
            .iter()
            .flat_map(|f| f.path.ancestors().skip(1).take_while(|p| *p != dir).map(Path::to_path_buf).collect::<Vec<_>>())
            .filter(|p| tokens.iter().all(|t| base(p).to_lowercase().contains(t.as_str())))
            .collect();
        folders.sort();
        folders.dedup();
        let sub = |p: &Path| p.parent().and_then(|p| p.strip_prefix(dir).ok()).map(|p| p.to_string_lossy().replace(['/', '\\'], " / ")).unwrap_or_default();
        let files = search::search_files(&under, filter, false);
        return folders.into_iter().chain(files.into_iter().map(|f| f.path)).map(|p| { let s = sub(&p); Row::Folder(p, s).into() }).collect();
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = base(p).to_lowercase();
            !n.starts_with('.') && !n.starts_with("~$") && (p.is_dir() || n.ends_with(".docx") || n.ends_with(".cmir"))
        })
        .collect();
    v.sort_by_key(|p| (!p.is_dir(), base(p).to_lowercase()));
    v.into_iter().map(|p| Row::Folder(p, String::new()).into()).collect()
}

#[cfg(test)]
mod window_tests {
    use super::*;

    fn w(id: u64, label: &str, title: &str) -> WindowRow {
        WindowRow { id, label: label.into(), title: title.into(), speech: false, minimized: false }
    }

    #[test]
    fn labels_follow_the_desktop() {
        let docs = vec!["a.docx".to_string(), "b.docx".to_string()];
        assert_eq!(window_list_label(&docs, "Research"), "a.docx · b.docx");
        assert_eq!(window_list_label(&[], "Untitled 2 — CardMirror"), "Untitled 2");
        assert_eq!(window_list_label(&[], "CardMirror"), "Untitled window");
        assert_eq!(window_list_label(&[], "  "), "Untitled window");
        assert_eq!(window_list_label(&[], "Speech Doc"), "Speech Doc");
    }

    #[test]
    fn every_word_must_hit_the_label_or_title_and_order_is_kept() {
        let ws = vec![w(3, "round1.docx", "round1.docx — CardMirror"), w(1, "Untitled window", "Research"), w(2, "case.docx", "Neg Case")];
        assert_eq!(search_windows(&ws, ""), [3, 1, 2]);
        assert_eq!(search_windows(&ws, "neg case"), [2]);
        // A window's name is found through its title even when the row shows its documents.
        assert_eq!(search_windows(&ws, "research"), [1]);
        assert_eq!(search_windows(&ws, "case neg"), [2]);
        assert!(search_windows(&ws, "zzz").is_empty());
    }

    #[test]
    fn window_mode_is_the_w_prefix_alone() {
        let mut p = Palette::default();
        p.show_windows();
        assert!(p.in_window_mode());
        p.query = "w".into();
        assert!(p.in_window_mode());
        p.query = "w research".into();
        assert!(p.in_window_mode());
        p.query = "wind".into();
        assert!(!p.in_window_mode());
        p.query = "c w".into();
        assert!(!p.in_window_mode());
        p.open = false;
        p.query = "w ".into();
        assert!(!p.in_window_mode());
    }
}

/// Files kept parsed in memory (`pinAutoEnabled`): recent and pinned .cmir
/// files are read in the background so diving into one from Search is
/// instant. A file whose time or size changed is read again.
pub mod warm {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    type Key = (u128, u64);
    fn cache() -> &'static Mutex<HashMap<PathBuf, (Key, cardmirror_core::Doc)>> {
        static C: OnceLock<Mutex<HashMap<PathBuf, (Key, cardmirror_core::Doc)>>> = OnceLock::new();
        C.get_or_init(Default::default)
    }

    fn key(p: &Path) -> Option<Key> {
        let m = std::fs::metadata(p).ok()?;
        let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        Some((t, m.len()))
    }

    fn parse(p: &Path) -> Option<cardmirror_core::Doc> {
        let bytes = std::fs::read(p).ok()?;
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
            cardmirror_core::import_docx(&bytes).ok().map(|d| d.0)
        } else {
            cardmirror_core::parse_native(&bytes).ok().map(|d| d.doc)
        }
    }

    /// The document at `p`, from memory when it is still current.
    pub fn read(p: &Path) -> Option<cardmirror_core::Doc> {
        let k = key(p);
        if let (Some(k), Ok(c)) = (k, cache().lock()) {
            if let Some((ck, d)) = c.get(p) {
                if *ck == k {
                    return Some(d.clone());
                }
            }
        }
        parse(p)
    }

    /// Keep these files warm (at most 24 .cmir files), and drop any others;
    /// an empty list (auto-pin off, nothing pinned) empties the cache.
    pub fn keep(files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files.into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmir"))).take(24).collect();
        if let Ok(mut c) = cache().lock() {
            c.retain(|p, _| files.contains(p));
        }
        std::thread::spawn(move || {
            for p in files {
                let Some(k) = key(&p) else { continue };
                let fresh = cache().lock().ok().is_some_and(|c| c.get(&p).is_some_and(|(ck, _)| *ck == k));
                if fresh {
                    continue;
                }
                if let Some(d) = parse(&p) {
                    if let Ok(mut c) = cache().lock() {
                        c.insert(p, (k, d));
                    }
                }
            }
        });
    }
}
