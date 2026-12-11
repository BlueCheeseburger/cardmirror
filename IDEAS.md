# Pinned ideas

Ideas the user has pinned for later. **Not planned work: don't build any of
these until the user asks for that one.** Each has the problem, a likely
design, what it touches today, and the open questions to settle first.
Added 2026-12-07.

Built since (removed from here): author search answers first, the reading bar
on the focused document, no reading bar in cross-ex, one color per person (from
the pairing code, never red), dimmed dots on every document a partner is
in, and the shared timer. Dropped: Logos in Search Everything (it already
exists) and co-editing across several documents (2026-12-09).

## Flows with a customizable number of columns

- **Problem:** the flow has the seven policy speeches fixed
  (`FLOW_COLUMNS` in `src/editor/flow/flow-model.ts`).
- **Likely design:** columns stored per flow (names and side), with the
  current seven as the default; add, remove and rename from the column header.
- **Touches:** the model, the grid, `flow-xlsx.ts` (header row and import),
  side colors.
- **Open questions:** presets for other events (LD, PF)? Per flow or per tab?

Pinned 2026-12-10.

## Offer to flow a speech doc that was just opened

- **Problem:** opening the other team's speech doc in a window and then
  flowing it is two separate steps.
- **Likely design:** when a document opens (or arrives as a received card
  doc) in a window with the flow dock, a small prompt offers to send its
  cards to the flow (the ` path, on the whole document), into the column for
  the speech it looks like.
- **Touches:** document open paths in `index.ts` / `multi-pane-shell.ts`,
  `flow/flow-dock.ts` (`flowHandlesSpeechSend`), `flow/flow-receive.ts`.
- **Open questions:** which documents count (any opened, only speech docs,
  only received ones)? Which column (guess from the file name, e.g. "1NC")?
  Ask every time or a setting?

Pinned 2026-12-10.
