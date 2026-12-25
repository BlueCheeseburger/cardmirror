# CardMirror Native (Rust edition) changelog

Releases of the native Rust edition, cut from the `cardmirror-rust` branch as
GitHub **pre-releases** tagged `native-vX.Y.Z-bcb.N` (Linux, macOS and, from 0.3.0,
Windows). The `## X.Y.Z-bcb.N` section matching the tag becomes the release
notes. The files on a release are only for updates: people get Native from the
Electron app, under **Settings → General → CardMirror Native**. The reasoning behind each change is in
[DETAILED_CHANGELOG.md](./DETAILED_CHANGELOG.md).

Only CardMirror Native's changes belong here. The Electron app (this fork's
`main` branch) and upstream CardMirror are in
[the main changelog](https://github.com/BlueCheeseburger/cardmirror/blob/main/CHANGELOG.md).
In 0.2.2 and earlier, "the desktop app" means the Electron app.

Native's version is that of the Electron release it matches, so both show the
same number and "Native" tells them apart: tag `native-v1.22.0-bcb.1`, title
"CardMirror Native v1.22.0-bcb.1". Another Native release that still matches the
same Electron release adds a number (`1.22.0-bcb.1.1`, then `.2`). 0.4.0 and
earlier used Native's own numbers; 0.4.0 also matched 1.19.0-bcb.1.

To cut one: set `version` under `[workspace.package]` in `rust/Cargo.toml`,
add its `## X.Y.Z-bcb.N — YYYY-MM-DD` section here, and push to `cardmirror-rust`.
The `Rust release` workflow sees a version with no release yet, builds the
Linux, Windows and Mac installers, tags the commit and publishes the pre-release. No tag push
needed.

## 1.22.0-bcb.1.1 — 2026-12-25

This release still matches the Electron app's 1.22.0-bcb.1. It makes switching between the two apps carry much more.

### Added
- **More comes with you from CardMirror, and goes back.** Switching now also takes your recent files and workspaces, pins, dictionary, save folders, flow presets, saved layout, and which files have autosave off or use lay reading speed. Windows and panes reopen as they were, or each document in its own window if Panes is off here. What you add or remove in one app shows up in the other the next time you switch. Going back this way needs CardMirror 1.22.2-bcb.1 or later.
- **A warning when a file has formatting CardMirror Native doesn't know.** A file saved by a newer CardMirror could lose that formatting without a word. Now you're told what it is and can open a copy without it. The original isn't changed.
- **Autosave and lay or flow reading speed are remembered for each file.** Both went back to the default each time you opened it.

### Fixed
- **Your flow comes along when you switch.** A flow you hadn't saved stayed behind, and a saved one opened without its latest changes. Now the open flow moves with everything in it, both ways. If both apps have a flow with unsaved changes, one opens and the other is kept, and a message says where.
- **Files save themselves after you switch, as they did in CardMirror.** Autosave started out off in Native even when your settings were copied.

## 1.22.0-bcb.1 — 2026-12-24

CardMirror Native now matches the Electron app's 1.22.0-bcb.1.

### Added
- **Switch between CardMirror and CardMirror Native with a button.** In the Electron app, **Settings → General → CardMirror Native** installs Native and opens it with your settings, open documents, quick cards, flashcards and plugins. API keys and pairing for shared documents are set up again. In Native, the same place has **Go back to CardMirror…**, which reopens your documents there. Both ask about unsaved changes first.
- **Import settings… takes a file from the Electron app.** Settings Native also has are copied over, including your keyboard shortcuts and custom styles. API keys and sign-ins are left out.
- **Hover select: format without dragging.** Turn it on with **Toggle Hover Select** (F1). Point at a word and press a format key to start, move to the last word, and press the format you want. The mouse wheel moves the end one word at a time. The keys and options are in **Settings → Accessibility**.
- **Hat mode: cut a card from the keyboard.** **Toggle Hat Mode** (Shift+F1) puts a letter on each word of a stretch of the card. Type one or two letters to pick words, then **K**, **L** or **;** to underline, emphasize or highlight them.
- **A precision key** makes the end of a selection exact to the letter while you hold it. Choose one for ordinary dragging under **Settings → Accessibility → Precision key for mouse drags**.
- **Downfile (experimental).** Keep your own copy of a canon file up to date: the canon and your copy open side by side, with buttons to add, replace, keep or move each difference. **Compare documents** uses the same window.
- **Round Mode** for debates where outside help isn't allowed. **Toggle Round Mode** in Search Everything blocks AI features and keeps a log on your computer of partners' edits and of cards you send and receive. **Export Round Mode Log** saves a report, and **Round Mode History** lists past rounds.
- **Theme colors.** **Settings → Appearance → Theme colors** tints the app with up to three colors of your own, with Depth, Intensity and Grain sliders. The title bar follows them on a Mac.
- **Flows for Public Forum and other events.** **Settings → Flow → Other debate formats → Speech columns** gives new flows Public Forum's speeches or columns you name yourself. **Aff first** on the flow's bar switches the order.
- **Follow a partner while co-editing.** Click a partner's colored dot and your view keeps their cursor on screen. Scrolling, **Esc** or another click stops it.
- **Open .xlsx flows from Finder or Explorer.** CardMirror Native is listed under **Open With** for them. Excel stays the default.
- **Tips on the home screen**, with arrows to step through them. Choose who they're for, or turn them off, in **Settings → General → Tips on the home screen**.
- **An ✕ on each Recent row** takes that file off the list.
- **Choose the keys held to drag from the page** in **Settings → General → Editor behavior**.
- **Refresh and unlink a linked copy from Search Everything.**
- **Card numbers can match the heading's color.** Turn on **Match heading** beside the number color in Settings.
- **Hide emphasis boxes in read mode**, with **Hide all emphasis borders in read mode**.
- **Put a limited text column at the left, center or right** with **Column position**, under **Maximum text width**.
- **Your own words around omitted text** when condensing with a warning.
- **Companion apps can send text into CardMirror Native.** Apps like ebb and Fast Debate Paste can add text and headings to your document, update a line they took from it, and jump back to it, as with the Electron app. The first time an app sends, you choose **Always Allow**, **Allow Once** or **Deny**. Your answers are listed under **Settings → Plugins → External apps**.
- **Tables show and keep their formatting.** Bold, highlighting, links, pictures, colors, alignment and column widths now show inside table cells, and you can use the ribbon and shortcuts on text in a cell. **Enter** starts a new line in the cell, **Tab** goes to the next cell, and the up and down arrows move between rows and out of the table.
- **Select several table cells at once.** Drag from one cell to another, Shift+click, or press **Shift** and an arrow at a cell's edge. Formatting, copy, cut, Delete, **Merge Cell Right** and the row and column commands then act on all of them.
- **Paste formatted text and whole tables into a table.** Text pasted into a cell keeps its formatting. Copied cells fill the cells from where you are, and the table grows if they don't fit.
- **Drag a column's border to change its width.** The new width is saved in .docx and .cmir files.
- **Tables copied from Word, spreadsheets and web pages paste as tables.** They used to turn into separate paragraphs.
- **Tables made from an image keep bold and italic.**
- **Color emoji on Windows.** Emoji there were drawn in one color.
- **Run benchmark** under **Settings → General → Performance benchmark**. It scrolls, jumps around and cuts a card in front of you, then gives your computer a score with the details. It works on a copy, so your document isn't touched.
- **Arrange Windows works with Panes on.** The speech document goes to one side, every other document stacks beside it, and they share the width set under **Settings → Workspace**.
- **Password-protected files from Word 2007** open with their password, as newer ones already did.
- **Custom Save can include your AI comments** as ordinary comments, with the new **Include AI comments (as comments)** box.
- **Plugins from any repository, for people who ask for it.** Starting CardMirror Native once with `--plugins=community-on` lets the installer accept any GitHub repository, like the Electron app's console switch; `--plugins=community-off` goes back to the curated list. Plugins run with full access to CardMirror and your documents, so only install ones you trust.
- **A fuller Find bar.** Find now has **Match case**, **Whole word** and **Search within selection**, a list of every result with the words around it, and a dot in the outline on headings with a match. It searches tables, and straight and curly quotes match each other.
- **Right-click a link** for **Open Link**, **Copy Link Address**, **Edit Link…** and **Remove Link**.
- **Click a footnote number to read the note.** A small panel shows it with **Edit** and **Delete**. It used to take a double-click.
- **Choose which drafts to recover after a crash.** A panel lists each unsaved draft with **Save**, **Open** and **Discard**. Drafts you skip are offered again next time. Before, it was all or nothing.
- **Save As… when you close a document with unsaved changes**, next to **Save** and **Don't save**. Press 1, 2 or 3 to pick.
- **Edit a quick card's text in Manage Quick Cards.** Pick a card, change it like a document with your usual style keys, and press **Save**. You can also tick several to delete or export, filter by tag, and use **Import…** and **Export all**.
- **Choose which quick cards Search Everything shows.** The tag button on the ribbon lists your tags. Tick the ones you want for the round and the rest stay out of the results.
- **The Inbox can filter, tick and block.** Filter by sender, date or tag, tick several messages to archive or delete them together, and stop a sender with **Block sender**. A search now looks in the Archive too. Messages can go straight to the speech document or the dropzone.
- **Paste a screenshot or a copied picture.** It goes in at the cursor. It used to do nothing.
- **Resize and move pictures.** Click a picture, then drag a corner to resize it or drag the picture to move it (hold **Ctrl**, or **Option** on a Mac, to copy). A small toolbar has **25%**, **50%**, **75%**, **Original size**, **Fit width**, **Alt text**, **Replace** and **Delete**.
- **Rename a file from its title.** Double-click the document's name, type a new one and press Enter. The file on disk is renamed in its folder, and another file is never replaced.
- **Pinch, or hold Ctrl and scroll, to zoom** the document in 10% steps.
- **Drag headings and cards with a line showing where they land.** Drag one heading, or several you have selected, within the outline, into the page, into another pane, or onto the dropzone or **Send**. Hold **Ctrl** (**Option** on a Mac) to copy. In the page, hold **Ctrl+Shift+Alt** (**Cmd+Shift+Option**) and drag a card. Items in the dropzone drag into the page too.
- **Drag a document by its title** to another pane, a new window or another open window. Targets show along the bottom while you drag. When a document arrives in another window, **Go back** takes you to the one it came from. A pane's list of documents can be put in a new order by dragging.
- **Problems are kept in a list.** When something fails, a red or amber count appears in the status bar. Click it to read, copy or dismiss each message, or to use **Save As…** when a file has gone missing.
- **Find files that moved.** Opening a missing file from the home screen offers **Locate…** and **Remove from Recents**. Closing a document with unsaved changes whose file is gone offers **Bind new filepath…**.
- **Drag a file out to another app** on a Mac or Windows. Drag the file badge, or the document's title, into Slack, Mail or a folder to share the saved file.
- **What's new after an update.** The release notes show once, the first time a new version opens. **What's new** under **Settings → General → About this install** shows them again.
- **Pick an icon for your custom ribbon buttons.** Under **Settings → Appearance → Custom ribbon buttons**, click the button at the start of a row and choose from the Electron app's 54 icons. Buttons you already had start with a star. They used to show as words.

### Changed
- **Releases no longer have files to download by hand.** Get CardMirror Native from the Electron app. If you already have it, it keeps updating itself. On Linux it is now only an AppImage: if you installed the .deb or pacman package, remove it and switch from the Electron app.
- **Settings match the Electron app's row for row.** No row is marked as not available any more.
- **The local cite model is more accurate.** A newer one downloads in the background while the one you have keeps working.
- **Search puts an exact phrase first.**
- **Join a Shared Flow… is in Search Everything** instead of the **New flow** pop-up.
- **The lines between flow cells show on any color.**
- **Highlight underlined text only** now also highlights underlined quotation marks, dashes and commas.
- **Print… opens your computer's print dialog.** On a Mac it opens over the document, without going through the browser. On Windows and Linux it uses Edge, Chrome or another Chromium browser in a small window, and your default browser if there is none. The page also matches the screen better: the same font, spacing and heading styles, and each pocket starts a new page.
- **Every window looks like the Electron app's.** Manage Quick Cards, the Inbox, flashcards, Cut Card, Table, Clean, Recover Previous Version, sharing, plugins, updates and the rest were plain boxes. They now have the same layout, colors and buttons, in light and dark.
- **Quick cards are searched in Search Everything.** The separate Quick Cards window is gone. Type **q** and a space to see only quick cards.
- **The everyday pop-ups look like the Electron app's:** adding a link, starting and picking a speech document, adding a quick card, naming a window, and the questions about closing, reloading and files changed on disk.
- **Add Quick Card has tag buttons.** Type a tag and press Enter, or click one you have used before. Notes are now added in **Manage Quick Cards…**.
- **Select Speech Document lists the documents of every window**, with the current one on top.
- **On a Mac, ⌘ and Option with the arrow keys work as in other apps.** ⌘ goes to the ends of the line or document and Option moves by word or paragraph. ⌘+Backspace deletes to the start of the line. Page Up and Page Down go to the previous and next heading.
- **Tab types a tab.** It indents only when a whole paragraph is selected, and Shift+Tab takes that back.
- **Updates install themselves.** After **Download update**, click **Update … ready — restart to install** in the status bar, or just quit: the new version takes the old one's place. This covers Mac, Windows and the Linux AppImage. Other Linux installs, and a Mac app run from its disk image, still open the installer. The first update that works this way is the one after this release: from 0.4.0, open the installer once more.
- **CardMirror Native now has the same version number as the Electron app it matches.** This release is **1.22.0-bcb.1**, and "Native" in its name tells the two apart. Earlier releases had their own numbers, up to 0.4.0. Updates work as before.

### Fixed
- **Importing settings applies your fonts right away.** They used to wait for a restart.
- **A flow row no longer grows when you click into a cell.**
- **Uninstalling on Windows no longer touches the Electron app's file type.** Both apps registered the same name for .cmir files, so removing one could break the other.
- **Buttons light up when you point at them.** Most buttons in dialogs and panels, the search button, the zoom percentage and buttons that were switched on didn't change at all. Now they do, as in the Electron app.
- **Read times are underlined when you point at them**, to show that a click switches to your lay-speaking times.
- **Wrapped and centered lines with a picture in them draw correctly.** The picture could cover the text or sit on the wrong line.
- **Folded headings in the outline stay folded when you edit above them.** The folds used to jump to other headings.
- **A quick card that points at a file is up to date when you insert it from Search Everything.** It inserted the last saved copy. Now it reads the file again first, as elsewhere.
- **Timer invitations in the Inbox can be joined.** They were listed without a name or a **Join** button.
- **Quitting with ⌘Q on a Mac no longer throws away unsaved work.** It closed the app without asking and removed the recovery copies too; so did Quit in the Dock and logging out. Now each window with unsaved changes asks first, and **Cancel** keeps everything open.
- **Pressing Enter near the top of a long document no longer lags.** Adding, removing or moving a paragraph made everything after it get laid out again, about 0.15 seconds in a very long file. Now it is as quick as typing, and so are Undo and Redo.
- **Editing a table no longer strips its formatting.** Changing a cell used to turn it into plain text, and saving a Word document as .cmir (or the reverse) did that to the whole table. Now only what you change changes, and comments and footnotes in cells are kept.
- **Line breaks inside a paragraph (Shift+Enter) show in the Electron app.** A .cmir saved in CardMirror Native ran those lines together when opened there. Save the file again to fix it.
- **Having several large documents open uses far less memory.** Each document you had looked at used to keep its whole text drawn in memory, about 1 GB for a very long file, until you closed it. Now only the part near where you are reading is kept drawn. With 7 copies of one 5.8 MB file open, memory drops from 7.9 GB to 0.7 GB.
- **Quick cards, flashcards, plugins and downloaded models are now really shared with the Electron app.** CardMirror Native was looking in the wrong folder, so it showed none of them. Anything you had already saved in CardMirror Native is merged in. While the Electron app is open, cards you add or review here are kept safe and join the shared library once it closes.
- **Importing the wrong settings file no longer resets your settings.** A file with no CardMirror settings in it used to put nearly everything back to the defaults and say it was imported. Now it says what is wrong and changes nothing.
- **Emoji with skin tones, flags, families and keycaps show as one emoji.** They used to show as their separate parts. The arrow keys, clicking and Backspace now treat each one as a single character, and emoji on a Mac no longer sit too high on the line.
- **"AI is editing here" shows between CardMirror Native and the Electron app.** While co-editing, each one only saw it from partners using the same edition.
- **Undo while co-editing no longer gives up when a partner's card is in the way.** If undoing your own change would also have removed a card your partner made, that card is put back and the rest of your undo goes through. Redo can no longer bring back a step that was skipped.
- **Uninstalling on Windows removes CardMirror Native from the "Open with" list for Word documents.**
- **Clicking the title of Manage Quick Cards no longer folds the window up.** The small arrow drawn over its title is gone.
- **Sending always takes whole cards.** With part of a card selected, sending to the speech document, saving a quick card and the dropzone took only that part. Now the selection grows to the whole card, so you see what goes. A new quick card is named after its block, hat or pocket.
- **Backspace and Delete no longer break up cards.** At the edge of a tag they could turn a card's text into loose text or join it to the wrong card. Removing an empty line no longer changes the style of the line after it.
- **Deleting or typing over several paragraphs keeps the rest as it was.** The leftover text could take on the wrong style or lose its card, and typed text now looks like what it replaced.
- **Pressing a style key twice keeps the style.** Pressing F7 on a tag turned it back into body text. Now it only clears a changed size, color or indent; **Clear** (F12) takes the style off.
- **Pasting several lines puts each on its own line.** The first and last used to run into the text around them, and lines pasted in a tag each became a new tag. They are now card text. Word cards pasted in the middle of a paragraph keep their tags.
- **Web pages paste more cleanly.** Sentences with links or bold in them no longer split into several lines, and highlighted words stay highlighted.
- **Right-clicking moves the cursor there**, so **Paste** in the menu goes where you clicked.
- **Bold works on analytics.** Pressing ⌘B or Ctrl+B there seemed to do nothing.
- **Condense, shrink and the font size commands match the Electron app** in what they change and where they leave the cursor. Shrinking no longer skips omissions unless you turn on **Shrink keeps protected text at Normal size** in Settings.
- **The space above each card matches the Electron app.** Cards sat too close to the line before them.
- **The bar beside a card is in the right place and color.** It was too far left, and too dark on a white page in dark mode.
- **Footnote numbers no longer leave a gap after them**, and are the same size as in the Electron app.
- **The outline highlights where you are even when that heading is folded away.** The nearest heading above it is highlighted instead.

## 0.4.0 — 2026-12-18

This release fixes read mode, ports every setting the Electron app has, and brings a long list of look-and-feel fixes from a side-by-side check against the Electron app.

### Added
- **Every setting from the Electron app now works.** The rows marked **Not in CardMirror Native yet** are gone: style typography, line and paragraph spacing, style colors, text alignment, color overrides, the interface font, smart paste, the cursor after pasting a card, condense after **Paste Text**, inserting headings after the current section, Redo repeating your last command, the Logos condense, shrink and highlight choices, the color-vision friendly palette, annotation underline shapes, highlight and background color names in the status bar, the Undo button after saving a Send or Read doc, the nav pane and ribbon options, and the rest.
- **Linked copies look like the Electron app's.** Point at one and a teal bar with a link icon shows at its left (dotted for a live view; amber when the source can't be found). Click the bar for the Electron app's menu: the source file and section, when it last synced, **Open source file**, **Refresh from source**, **Check for updates**, **Re-pick source…**, **Unlink** and **Delete**.
- **The grey bar beside a card** shows when you point at the card, as in the Electron app.
- **Copy Dropbox file path** on the file badge's right-click menu, for a document in your Dropbox folder.
- **Calibri and other Office fonts show correctly** even when they aren't installed: CardMirror Native now carries the same metric-compatible fonts as the Electron app (Carlito for Calibri, Caladea for Cambria, Tinos for Times New Roman, Arimo for Arial, and others).

