//! Search Everything (Ctrl+Shift+Space; `quick-card-search-ui.ts`): one box
//! over quick cards, the cards in your files, the dropzone, commands,
//! settings and files. No prefix blends them; a one-letter prefix and a
//! space narrows to one source (`e` / `q` my cards, `d` dropzone, `c`
//! commands, `s` settings, `f` files, `w` other windows, `/` browse the
//! search folders).
//! Results show 50 at a time.

use std::path::{Path, PathBuf};

use cardmirror_core::search::{self, FileEntry, TaglineRow};
use cardmirror_core::authorsearch::{AuthorRow, Role};
use cardmirror_core::{Doc, Para};
use eframe::egui::{self, Color32, Key, RichText};

use crate::display::Display;
use crate::editor::{Editor, RichClipboard};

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

/// (setting, its Settings section). Picking one opens Settings at the section.
pub const SETTINGS: &[(&str, &str)] = &[
    ("Groups of recipients", "Collaboration"),
    ("Blocked senders", "Collaboration"),
    ("Recent senders", "Collaboration"),
    ("Receive pill flash", "Collaboration"),
    ("Plugins", "Plugins"),
    ("Install a plugin from GitHub", "Plugins"),
    ("Browse plugins", "Plugins"),
    ("Updates", "Updates"),
    ("Check for updates", "Updates"),
    ("Check for updates automatically", "Updates"),
    ("Pause automatic checks for 1 week", "Updates"),
    ("Arrange Windows: speech doc side", "Workspace"),
    ("Arrange Windows: speech doc share of the screen (%)", "Workspace"),
    ("Appearance", "Appearance"),
    ("Font sizes", "Appearance"),
    ("Read mode dims text that isn't highlighted", "Appearance"),
    ("Show card numbering", "Appearance"),
    ("Name and initials on comments", "Appearance"),
    ("Editing", "Editing"),
    ("Clear (F12) also strips highlighting", "Editing"),
    ("Paragraph integrity", "Editing"),
    ("Pilcrows when F3 merges", "Editing"),
    ("Copy Previous Cite copies only the nearest cite", "Editing"),
    ("Bridge formatting across gaps automatically", "Editing"),
    ("Editor spellcheck", "Editing"),
    ("Turn autosave on for documents I open", "Editing"),
    ("Typing aids: smart quotes, dashes, autocorrect", "Editing"),
    ("Read times", "Read times"),
    ("Readers and speaking speeds", "Read times"),
    ("Timer", "Timer"),
    ("Files", "Files"),
    ("File search folders", "Files"),
    ("Show changes saved by someone else", "Files"),
    ("Keep version history", "Files"),
    ("Show the dropzone", "Files"),
    ("Preset saves: Send / Read / Marked / Starred", "Files"),
    ("Collaboration relay", "Collaboration"),
    ("Card cutter", "Card cutter"),
];

#[derive(Clone, Debug)]
enum Row {
    Quick(usize),
    FileCard(TaglineRow),
    Dropzone(u64),
    Command(Cmd),
    /// A custom style's "Style: …" command (its id).
    Style(String),
    /// A plugin command (its id).
    Plugin(String),
    Setting(&'static str, &'static str),
    File(FileEntry),
    Folder(PathBuf),
    Note(String),
    /// Another window (its id), from the `w` source.
    Window(u64),
    /// A Logos card (from the web); inserted after it is fetched.
    Logos(cardmirror_core::logos::LogosResult),
    /// An author-search result: a card by them, or a heading naming them.
    Author(AuthorRow),
    /// A section title in the author search (does nothing when picked).
    Section(String),
    /// Inside a file: an outline row (index, foldable, folded).
    Outline(usize, bool, bool),
    /// Inside a file: a search hit (index into the objects).
    Object(usize),
}

