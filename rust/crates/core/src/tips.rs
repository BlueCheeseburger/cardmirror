//! Home screen tips and greetings (`home-tips.ts`, `home-tips-data.ts`,
//! `home-greetings.ts`): which tips an audience still has to see, and the
//! texts, the desktop's own.

pub struct Tip {
    pub id: &'static str,
    /// 1 = new to text editors only, 2 = also new to debate editors, 3 = all.
    pub level: u8,
    pub title: &'static str,
    /// `{…}` marks a key or literal, drawn as a keycap.
    pub text: &'static str,
}

/// (value, label, what it shows).
pub const AUDIENCES: &[(&str, &str, &str)] = &[
    ("text-editors", "New to text editors", "Every tip, starting with the basics: saving, selecting, undo."),
    ("debate-editors", "New to debate text editors", "Cards, tags, cites and speech documents, plus what is special about CardMirror."),
    ("cardmirror", "New to CardMirror", "Only what CardMirror does that Verbatim does not."),
    ("off", "Off", "No tips on the home screen."),
];

/// The tips an audience still has to see, in list order.
pub fn tips_for(audience: &str, dismissed: &[String]) -> Vec<&'static Tip> {
    let floor = match audience {
        "off" => return Vec::new(),
        "text-editors" => 1,
        "debate-editors" => 2,
        _ => 3,
    };
    TIPS.iter().filter(|t| t.level >= floor && !dismissed.iter().any(|d| d == t.id)).collect()
}

/// A key as this computer writes it: `Mod-Shift-S` is ⌘⇧S on a Mac and
/// Ctrl+Shift+S elsewhere. Anything that isn't a key is returned as written.
pub fn key_label(key: &str, mac: bool) -> String {
    // The last key may itself be a hyphen (`Mod--`).
    let mut parts: Vec<&str> = match key.strip_suffix("--") {
        Some(rest) => rest.split('-').chain(["-"]).collect(),
        None => key.split('-').collect(),
    };
    let name = |p: &str| match p {
        "Mod" => Some(if mac { "⌘" } else { "Ctrl" }),
        "Shift" => Some(if mac { "⇧" } else { "Shift" }),
        "Alt" => Some(if mac { "⌥" } else { "Alt" }),
        _ => None,
    };
    if !parts.iter().any(|p| name(p).is_some()) {
        return key.to_string();
    }
    for p in &mut parts {
        *p = name(p).unwrap_or(p);
    }
    parts.join(if mac { "" } else { "+" })
}

/// A tip's text in pieces: (the text, whether it is a keycap).
pub fn pieces(text: &str, mac: bool) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        if a > 0 {
            out.push((rest[..a].to_string(), false));
        }
        out.push((key_label(&rest[a + 1..a + b], mac), true));
        rest = &rest[a + b + 1..];
    }
    if !rest.is_empty() {
        out.push((rest.to_string(), false));
    }
    out
}

/// A greeting other than `previous`; `random` picks it.
pub fn greeting(previous: Option<&str>, random: usize) -> &'static str {
    let pool: Vec<&str> = GREETINGS.iter().copied().filter(|g| Some(*g) != previous).collect();
    pool[random % pool.len()]
}

pub const GREETINGS: &[&str] = &[
    "Welcome back.",
    "Hello. What are we working on?",
    "Good to see you.",
    "Ready when you are.",
    "Let's cut some cards.",
    "Open a document to start, or pick up where you left off.",
    "Hello again.",
    "Nice to see you.",
    "Welcome in.",
    "Glad you're here.",
    "Good to have you back.",
    "Hi there. Where to?",
    "What's the plan?",
    "What are we cutting today?",
    "Let's get to work.",
    "Let's write something.",
];