### Changed
- **Read mode matches the Electron app line for line.** Pictures are hidden, words no longer run together where hidden text was, underlines and emphasis boxes no longer show on hidden text or land in the wrong place, and lines are spaced as in the Electron app.
- **The Reading view turns pages like the Electron app:** a short slide between pages, the page number pill at the bottom, arrows at the edges when you point there, and the same margins. A trackpad swipe left or right turns one page.
- **Scrolling feels like the Electron app's:** trackpad scrolling follows your fingers instead of gliding on.
- **Save As looks like the Electron app's dialog,** with its headings, radio buttons, key badges and footer buttons, and the file name already selected.
- **The pane's stack button sits left of the document name,** right of the speech mark, and its list marks the speech document with a microphone, shows the open one in bold, and has a close button on each row.
- **Open in New Window opens a real window** on a Mac instead of a tab in the same window.
- **Color emoji draw in color** (on macOS and Linux), and the small empty box that followed some emoji is gone.
- **Long links break at hyphens,** as in the Electron app.

### Fixed
- **Word tables with links or pictures keep their rows and columns.** Opening such a .docx used to turn the table into plain paragraphs, and saving lost the table for good; now the table, its links and its pictures save back to Word.

## 0.3.0 — 2026-12-13

This release brings in what was new in the Electron app up to 1.19.0-bcb.1, and is the first with a Windows installer and a Mac app that runs on both Apple Silicon and Intel.