/// What the app should do with a pick.
pub enum Action {
    None,
    Close,
    /// Insert these paragraphs (at the cursor, or the end of the document).
    Insert { paras: Vec<Para>, at_end: bool },
    Run(Cmd),
    /// Run a custom style (its id).
    RunStyle(String),
    /// Run a plugin command (its id).
    RunPlugin(String),
    OpenSettings(&'static str),
    OpenFile(PathBuf),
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
    pub dropzone: Option<&'a crate::dropzone::Dropzone>,
    pub index: &'a crate::file_index::FileIndex,
    pub alphabetical: bool,
    /// The active document's folder (`/c`).
    pub doc_dir: Option<PathBuf>,
    /// Settings → Keyboard, for the shortcuts shown beside commands.
    pub key_overrides: &'a std::collections::HashMap<String, Vec<String>>,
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
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    selected: usize,
    shown: usize,
    focus: bool,
    preview: Option<(String, Editor, Vec<Para>)>,
    /// `/` browsing: the folder being shown (None: the search folders).
    browse_dir: Option<PathBuf>,
    /// Switch Window pressed again while open: rows to move the highlight by.
    step_by: i32,
    /// Inside one file (Tab on a file): its outline and searchable objects.
    in_file: Option<InFile>,
    /// The Logos source (`g`, `e g`, and after your own cards on `e`).
    pub logos: crate::logos::State,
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

const PAGE: usize = 50;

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
    }

    /// Open on the `w` source (Switch Window).
    pub fn show_windows(&mut self) {
        self.show();
        self.query = "w ".into();
    }

    /// Whether the bar is open on the `w` source (`isInWindowMode`).
    pub fn in_window_mode(&self) -> bool {
        self.open && self.query.trim_start().split_once(' ').map_or(self.query.trim_start() == "w", |(p, _)| p == "w")
    }

    /// Move the highlight (wrapping) the next time it is drawn.
    pub fn step(&mut self, by: i32) {
        self.step_by += by;
    }

    /// The query the Logos source should be answering, if the bar is on it:
    /// `g text`, `e g text`, or `e text` (your own cards first, Logos after).
    fn logos_query(&self) -> Option<String> {
        if self.in_file.is_some() {
            return None;
        }
        let q = self.query.trim_start();
        let (prefix, rest) = q.split_once(' ').map(|(p, r)| (p, r.trim())).unwrap_or((q, ""));
        let sub = |r: &str| -> Option<String> {
            match r.split_once(' ') {
                Some(("g" | "G", r)) => Some(r.to_string()),
                Some(("q" | "Q" | "a" | "A", _)) => None,
                _ if r.len() == 1 && r.chars().all(|c| "qgaQGA".contains(c)) => None,
                _ => Some(r.to_string()),
            }
        };
        match prefix {
            "g" => Some(rest.to_string()),
            "e" => sub(rest),
            _ => None,
        }
        .filter(|s| !s.trim().is_empty())
    }

    fn logos_rows(&self, query: &str, note: &mut Option<String>) -> Vec<Row> {
        use crate::logos::Answer;
        match self.logos.answer(query) {
            Answer::Rows(rows) => {
                if rows.is_empty() {
                    *note = Some("No matching cards on Logos.".into());
                }
                rows.iter().cloned().map(Row::Logos).collect()
            }
            Answer::Searching => {
                *note = Some("Searching Logos\u{2026}".into());
                Vec::new()
            }
            Answer::Failed(m) => {
                *note = Some(format!("Couldn't reach Logos: {m}"));
                Vec::new()
            }
        }
    }

