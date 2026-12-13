# CardMirror Native: known bugs and missing settings

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day, and
[settings that aren't ported yet](#settings-that-arent-ported-yet).
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Whole features that were never ported are in
[README.md, Not ported yet](./README.md#not-ported-yet).

## Word tables with links or pictures lose their grid

- **What happens:** opening a `.docx` with a table that contains a link or a
  picture turns that table into ordinary paragraphs, one per cell paragraph.
  Saving then writes the paragraphs, so the table is gone from the file. The app
  does say so when it opens the file: "N table(s) with links turned into
  paragraphs".
- **How bad:** the rows and columns are lost for good once you save over the
  original. Tables without links or pictures are fine.
- **Until it's fixed:** save such files under a new name, or edit them in the
  Electron app, which keeps every table.
- **Seen in:** "Semester 2 Final Study Guide.docx": 1 of 4 tables left after a
  save (the Electron app keeps all 4).
- **Cause:** `parse_table` in `crates/core/src/docx_import.rs` keeps a table as
  its original XML and writes it back unchanged. XML that has `r:id`, `r:embed`
  or `r:link` points at entries in the source file's relationships, which the
  exporter doesn't carry over, so those tables are flattened on purpose
  (`self_contained`, counted in `tables_flattened`) rather than saved broken.
- **Likely fix:** keep the relationships a table uses with the table (target,
  type, and the bytes for pictures), then on export add them to the new file and
  renumber the ids inside the XML. Check that editing a cell, and saving to
  `.cmir`, still work for such a table.
- **Done when:** that file opens without the notice and saves with all 4 tables
  and working links, with a test in `crates/core/tests/roundtrip.rs`.

Found 2026-12-12, in the Rust against Electron comparison.

## Settings that aren't ported yet

The Electron app's settings that CardMirror Native doesn't have, as of
2026-12-12: 63 that show dimmed in Settings as **Not in CardMirror Native yet**,
plus the **Run benchmark** button, plus 10 newer ones that don't show at all. The
name in brackets is the setting's key in `src/editor/settings.ts` on `main`; in
Native the dimmed rows are the `row::missing` calls in
`crates/app/src/app/settings_page.rs` (and `sharing.rs`). When one is ported,
replace that call with a working row and take it off this list.

The groups are a reading of the code, not a tested audit: check what Native does
today before starting on one.

### Native does it one fixed way (27, mostly small jobs)

The feature works, usually with the Electron app's default; only the choice is missing.

- [ ] Drag to rearrange (`dragInteractions`)
- [ ] Format nav pane entries by type (`formatNavPaneByType`)
- [ ] Nav pane text size (%) (`navFontScalePct`)
- [ ] Show extra formatting buttons (`showExtraFormattingButtons`)
- [ ] Ribbon tooltips (`ribbonTooltipMode`)
- [ ] Show character styles in ribbon (`showCharacterStyles`)
- [ ] Formatting panel (`formattingPanelMode`)
- [ ] Preview styles in formatting panel (`formattingPanelPreview`)
- [ ] Show numbering buttons in the ribbon (`showNumberingButtons`)
- [ ] Style typography (`displayTypography`)
- [ ] Line spacing (`lineHeight`)
- [ ] Paragraph spacing (`displayParagraphSpacing`)
- [ ] Style colors (`displayColors`)
- [ ] Underlines follow font color (`underlineFollowsFontColor`)
- [ ] Numbering color (`customColorOverrides`)
- [ ] Interface font (`uiFont`)
- [ ] Dragging selects whole words (`dragSelectsWholeWords`)
- [ ] Enter at the end of a structural style creates (`enterAfterPocket`)
- [ ] Smart paste conversion (`smartPasteConversion`)
- [ ] Cursor after pasting a card (`pasteCursor`)
- [ ] Find: category priority order (`findCategoryOrder`)
- [ ] Default file format for new documents (`defaultSaveFormat`)
- [ ] Default text style (`defaultTextStyle`)
- [ ] Dropping a document on an occupied pane swaps instead of stacking (`swapOnPaneDrop`)
- [ ] Default read length (`cardCutterReadTimeSec`)
- [ ] Steady text cursor (no blinking) (`disableCursorBlink`)
- [ ] Color overrides (`customColorOverrides`)

### The feature isn't in Native either (29)

- [ ] Navigation pane follows the cursor (`navFollowCursor`)
- [ ] Jump to doc top when read mode toggles (`jumpToDocTopOnReadModeToggle`)
- [ ] Redo repeats the last action (`repeatWithModY`)
- [ ] Find: remember the last search query (`findRememberLastQuery`)
- [ ] Every new line is an analytic (`enterAlwaysAnalytic`)
- [ ] Condense after Paste Text (F2) (`condenseOnPaste`)
- [ ] Insert at cursor: headings go after the current section (`insertHeadingsAfterSection`)
- [ ] Undo button after saving a Send, Read, Marked or Starred doc (`exportSaveUndo`)
- [ ] New speech documents open on the speech doc side (`newSpeechDocInSpeechSlot`)
- [ ] Mark the first document in the speech doc slot as the speech doc (`autoMarkSpeechSlotDoc`)
- [ ] Condense cards from Logos (`logosImportCondense`)
- [ ] Shrink cards from Logos (`logosImportShrink`)
- [ ] Highlight color for cards from Logos (`logosImportHighlight`)
- [ ] Text alignment (`styleAlignments`)
- [ ] Compact timer layout (`timerCompact`)
- [ ] Cite preview on hover (`showCitePreview`)
- [ ] Flashcards-due dot (`flashcardDueDot`)
- [ ] Show quick card buttons (`showQuickCardButtons`)
- [ ] Color-vision friendly palette (`colorVisionFriendly`)
- [ ] Distinguish annotations by underline shape (`annotationShapes`)
- [ ] Italicize analytic entries in the nav pane (`navAnalyticItalics`)
- [ ] Remove bold from cites (`unboldCites`)
- [ ] Override highlight color in display (`overrideHighlightColor`)
- [ ] Highlight override colors (`overrideHighlightSlots`)
- [ ] Override background color in display (`overrideShadingColor`)
- [ ] Background override colors (`overrideShadingSlots`)
- [ ] Show highlight & background color names in the status bar (`showCursorColorNames`)
- [ ] Onboarding doc for new documents (`showOnboardingStarter`)
- [ ] Inserts from external apps (`externalInsertPolicy`)

### Less needed in Native (7, and the benchmark)

- [ ] Document background (`docTheme`): the user asked for the page to stay white in dark mode, so ask before adding it
- [ ] Screen reader support (`accessibilityTreeEnabled`): it exists because of a Chromium crash, and Native doesn't use Chromium
- [ ] File search: auto-pin recent & frequent files (`pinAutoEnabled`): it keeps files in memory so they open instantly; Native already opens them fast
- [ ] Reduce motion (`reduceMotion`): Native has little or no animation to turn off
- [ ] Reduce animations in reading view (`readerReduceMotion`): no page-flip animation was found in Native
- [ ] Icon style (`iconSet`): Native only has the modern icons
- [ ] Fallback poll every (seconds) (`pairingPollSeconds`): only for relays without live push
- [ ] Run benchmark (a button, not a setting): it times the Electron app's own editor

### Newer on `main`, not shown in Native at all (10)

Native's list of names and descriptions (`crates/app/src/settings_meta.rs`) was
copied before these were added.

- [ ] New flow tabs (`flowDefaultLayout`)
- [ ] Aff column color (`flowAffColor`)
- [ ] Neg column color (`flowNegColor`)
- [ ] Flow text size (px) (`flowFontSize`)
- [ ] Flow row height (px) (`flowRowHeight`)
- [ ] Flow typeface (`flowTypeface`)
- [ ] Row numbers (`flowRowNumbers`)
- [ ] Send section titles (`flowSendSectionTitles`)
- [ ] Autosave flows (`flowAutosave`)
- [ ] Show marks as a flag pill (`markerPill`)

The nine flow settings need the Electron app's built-in flow ported first.

**Layout on this device** (`mobileLayout`) is left out on purpose: it only applies
to the web version.