### Added
- **The flow is built in.** Flow a round in a spreadsheet docked under your document: aff and neg columns, a list of flow tabs where the outline goes, arrows between cells, find, undo, and cells that link back to the card they came from. It saves as an .xlsx that opens in Excel and in the Electron app. Its colors, text size, row height, typeface and autosave are in **Settings → Flow**.
- **Search Everything does much more.** It suggests a spelling when nothing matches (**Did you mean**), groups an author's cards from your files with Logos results, searches flows, opens a path you paste, switches settings on and off, and lets you pin or exclude files. You can also pick the file and heading for a linked copy or quick card in the bar.
- **Share your timer with a partner.** Invite them from the **Send** pill and both timers stay together. Either of you can leave, and the owner can end it.
- **Send and Receive are floating pills** at the bottom left, beside the dropzone, as in the Electron app.
- **Keep one inbox on two of your own computers.** Link them under **Settings → Collaboration → Mirror your inbox on your other machine**: what either one receives shows up on both, along with your tags, notes, read marks and archiving. Both need this version or a recent Electron app.
- **Cites can be formatted on your own computer.** Download the local cite model once (about 2.1 GB) under **Settings → Comments & AI → Local cite model** and turn on local cites; no API key is needed. If you already have it from the Electron app, it is used as is. A reply that names an author or year your text doesn't have is refused and the cite is left alone.
- **Opening a file that is already open asks** whether to go to it or open a second view. A second view is the same document: type in either and both change.
- **The home screen lists your flows and recent exports.**
- **Unlink** on a quick card cuts its tie to the file it came from.