    fn rows(&self, src: &Sources) -> (Vec<Row>, Option<String>) {
        if let Some(f) = &self.in_file {
            let q = self.query.trim();
            if q.is_empty() {
                return (f.visible().into_iter().map(|(i, fo, fd)| Row::Outline(i, fo, fd)).collect(), Some(format!("In {} · Enter inserts · right-click folds a heading · Esc goes back", f.name)));
            }
            let items: Vec<usize> = (0..f.objects.len()).collect();
            let rows = search::rank(&items, q, |&i| f.objects[i].label.to_lowercase(), |&i| f.objects[i].cite.to_lowercase(), |_, _| std::cmp::Ordering::Equal).into_iter().map(Row::Object).collect::<Vec<_>>();
            let note = rows.is_empty().then(|| format!("Nothing in {} matches.", f.name));
            return (rows, note);
        }
        let q = self.query.trim_start();
        let (prefix, rest) = match q.split_once(' ') {
            Some((p, r)) if p.len() == 1 || p == "/c" => (p, r.trim()),
            _ if q.len() == 1 || q.starts_with('/') => (q, ""),
            _ => ("", q.trim()),
        };
        let data = src.index.data.lock().ok();
        let status = data.as_ref().map(|d| d.status).unwrap_or_default();
        let index_note = if data.as_ref().is_some_and(|d| d.scope.roots.is_empty()) {
            Some("Add folders under Settings → Files → File search to search your files and the cards in them.".to_string())
        } else if status.running {
            Some(format!("Indexing cards in your files… {} of {} files", status.indexed, status.files))
        } else if status.capped {
            Some("The card index is full; the oldest files are left out.".to_string())
        } else {
            None
        };
        let quick = |query: &str| -> Vec<Row> {
            crate::quick_cards::search(src.quick, query, &[]).into_iter().map(|r| Row::Quick(r.index)).collect()
        };
        let file_cards = |query: &str, limit: usize| -> Vec<Row> {
            data.as_ref().map(|d| search::search_taglines(&d.taglines, query, limit).0).unwrap_or_default().into_iter().map(Row::FileCard).collect()
        };
        let dz = |query: &str| -> Vec<Row> {
            let Some(d) = src.dropzone else { return Vec::new() };
            let items: Vec<(u64, String)> = d.items.iter().map(|i| (i.id, i.label.to_lowercase())).collect();
            search::rank(&items, query, |i| i.1.clone(), |_| String::new(), |_, _| std::cmp::Ordering::Equal).into_iter().map(|(id, _)| Row::Dropzone(id)).collect()
        };
        let cmds = |query: &str| -> Vec<Row> {
            let items: Vec<usize> = (0..COMMANDS.len()).collect();
            let mut rows: Vec<Row> = search::rank(&items, query, |&i| COMMANDS[i].1.to_lowercase(), |&i| COMMANDS[i].3.to_string(), |a, b| a.cmp(b)).into_iter().map(|i| Row::Command(COMMANDS[i].0)).collect();
            // Every other command in the key table, by its label, after the curated ones.
            let known: std::collections::HashSet<&str> = COMMANDS.iter().map(|c| c.2).collect();
            let rest_cmds: Vec<&'static (&'static str, &'static str, &'static str, &'static [&'static str])> = crate::keymap::commands().filter(|c| !known.contains(c.0) && !c.0.starts_with("custom-style.")).collect();
            rows.extend(search::rank(&rest_cmds, query, |c| c.1.to_lowercase(), |c| c.2.to_lowercase(), |a, b| a.1.cmp(b.1)).into_iter().map(|c| Row::Command(Cmd::Run(c.0))));
            let styles: Vec<usize> = (0..src.custom_styles.len()).collect();
            rows.extend(search::rank(&styles, query, |&i| format!("style: {}", src.custom_styles[i].name.to_lowercase()), |_| "custom style format".to_string(), |a, b| a.cmp(b)).into_iter().map(|i| Row::Style(src.custom_styles[i].id.clone())));
            let pcs: Vec<usize> = (0..src.plugin_commands.len()).collect();
            rows.extend(search::rank(&pcs, query, |&i| src.plugin_commands[i].label.to_lowercase(), |&i| src.plugin_commands[i].keywords.join(" ").to_lowercase(), |a, b| a.cmp(b)).into_iter().map(|i| Row::Plugin(src.plugin_commands[i].id.clone())));
            rows
        };
        let sets = |query: &str| -> Vec<Row> {
            let items: Vec<usize> = (0..SETTINGS.len()).collect();
            search::rank(&items, query, |&i| SETTINGS[i].0.to_lowercase(), |&i| SETTINGS[i].1.to_lowercase(), |a, b| a.cmp(b)).into_iter().map(|i| Row::Setting(SETTINGS[i].0, SETTINGS[i].1)).collect()
        };
        let files = |query: &str| -> Vec<Row> {
            data.as_ref().map(|d| search::search_files_by_priority(&d.files, query, src.alphabetical, src.highest, src.preferred)).unwrap_or_default().into_iter().map(Row::File).collect()
        };
        let mut note = None;
        let rows = match prefix {
            "e" | "q" => {
                if rest.is_empty() {
                    note = Some(if prefix == "e" {
                        "Searching all evidence. Add a letter to narrow your search · q my cards".to_string()
                    } else {
                        "Type to search your quick cards and the cards in your files.".to_string()
                    });
                    Vec::new()
                } else if let Some(r) = rest.strip_prefix("g ").or((rest == "g").then_some("")) {
                    if r.trim().is_empty() {
                        note = Some("Type to search Logos \u{2014} cards from the round docs teams open-source on opencaselist (college and HS policy).".into());
                        Vec::new()
                    } else {
                        self.logos_rows(r, &mut note)
                    }
                } else if let Some(r) = rest.strip_prefix("a ").or((rest == "a").then_some("")) {
                    author_rows(&data, r, src, &mut note)
                } else {
                    let r = rest.strip_prefix("q ").unwrap_or(rest);
                    let mut v = quick(r);
                    v.extend(file_cards(r, 500));
                    // `e text` (no letter): the web's cards come after your own.
                    if prefix == "e" && !rest.starts_with("q ") {
                        let mut ln = None;
                        v.extend(self.logos_rows(r, &mut ln));
                        if v.is_empty() {
                            note = note.or(ln);
                        }
                    }
                    v
                }
            }
            "g" => {
                if rest.is_empty() {
                    note = Some("Type to search Logos \u{2014} cards from the round docs teams open-source on opencaselist (college and HS policy).".into());
                    Vec::new()
                } else {
                    self.logos_rows(rest, &mut note)
                }
            }
            "d" => {
                if src.dropzone.is_none() {
                    note = Some("Turn on the dropzone in Settings → Files.".into());
                }
                dz(rest)
            }
            "c" => cmds(rest),
            "s" => sets(rest),
            "f" => files(rest),
            "w" => {
                let found = search_windows(src.windows, rest);
                note = Some(if found.is_empty() {
                    if src.windows.is_empty() { "No other CardMirror windows are open.".into() } else { "No matching windows.".into() }
                } else {
                    "Enter switches to the window · Ctrl+Tab steps on".into()
                });
                found.into_iter().map(Row::Window).collect()
            }
            p if p.starts_with('/') => {
                let roots: Vec<PathBuf> = data.as_ref().map(|d| d.scope.roots.iter().map(PathBuf::from).collect()).unwrap_or_default();
                let dir = self.browse_dir.clone().or_else(|| if p == "/c" { src.doc_dir.clone() } else { None });
                let filter = if p == "/c" { rest.to_string() } else { format!("{}{}", p.trim_start_matches('/'), if rest.is_empty() { String::new() } else { format!(" {rest}") }) };
                if p == "/c" && src.doc_dir.is_none() && self.browse_dir.is_none() {
                    note = Some("This document hasn't been saved, so it has no folder.".into());
                }
                browse(&roots, dir.as_deref(), filter.trim())
            }
            _ => {
                if rest.is_empty() {
                    note = Some("Type to search everything · e cards · d dropzone · c commands · s settings · f files · w windows · / folders".into());
                    Vec::new()
                } else {
                    let mut v = quick(rest);
                    v.truncate(8);
                    v.extend(file_cards(rest, 8));
                    let mut c = cmds(rest);
                    c.truncate(8);
                    v.extend(c);
                    let mut s = sets(rest);
                    s.truncate(5);
                    v.extend(s);
                    let mut f = files(rest);
                    f.truncate(10);
                    v.extend(f);
                    let mut d = dz(rest);
                    d.truncate(5);
                    v.extend(d);
                    if rest.to_lowercase().contains("version") {
                        v.insert(0, Row::Note(format!("CardMirror Native {}", crate::app::APP_VERSION)));
                    }
                    v
                }
            }
        };
        (rows, note.or(index_note))
    }

    pub fn ui(&mut self, ctx: &egui::Context, src: &Sources, display: &Display) -> Action {
        if !self.open {
            return Action::None;
        }
        if let Some(a) = self.preview_ui(ctx, display) {
            return a;
        }
        let wanted = self.logos_query();
        self.logos.want(wanted.as_deref(), ctx);
        let (rows, note) = self.rows(src);
        let n = rows.len();
        let mut action = Action::None;
        let (down, up, enter, alt, tab, esc) = ctx.input(|i| {
            (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Enter), i.modifiers.alt, i.key_pressed(Key::Tab), i.key_pressed(Key::Escape))
        });
        if esc {
            if let Some(f) = self.in_file.take() {
                self.query = f.saved_query;
                self.selected = 0;
                self.focus = true;
                return Action::None;
            }
            self.open = false;
            return Action::Close;
        }
        let step = std::mem::take(&mut self.step_by);
        if step != 0 && n > 0 {
            self.selected = (self.selected as i32 + step).rem_euclid(n as i32) as usize;
            if self.selected >= self.shown {
                self.shown += PAGE;
            }
        }
        if down && self.selected + 1 < n {
            self.selected += 1;
            if self.selected >= self.shown {
                self.shown += PAGE;
            }
        }
        if up && self.selected > 0 {
            self.selected -= 1;
        }
        let mut pick: Option<(usize, bool)> = None;
        let mut preview: Option<usize> = None;
        let mut open_file: Option<usize> = None;
        let width = (ctx.screen_rect().width() - 32.0).min(640.0);
        egui::Window::new("Search Everything")
            .title_bar(false)
            .resizable(false)
            .min_width(width)
            .max_width(width)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -40.0])
            .show(ctx, |ui| {
                let shown = n.min(self.shown);
                egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() * 0.55).show(ui, |ui| {
                    for (k, row) in rows.iter().enumerate().take(shown) {
                        let sel = k == self.selected;
                        let (badge, title, detail) = describe(row, src, self.in_file.as_ref());
                        let resp = ui
                            .horizontal(|ui| {
                                ui.set_width(width - 24.0);
                                ui.label(RichText::new(badge).small().monospace().color(Color32::GRAY));
                                let r = ui.selectable_label(sel, RichText::new(&title).strong());
                                if !detail.is_empty() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.add(egui::Label::new(RichText::new(&detail).small().weak()).truncate()).on_hover_text(&detail);
                                    });
                                }
                                r
                            })
                            .inner;
                        if sel && (up || down) {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked() {
                            pick = Some((k, false));
                        }
                        if resp.secondary_clicked() {
                            preview = Some(k);
                        }
                    }
                    if n > shown && ui.link(format!("Show more ({} more)", n - shown)).clicked() {
                        self.shown += PAGE;
                    }
                });
                if let Some(t) = &note {
                    ui.label(RichText::new(t).small().weak());
                }
                // A fixed id: rows appearing above it must not make it a new widget (and drop focus).
                let r = ui.add(egui::TextEdit::singleline(&mut self.query).id(egui::Id::new("palette-query")).hint_text("Search everything…").desired_width(f32::INFINITY));
                if self.focus {
                    r.request_focus();
                    self.focus = false;
                }
                if r.changed() {
                    self.selected = 0;
                    self.shown = PAGE;
                    if !self.query.starts_with('/') {
                        self.browse_dir = None;
                    }
                }
                ui.label(RichText::new("Enter picks · Alt+Enter inserts at the end · right-click a card to preview · Tab opens a card's file or searches inside a file · Esc closes").small().weak());
            });
        if enter && n > 0 {
            pick = Some((self.selected.min(n - 1), alt));
        }
        if tab && n > 0 {
            open_file = Some(self.selected.min(n - 1));
        }
        if let Some(k) = preview {
            if self.in_file.is_some() {
                self.toggle_or_reveal(&rows[k]);
            }
        }
        if let (Some(k), None) = (preview.filter(|_| self.in_file.is_none()), self.preview.as_ref()) {
            if let Row::Logos(r) = &rows[k] {
                let title = if r.tag.trim().is_empty() { r.cite.clone() } else { r.tag.clone() };
                self.logos.start_preview(&r.id, &title, &display.highlight, ctx);
            }
        }
        if let Some((title, res)) = self.logos.take_preview() {
            let paras = res.unwrap_or_else(|m| vec![Para::text_para(cardmirror_core::Kind::Normal, &format!("Couldn't load the card from Logos: {m}"))]);
            let mut e = Editor::new(Doc::new(paras.clone()), egui::Id::new("palette-preview"));
            e.read_only = true;
            e.request_focus = false;
            self.preview = Some((title, e, paras));
        }
        if let Some(k) = preview.filter(|_| self.in_file.is_none()) {
            if let Some((title, paras)) = card_paras(&rows[k], src) {
                let mut e = Editor::new(Doc::new(paras.clone()), egui::Id::new("palette-preview"));
                e.read_only = true;
                e.request_focus = false;
                self.preview = Some((title, e, paras));
            }
        }
        if let Some(k) = open_file {
            match &rows[k] {
                Row::FileCard(TaglineRow { path, .. }) | Row::Author(AuthorRow { path, .. }) => {
                    self.open = false;
                    return Action::OpenFile(path.clone());
                }
                Row::File(FileEntry { path, name, .. }) => self.dive(path.clone(), name.clone(), src),
                Row::Folder(p) if !p.is_dir() => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.dive(p.clone(), name, src);
                }
                _ => {}
            }
        }
        if let Some((k, at_end)) = pick {
            action = match &rows[k] {
                Row::Quick(_) | Row::Dropzone(_) | Row::FileCard(_) | Row::Author(_) => match card_paras(&rows[k], src) {
                    // Cards go in and the bar stays open (and typing-ready) for the next one.
                    Some((_, paras)) => {
                        self.focus = true;
                        Action::Insert { paras, at_end }
                    }
                    None => Action::None,
                },
                Row::Command(c) => {
                    self.open = false;
                    Action::Run(*c)
                }
                Row::Style(id) => {
                    self.open = false;
                    Action::RunStyle(id.clone())
                }
                Row::Plugin(id) => {
                    self.open = false;
                    Action::RunPlugin(id.clone())
                }
                Row::Setting(_, section) => {
                    self.open = false;
                    Action::OpenSettings(section)
                }
                Row::File(f) => {
                    self.open = false;
                    Action::OpenFile(f.path.clone())
                }
                Row::Folder(p) => {
                    if p.is_dir() {
                        self.browse_dir = Some(p.clone());
                        self.query = "/".into();
                        self.selected = 0;
                        self.focus = true;
                        Action::None
                    } else {
                        self.open = false;
                        Action::OpenFile(p.clone())
                    }
                }
                Row::Note(_) => {
                    self.open = false;
                    Action::OpenSettings("Updates")
                }
                Row::Window(id) => {
                    self.open = false;
                    Action::FocusWindow(*id)
                }
                Row::Logos(r) => {
                    // Like your own cards: the bar stays open for the next one.
                    self.focus = true;
                    Action::Logos(r.id.clone(), at_end)
                }
                Row::Section(_) => Action::None,
                Row::Outline(..) | Row::Object(_) => {
                    let range = self.in_file.as_ref().and_then(|f| match &rows[k] {
                        Row::Outline(i, ..) => f.outline.get(*i).map(|e| e.range.clone()),
                        Row::Object(i) => f.objects.get(*i).map(|o| o.range.clone()),
                        _ => None,
                    });
                    match (range, self.in_file.as_ref()) {
                        (Some(r), Some(f)) => {
                            self.focus = true;
                            Action::Insert { paras: f.doc.paras[r].to_vec(), at_end }
                        }
                        _ => Action::None,
                    }
                }
            };
        }
        action
    }

    /// Tab on a file: read it and switch to searching inside it.
    fn dive(&mut self, path: PathBuf, name: String, src: &Sources) {
        let Ok(bytes) = std::fs::read(&path) else { return };
        let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
            cardmirror_core::import_docx(&bytes).ok().map(|d| d.0)
        } else {
            cardmirror_core::parse_native(&bytes).ok().map(|d| d.doc)
        };
        let Some(doc) = doc else { return };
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
        let (title, _, _) = self.preview.as_ref()?;
        let title = title.clone();
        let mut close = false;
        let mut insert = false;
        egui::Window::new(format!("Preview: {}", title.chars().take(70).collect::<String>())).collapsible(false).default_size([720.0, 520.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                insert = ui.button("Insert at cursor").clicked();
                close = ui.button("Close").clicked();
            });
            ui.separator();
            let e = &mut self.preview.as_mut().unwrap().1;
            let mut scratch = RichClipboard::default();
            e.ui(ui, display, &mut scratch);
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if insert {
            let paras = self.preview.take().unwrap().2;
            return Some(Action::Insert { paras, at_end: false });
        }
        if close {
            self.preview = None;
            self.focus = true;
        }
        Some(Action::None)
    }
}