pub const TIPS: &[Tip] = &[
    Tip { id: "undo-and-redo", level: 1, title: "Undo and Redo.", text: "{Mod-Z} undoes your last change and {Mod-Y} redoes it. Try things freely; you can always go back." },
    Tip { id: "save-early", level: 1, title: "Save early.", text: "{Mod-S} saves, and {Mod-Shift-S} saves a copy under a new name or in a different format." },
    Tip { id: "turn-on-autosave", level: 1, title: "Turn on autosave.", text: "The autosave button in the ribbon's File group saves for you as you work. It needs a {.cmir} file, CardMirror's own format." },
    Tip { id: "find-anything-in-the-document", level: 1, title: "Find anything in the document.", text: "{Mod-F} opens Find. {Mod-H} opens Find and Replace, which lets you swap out every example of a word or phrase with another." },
    Tip { id: "copy-cut-paste", level: 1, title: "Copy, cut, paste.", text: "{Mod-C} copies the selection, {Mod-X} cuts it, and {Mod-V} pastes it where your cursor is." },
    Tip { id: "select-a-word-or-a-paragraph-fast", level: 1, title: "Select a word or a paragraph fast.", text: "Double-click selects a word. Triple-click selects the whole paragraph." },
    Tip { id: "extend-a-selection-with-shift", level: 1, title: "Extend a selection with Shift.", text: "Click where the selection should start, then hold Shift and click where it should end." },
    Tip { id: "select-everything", level: 1, title: "Select everything.", text: "{Mod-A} selects the whole document." },
    Tip { id: "jump-a-word-at-a-time", level: 1, title: "Jump a word at a time.", text: "Hold Ctrl (Option on a Mac) with the left and right arrow keys to move by word, and with up and down to move by paragraph. Add Shift to select as you go." },
    Tip { id: "bold-and-italic", level: 1, title: "Bold and italic.", text: "{Mod-B} and {Mod-I} work on the selection, or switch the style on for what you type next." },
    Tip { id: "zoom-the-page", level: 1, title: "Zoom the page.", text: "{Mod-=} zooms in and {Mod--} zooms out. The zoom buttons are at the bottom right." },
    Tip { id: "indent-with-tab", level: 1, title: "Indent with Tab.", text: "{Tab} indents the current paragraph and {Shift-Tab} brings it back." },
    Tip { id: "the-outline-is-a-map", level: 1, title: "The outline is a map.", text: "The navigation pane is on the left. Click any heading to jump straight to it." },
    Tip { id: "forgot-a-shortcut", level: 1, title: "Forgot a shortcut?", text: "The keyboard button at the right of the ribbon lists every shortcut." },
    Tip { id: "run-any-command-by-name", level: 1, title: "Run any command by name.", text: "{Mod-Shift-Space} opens a search box. Type what you want to do and press Enter." },
    Tip { id: "spellcheck-is-off-on-purpose", level: 1, title: "Spellcheck is off on purpose.", text: "Debate evidence is full of names and jargon. Turn it on in Settings → General if you want it." },
    Tip { id: "a-crash-won-t-cost-you-your-work", level: 1, title: "A crash won't cost you your work.", text: "If CardMirror closes unexpectedly, it offers your unsaved documents back the next time it opens." },
    Tip { id: "search-the-settings", level: 1, title: "Search the settings.", text: "Settings has a search box at the top. Type a word like \"font\" or \"timer\" to find the option you want." },
    Tip { id: "four-heading-levels-four-keys", level: 2, title: "Four heading levels, four keys.", text: "{F4} Pocket, {F5} Hat, {F6} Block, {F7} Tag. Put the cursor in a line and press the key." },
    Tip { id: "function-keys-changing-brightness-or-volume", level: 2, title: "Function keys changing brightness or volume?", text: "On a laptop the F-keys may control the screen or sound instead. Turn on standard function keys in your system settings, or hold {Fn} while you press them." },
    Tip { id: "a-tag-makes-a-card", level: 2, title: "A tag makes a card.", text: "Press {F7} on the claim line. The cite and evidence underneath it become part of that card and move with it." },
    Tip { id: "cite-just-the-name-and-date", level: 2, title: "Cite just the name and date.", text: "Select the author's last name and the date, then press {F8}." },
    Tip { id: "the-four-formatting-keys", level: 2, title: "The four formatting keys.", text: "{F9} underlines, {F10} emphasizes, {F11} highlights, and {F12} clears formatting." },
    Tip { id: "paste-excerpts-with-f2", level: 2, title: "Paste excerpts with F2.", text: "{F2} pastes as plain text, so a web page's fonts and colors don't come along and bloat your file." },
    Tip { id: "condense-with-f3", level: 2, title: "Condense with F3.", text: "{F3} removes the line breaks and extra spaces from pasted text. With nothing selected it works on the card you're in." },
    Tip { id: "shrink-what-you-don-t-read", level: 2, title: "Shrink what you don't read.", text: "{Mod-8} shrinks the un-underlined text in a card. Press it again for smaller, and again to return to normal." },
    Tip { id: "grow-it-back", level: 2, title: "Grow it back.", text: "{Mod-Shift-8} reverses Shrink and returns the text to full size." },
    Tip { id: "no-selection-needed", level: 2, title: "No selection needed.", text: "Most card commands work on the card your cursor is in when nothing is selected." },
    Tip { id: "reuse-the-last-cite", level: 2, title: "Reuse the last cite.", text: "{Alt-F8} copies the cite from the previous card into the one you're in. Handy when cutting several cards from one article." },
    Tip { id: "fix-capitalization", level: 2, title: "Fix capitalization.", text: "{Shift-F3} cycles the selection through lowercase, UPPERCASE and Title Case." },
    Tip { id: "keep-paragraph-breaks-or-don-t", level: 2, title: "Keep paragraph breaks, or don't.", text: "The paragraph integrity toggle decides whether Condense removes all line breaks, or just extra ones. Turn paragraph integrity off if you need to fix text from PDFs that break every line." },
    Tip { id: "reorder-in-the-outline", level: 2, title: "Reorder in the outline.", text: "Drag a heading in the navigation pane to move it, with everything under it." },
    Tip { id: "move-several-headings-at-once", level: 2, title: "Move several headings at once.", text: "In the navigation pane, hold {Mod} or Shift and click to select several headings, then drag them together. Hold Ctrl (Option on a Mac) while you drag to copy instead of move." },
    Tip { id: "right-click-a-heading-in-the-outline", level: 2, title: "Right-click a heading in the outline.", text: "Cut, Copy and Delete there act on the heading and everything under it." },
    Tip { id: "move-a-card-without-the-mouse", level: 2, title: "Move a card without the mouse.", text: "{Mod-Alt-Up} and {Mod-Alt-Down} slide the card or section you're in past its neighbors." },
    Tip { id: "jump-heading-to-heading", level: 2, title: "Jump heading to heading.", text: "{PageUp} and {PageDown} move to the previous and next heading or tag." },
    Tip { id: "select-a-whole-section", level: 2, title: "Select a whole section.", text: "{Alt-A} selects the heading you're in and everything under it." },
    Tip { id: "show-less-of-the-outline", level: 2, title: "Show less of the outline.", text: "The 1, 2, 3 and 4 buttons at the top of the navigation pane set how deep the outline goes." },
    Tip { id: "build-a-speech-by-sending", level: 2, title: "Build a speech by sending.", text: "Mark a document as the speech doc, then press the {backtick} key in any file to send the current card to it." },
    Tip { id: "read-mode-at-the-podium", level: 2, title: "Read mode at the podium.", text: "The eye button hides everything you don't read aloud and locks the keyboard, so a stray key can't change your file." },
    Tip { id: "send-a-clean-copy", level: 2, title: "Send a clean copy.", text: "{Mod-Alt-S} saves a send doc: your speech without comments, analytics or undertags." },
    Tip { id: "two-file-formats", level: 2, title: "Two file formats.", text: "Work in {.cmir}, which is what autosave and crash recovery use. Save as {.docx} to share with Word and Verbatim users. Use {.docx} to share with anyone outside your team." },
    Tip { id: "time-the-round", level: 2, title: "Time the round.", text: "The timer button in the ribbon opens speech and prep clocks." },
    Tip { id: "standardize-highlighting", level: 2, title: "Standardize highlighting.", text: "The Doc menu can change every highlight in the document to one color in a single step." },
    Tip { id: "analytics-and-undertags-are-built-in", level: 3, title: "Analytics and undertags are built in.", text: "{Mod-F7} makes an analytic and {Mod-F8} an undertag (a note-to-self about a card that you don't want to send to your opponent)." },
    Tip { id: "highlight-just-the-acronym", level: 3, title: "Highlight just the acronym.", text: "{Alt-F11} highlights the first letters of the selected words (the U and S of United States). {Alt-F10} does the same with emphasis." },
    Tip { id: "smart-shrink", level: 3, title: "Smart Shrink.", text: "{Mod-Alt-8} shrinks a card in one pass: paragraphs with nothing underlined go very small, and the rest shrink only between the underlining." },
    Tip { id: "search-everything", level: 3, title: "Search everything.", text: "{Mod-Shift-Space} searches your files, Quick Cards, commands and settings from one box. Start with {f}, {q}, {c} or {s} and a space to search just one of them." },
    Tip { id: "tell-cardmirror-where-your-files-are", level: 3, title: "Tell CardMirror where your files are.", text: "Add your debate folders under Settings → Files → File search folders to search them from within the editor." },
    Tip { id: "pull-one-card-or-block-out-of-a-file-without-opening-it", level: 3, title: "Pull one card or block out of a file without opening it.", text: "In the search box, find the file with {f} and a space, press Tab to search inside it, then Enter to insert the card at your cursor." },
    Tip { id: "pin-the-files-you-use-every-round", level: 3, title: "Pin the files you use every round.", text: "In the file search, {Alt-P} pins the selected file to the top of the results." },
    Tip { id: "browse-your-folders", level: 3, title: "Browse your folders.", text: "{/} and a space in the search box browses your file-search folders. {/c} starts in the current file's folder." },
    Tip { id: "switch-windows-with-ctrl-tab", level: 3, title: "Switch windows with Ctrl-Tab.", text: "It lists your open CardMirror windows, most recent first. Press Enter to go back to the last one, or type part of a name." },
    Tip { id: "quick-cards", level: 3, title: "Quick Cards.", text: "Save a card or block you use all the time, give it tags, and insert it into any document from the search box ({q} and a space)." },
    Tip { id: "park-a-card-on-the-dropzone", level: 3, title: "Park a card on the dropzone.", text: "{Mod} with the {backtick} key sends a card to a holding shelf at the bottom left. Pull it back out wherever you need it." },
    Tip { id: "drag-a-card-off-the-page", level: 3, title: "Drag a card off the page.", text: "Hold {Mod-Shift-Alt} and drag a card to move it. You can pick different keys in Settings → Keyboard shortcuts." },
    Tip { id: "three-documents-side-by-side", level: 3, title: "Three documents side by side.", text: "The multi-doc workspace puts up to three files in one window. {Mod-1}, {Mod-2} and {Mod-3} switch between them." },
    Tip { id: "two-views-of-one-document", level: 3, title: "Two views of one document.", text: "New Window opens a second view of the same file, so you can read one part while you edit another." },
    Tip { id: "know-how-long-it-takes-to-read", level: 3, title: "Know how long it takes to read.", text: "The bar at the bottom shows how long the highlighted text takes to read aloud. Set your speaking speed in Settings → General." },
    Tip { id: "mark-where-you-stopped", level: 3, title: "Mark where you stopped.", text: "In read mode, press Space or Enter to drop a \"Marked\" note at the cursor. {Mod-Alt-M} then saves just the marked cards." },
    Tip { id: "highlight-and-background-are-separate", level: 3, title: "Highlight and background are separate.", text: "Background color ({Mod-F11}) looks like highlighting but is never touched by highlight commands. Convert other teams' highlighting to background color to \"lock\" it while you add your own." },
    Tip { id: "private-notes", level: 3, title: "Private notes.", text: "{Mod-Shift-N} attaches a note to the selection. Notes stay on your computer and are left out of files you share." },
    Tip { id: "flashcards-from-your-evidence", level: 3, title: "Flashcards from your evidence.", text: "Build a flash card from a selection, then review from the Learn section of the home screen." },
    Tip { id: "show-a-section-in-two-places", level: 3, title: "Show a section in two places.", text: "A live view mirrors a section somewhere else and always stays current. A linked copy is editable and refreshes when you ask." },
    Tip { id: "go-back-in-time", level: 3, title: "Go back in time.", text: "With version history on (Settings → Files), Recover Previous Version shows earlier saves of a document and what each one contains." },
    Tip { id: "pull-a-new-card-out-of-an-old-one", level: 3, title: "Pull a new card out of an old one.", text: "Select a passage and press {Alt-Shift-F8} to make a new card below with the same tag and cite." },
    Tip { id: "rebuild-lost-paragraphs", level: 3, title: "Rebuild lost paragraphs.", text: "Repair Paragraph Integrity streamlines putting paragraph breaks back into a card that a PDF or a paste condensed." },
    Tip { id: "select-several-places-at-once", level: 3, title: "Select several places at once.", text: "Hold {Mod} and click or drag to add to the selection, then underline, highlight or copy them all together." },
    Tip { id: "find-groups-its-results", level: 3, title: "Find groups its results.", text: "Find lists matches by kind: tags, cites, body text. {Alt-F} lists them in document order instead." },
    Tip { id: "search-the-outline", level: 3, title: "Search the outline.", text: "The magnifier at the top of the navigation pane highlights the headings that match what you type." },
    Tip { id: "copy-every-card-by-one-author", level: 3, title: "Copy every card by one author.", text: "Put the cursor on a cite and run \"Copy All Cards With Matching Cite\" from the search box." },
    Tip { id: "change-any-shortcut", level: 3, title: "Change any shortcut.", text: "Settings → Keyboard shortcuts rebinds any command, and keyboard macros type a snippet of text on a key." },
    Tip { id: "take-your-settings-with-you", level: 3, title: "Take your settings with you.", text: "Settings → General can save all your settings to a file and import them on another computer, or from a coach." },
    Tip { id: "change-how-it-looks", level: 3, title: "Change how it looks.", text: "Settings → Appearance has themes, fonts and per-style colors. They change your screen only, never the document." },
    Tip { id: "number-your-cards", level: 3, title: "Number your cards.", text: "Card numbering shows a number beside each card without changing the document's text." },
    Tip { id: "pop-the-timer-out", level: 3, title: "Pop the timer out.", text: "The timer's pop-out button puts it in a small window that stays on top of everything else." },
    Tip { id: "snap-the-window", level: 3, title: "Snap the window.", text: "The Move Window commands snap CardMirror to a half or a corner of the screen." },
    Tip { id: "speech-doc-on-one-side-files-on-the-other", level: 3, title: "Speech doc on one side, files on the other.", text: "Arrange Windows lines up every CardMirror window around your speech doc. Choose the side in Settings → General." },
    Tip { id: "send-a-card-to-a-teammate", level: 3, title: "Send a card to a teammate.", text: "With collaboration on, drag a card onto the Send pill to deliver it to someone else's computer." },
    Tip { id: "edit-together", level: 3, title: "Edit together.", text: "Share a document to co-edit it live with a partner. Everything is end-to-end encrypted." },
    Tip { id: "let-ai-format-the-cite", level: 3, title: "Let AI format the cite.", text: "Select the raw citation text and press {Mod-Shift-X}." },
    Tip { id: "repair-a-bad-pdf-paste", level: 3, title: "Repair a bad PDF paste.", text: "{Mod-Shift-R} fixes broken words and stray characters in the selection." },
    Tip { id: "translate-a-selection", level: 3, title: "Translate a selection.", text: "{Mod-Shift-T} puts a translation of the selected text on the clipboard." },
    Tip { id: "talk-to-it", level: 3, title: "Talk to it.", text: "Turn on the experimental voice input mode in accessibility settings. {Alt-Shift-V} starts voice control: speak commands and dictate text." },
    Tip { id: "take-the-tour-again", level: 3, title: "Take the tour again.", text: "Run \"Take the UI Tour\" from the search box to replay the guided tour." },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiences_nest_and_checked_off_tips_go() {
        let n = |a: &str| tips_for(a, &[]).len();
        assert_eq!(n("text-editors"), TIPS.len());
        assert!(n("text-editors") > n("debate-editors") && n("debate-editors") > n("cardmirror") && n("cardmirror") > 0);
        assert_eq!(n("off"), 0);
        let first = tips_for("cardmirror", &[])[0].id.to_string();
        assert_ne!(tips_for("cardmirror", std::slice::from_ref(&first))[0].id, first);
    }

    #[test]
    fn keys_read_like_the_computers() {
        assert_eq!(key_label("Mod-Shift-S", true), "⌘⇧S");
        assert_eq!(key_label("Mod-Shift-S", false), "Ctrl+Shift+S");
        assert_eq!(key_label("Mod--", false), "Ctrl+-");
        assert_eq!(key_label(".cmir", true), ".cmir");
        assert_eq!(pieces("{Mod-Z} undoes.", false), [("Ctrl+Z".to_string(), true), (" undoes.".to_string(), false)]);
        for (i, _) in GREETINGS.iter().enumerate() {
            assert_ne!(greeting(Some(GREETINGS[0]), i), GREETINGS[0]);
        }
    }
}