### Changed
- **Three panes look like the Electron app's.** Each pane has its own title bar (speech mark, stack, slot number, Save, Autosave, Expand, outline, Close), a footer with its read times, **+ New** and **+ Open file**, and its own outline. New and Open ask which slot, or a new window.
- **The reading-position marker is a pill,** and text before it can be faded.
- **Analytics, undertags and highlights use the Electron app's default sizes and colors.**
- **The speech document's title bar is cream,** as in the Electron app, and the speech mark in a title bar stays hidden until you point at it.
- **Partners' colors are the same on every computer,** and a partner who is in another document has a hollow dot.
- **Settings has the Electron app's exact layout.** Every tab now lists the same sections and settings, in the same order and with the same names and descriptions. Settings Native doesn't have yet are shown dimmed and marked **Not in CardMirror Native yet**. The **Keyboard** tab opens the **Keyboard shortcuts** screen, as in the Electron app. **General** now also has **About this install**, **Crash dumps** and **Back up settings** (export and import your settings).
- **The Auto-Scroll popup matches the Electron app's:** a card in the bottom-right corner with the pace in words per minute between slower and faster buttons, and **Stop**. Drag it anywhere; it stays where you leave it.
- **A Mac menu bar like the Electron app's:** CardMirror (About, Settings…, Hide, Quit), File (with Open Recent), Speech, Edit, View, Window and Help, with the same items and shortcuts.
- **The Home screen matches the Electron app's:** the same tile sizes and corners, full-width workspace buttons, bordered workspace rows and colored CMIR / DOCX chips, and the Bulk convert tile.
- **Settings matches the Electron app's layout and wording:** the same dialog size, header, tabs and section order; rows with the Electron app's titles and descriptions (about 70 settings); and search that shows only the matching settings.
- **Word Count, Flashcards, Compare and Clean look like the Electron app's dialogs,** and dialogs open centered in the window.
- **Text spacing matches the Electron app's:** its line heights and heading margins, so a document lines up with the Electron app line for line.
- **The document title in the blue bar is left-aligned,** as in the Electron app.
- **The theme follows your system, like the Electron app.** The ribbon's light/dark button is gone; **Settings → Appearance → Theme** offers System (default), Light and Dark.
- **Documents look like the Electron app's:** Times New Roman by default, Block headings centered, emphasis boxed, and the Electron app's spacing around headings.
- **The ribbon matches the Electron app's:** the right-hand group is Keyboard, Settings, Timer and Home, and the browser-only Paste Text button is gone, leaving room for the comments and flashcards group.
- **Settings is closer to the Electron app's dialog:** the Electron app's tabs (including Accessibility), its checkbox, number-box and segmented-button styles, and search that filters settings across every tab.
- **The window now has the Electron app's layout.** The File / Collaborate menu bar is gone (both menus are on the ribbon's right-click menu), the outline runs the full height on the left, and the blue document title bar and the status bar sit beside it. The title bar has the speech mark, Save, Autosave, hide-outline and Close; click the name to switch documents.
- **The text fills the window** with 20 px either side instead of a centered 780 px column (set Text width to get a narrower one).
- **Ribbon and outline colors now match the Electron app in both themes.** The ribbon uses the Electron app's panel grey (it was a shade off), the outline has its own header band with a rule under it, and dark-mode links use the Electron app's blue.
- **Settings looks like the Electron app's dialog.** It is a wide window over a dimmed backdrop, with a search box and a row of tabs (General, Files, Appearance, Editing, Keyboard, Comments & AI, Collaboration, Plugins) instead of a sidebar and one long page. The search box jumps to the tab of the first section whose name matches.
- **Settings rows match the Electron app's layout.** Most checkboxes, sliders and choices are now a row with a title and a grey description on the left and the control on the right, with a rule between rows. The hover tips became the descriptions.
- **The Home screen has a Convert tile.** It turns a .docx into a .cmir, or a .cmir into a .docx, saved beside the original (an existing file is never overwritten).
- **More of Settings uses the row layout:** updates, voice, AI, history, reading, colors, custom styles and the card cutter settings.
- **The app icon is the Electron app's folder icon in red**, so the two are easy to tell apart. Only the colour changed: the folder's shape, size and outline are the same, and on a Mac it sits in the same rounded tile as the Electron app in the Dock, including when run without being installed.
- **The status bar** has the icon-only Search pill and `- 100% +` zoom buttons, as in the Electron app.
- **The ribbon hides groups in the Electron app's order** when the window is narrow, so the speech group no longer disappears first.