/// `e a <name>`: cards by the author, then headings that answer them, then
/// headings that only name them.
fn author_rows(data: &Option<std::sync::MutexGuard<'_, crate::file_index::Data>>, name: &str, src: &Sources, note: &mut Option<String>) -> Vec<Row> {
    let Some(q) = cardmirror_core::authorsearch::parse_author_query(name) else {
        *note = Some("Type an author's last name, with a year to narrow it: e a stein 21".into());
        return Vec::new();
    };
    let Some(d) = data.as_ref() else { return Vec::new() };
    let res = cardmirror_core::authorsearch::search_authors(&d.taglines, name, src.attack_words, 100);
    let upper = q.words.join(" ").to_uppercase();
    let mut out = Vec::new();
    let mut group = |rows: Vec<AuthorRow>, title: String| {
        if !rows.is_empty() {
            out.push(Row::Section(title));
            out.extend(rows.into_iter().map(Row::Author));
        }
    };
    group(res.by, format!("CARDS BY {upper} · {}", res.total_by));
    group(res.responses, format!("RESPONSES TO {upper} · {} (strongest first)", res.total_responses));
    group(res.mentions, format!("HEADINGS THAT NAME {upper} · {}", res.total_mentions));
    if out.is_empty() {
        *note = Some(format!("Nothing yet for {upper}. Files indexed before author search existed are re-read in the background."));
    }
    out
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
        Row::Quick(i) => src.quick.get(*i).map(|c| (c.name.clone(), c.paras())),
        Row::Dropzone(id) => src.dropzone?.items.iter().find(|i| i.id == *id).map(|i| (i.label.clone(), i.paras.clone())),
        Row::FileCard(r) => load_file_card(r).ok().map(|p| (r.text.clone(), p)),
        Row::Author(r) if r.role == Role::By => load_file_card(&TaglineRow { path: r.path.clone(), rel_path: r.rel_path.clone(), name: r.name.clone(), mtime_ms: r.mtime_ms, ord: r.idx, text: r.text.clone(), cite: r.cite.clone(), also_in: r.also_in }).ok().map(|p| (r.text.clone(), p)),
        Row::Author(r) => load_heading(r).ok().map(|p| (r.text.clone(), p)),
        _ => None,
    }
}

