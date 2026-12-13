# CardMirror Native: known bugs

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day.
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Features that were never ported aren't bugs:
they're in [README.md, Not ported yet](./README.md#not-ported-yet).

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