### Fixed
- **Undo in a co-editing session can take back a reordered outline.** Undoing a reorder after your partner had deleted a card could remove a different card; now the cards only go back to where they were.
- **Folding headings works with several panes open.** The outline used to unfold them again at once.
- **Shrink All no longer shrinks further each time you run it.**
- **Create Reference keeps each part of the card at its own size.** Cites and other larger text used to shrink as if they were body text and come out too small; now every part shrinks by the set amount from the size it actually shows at, as in the Electron app. Text that already had a background color keeps it instead of turning grey.
- **Background colors show their faint dots behind the text,** as in the Electron app. The dots used to be drawn over the letters and broke the outline of boxed emphasis into a dashed line.
- **The app no longer uses a CPU core while it sits idle.** It redrew about 120 times a second even when nothing changed; now it redraws only when something does (about twice a second, for the blinking cursor), which saves battery.

## 0.2.2 — 2026-12-03

### Added

- **A dark mode switch.** The moon button at the top right of the ribbon turns dark mode on (it becomes a sun to switch back), and **Settings → Appearance** has a **Dark mode** checkbox.

### Changed

- **The document stays white in dark mode.** Dark mode now darkens the window around the page (ribbon, nav pane, status bar, Home screen), but the page itself stays white with black text, so cards look the way they print and highlights look the way they do in Word.