fn describe(row: &Row, src: &Sources, f: Option<&InFile>) -> (&'static str, String, String) {
    match row {
        Row::Outline(i, foldable, folded) => {
            let Some(e) = f.and_then(|f| f.outline.get(*i)) else { return ("     ", String::new(), String::new()) };
            let mark = if !*foldable { "  " } else if *folded { "+ " } else { "− " };
            let label = if e.label.is_empty() { "(untitled)" } else { &e.label };
            ("     ", format!("{}{}{}", "    ".repeat(e.level.saturating_sub(1) as usize), mark, label), e.kind.to_string())
        }
        Row::Object(i) => match f.and_then(|f| f.objects.get(*i)) {
            Some(o) => (if o.kind == "cite" { "CITE " } else { "OBJ  " }, o.label.clone(), if o.kind == "cite" || o.cite.is_empty() { o.kind.to_string() } else { format!("{} — {}", o.kind, o.cite) }),
            None => ("     ", String::new(), String::new()),
        },
        Row::Quick(i) => {
            let c = &src.quick[*i];
            ("QUICK", c.name.clone(), c.tags.join(", "))
        }
        Row::FileCard(r) => {
            let mut d = r.name.clone();
            if r.also_in > 0 {
                d = format!("{d} +{}", r.also_in);
            }
            let t = if r.cite.is_empty() { r.text.clone() } else { format!("{} — {}", r.text, r.cite) };
            ("CARD ", t, d)
        }
        Row::Dropzone(id) => ("DROP ", src.dropzone.and_then(|d| d.items.iter().find(|i| i.id == *id)).map(|i| i.label.clone()).unwrap_or_default(), String::new()),
        Row::Command(c) => {
            let (label, id) = match COMMANDS.iter().find(|x| x.0 == *c) {
                Some(x) => (x.1, x.2),
                None => match c {
                    Cmd::Run(id) => crate::keymap::commands().find(|k| k.0 == *id).map(|k| (k.1, k.0)).unwrap_or((id, id)),
                    _ => ("", ""),
                },
            };
            let keys = crate::keymap::keys_for(id, src.key_overrides).first().map(|k| crate::keymap::display(k)).unwrap_or_default();
            ("CMD  ", label.to_string(), keys)
        }
        Row::Style(id) => {
            let name = src.custom_styles.iter().find(|x| x.id == *id).map(|x| x.name.clone()).unwrap_or_default();
            let cid = format!("{}{id}", cardmirror_core::custom_styles::COMMAND_PREFIX);
            let keys = crate::keymap::keys_for(&cid, src.key_overrides).first().map(|k| crate::keymap::display(k)).unwrap_or_default();
            ("CMD  ", format!("Style: {name}"), keys)
        }
        Row::Plugin(id) => {
            let c = src.plugin_commands.iter().find(|c| c.id == *id);
            let keys = match src.key_overrides.get(id) {
                Some(v) => v.first().cloned(),
                None => c.and_then(|c| c.default_keys.first().cloned()),
            };
            ("CMD  ", c.map(|c| c.label.clone()).unwrap_or_default(), keys.map(|k| crate::keymap::display(&k)).unwrap_or_default())
        }
        Row::Setting(l, s) => ("SET  ", l.to_string(), format!("Settings → {s}")),
        Row::File(f) => ("FILE ", f.name.clone(), f.rel_path.clone()),
        Row::Folder(p) => (if p.is_dir() { "DIR  " } else { "FILE " }, p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()), String::new()),
        Row::Note(t) => ("     ", t.clone(), "About this install".into()),
        Row::Section(t) => ("     ", t.clone(), String::new()),
        Row::Author(r) => {
            let file = if r.also_in > 0 { format!("{} +{}", r.name, r.also_in) } else { r.name.clone() };
            match r.role {
                Role::By => ("BY   ", if r.cite.is_empty() { r.text.clone() } else { format!("{} — {}", r.text, r.cite) }, file),
                _ => (if r.role == Role::Response { "RESP " } else { "NAMES" }, if r.matched.is_empty() { r.text.clone() } else { format!("{} [{}]", r.text, r.matched.join(", ")) }, file),
            }
        }
        Row::Logos(r) => {
            let badge = match r.side.as_deref() {
                Some("A") => "AFF  ",
                Some("N") => "NEG  ",
                _ => "LOGOS",
            };
            let title = if r.tag.trim().is_empty() { r.cite.trim() } else { r.tag.trim() };
            let cite = r.cite.trim();
            let label = if cite.is_empty() || title == cite { title.to_string() } else { format!("{title} \u{2014} {}", cite.chars().take(120).collect::<String>()) };
            (badge, label, cardmirror_core::logos::result_meta(r, false))
        }
        Row::Window(id) => match src.windows.iter().find(|w| w.id == *id) {
            Some(w) => ("WIN  ", w.label.clone(), [if w.speech { "Speech doc" } else { "" }, if w.minimized { "Minimized" } else { "" }].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ")),
            None => ("WIN  ", String::new(), String::new()),
        },
    }
}

/// `/` browsing: the search folders, or the folder being shown (its
/// folders first, then .docx / .cmir files), filtered by what's typed.
fn browse(roots: &[PathBuf], dir: Option<&Path>, filter: &str) -> Vec<Row> {
    let f = filter.to_lowercase();
    let keep = |p: &Path| f.is_empty() || p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&f));
    let Some(dir) = dir else {
        return roots.iter().filter(|r| keep(r)).map(|r| Row::Folder(r.clone())).collect();
    };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            !n.starts_with('.') && !n.starts_with("~$") && (p.is_dir() || n.ends_with(".docx") || n.ends_with(".cmir")) && keep(p)
        })
        .collect();
    v.sort_by_key(|p| (!p.is_dir(), p.file_name().map(|n| n.to_string_lossy().to_lowercase())));
    let mut rows: Vec<Row> = Vec::new();
    // Up one level, while still inside a search folder.
    if let Some(parent) = dir.parent() {
        if f.is_empty() && roots.iter().any(|r| parent.starts_with(r)) {
            rows.push(Row::Folder(parent.to_path_buf()));
        }
    }
    rows.extend(v.into_iter().map(Row::Folder));
    rows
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