## 0.2.1 — 2026-12-03

### Fixed

- **The Linux downloads now start.** 0.2.0's AppImage, .deb and Arch package installed but did nothing when opened: they were built against a newer system library (glibc 2.43) than almost any Linux has. They're now built to run on Ubuntu 22.04, Debian 12, Fedora 36, Arch and anything newer. If you installed 0.2.0, install this one by hand; 0.2.0 can't run, so it can't update itself.
- **Installs beside the regular CardMirror app without clashing.** The program is now called `cardmirror-native` (menu entry **CardMirror Native**), so it no longer takes over the regular app's `cardmirror` command and menu entry on Linux.

### Known gaps

- The Apple Silicon Mac build is set up but only ships in a release when GitHub has a Mac machine free to build it; check the files below for a **.dmg**.
- No Intel Mac or Windows build yet.

## 0.2.0 — 2026-12-03

The first Linux preview of CardMirror Native, the Rust rewrite. It installs
beside the regular CardMirror app and doesn't touch its settings.

### Added

- **Opens and saves .docx and .cmir** with Verbatim's styles and keys (F3 to F12), so files go back and forth with Verbatim and the desktop app.
- **Looks like the desktop app.** The same icon ribbon, colors (light and dark), nav pane with the **1 2 3 4** depth buttons, Home screen and **Settings** window.
- **Most of the desktop app's tools:** the speech doc and **Send to speech**, read mode and the paged **Reading view**, the timer, find and **Search Everything**, the card cutter, condense and shrink, highlighting and color pickers, quick cards, flashcards, comments and private notes, card sharing, co-editing sessions with the desktop app, the three-pane workspace and several windows, plugins, voice control and the AI tools (with your own key).
- **Updates itself from these pre-releases.** When a newer Linux preview is out, a chip appears in the status bar; the installer is downloaded, checked against its published SHA-256 and opened. **Settings → Updates** controls it.

### Known gaps

- Linux only for now; macOS and Windows builds come later.
- Some desktop features aren't ported yet (see the Rust edition README).
