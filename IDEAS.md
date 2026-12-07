# Pinned ideas

Ideas the user has pinned for later. **Not planned work: don't build any of
these until the user asks for that one.** Each has the problem, a likely
design, what it touches today, and the open questions to settle first.
Added 2026-12-07.

Built since (removed from here): author search answers first, the reading bar
on the focused document, no reading bar in cross-ex, one color per person (from
the pairing code, never red), dimmed dots on every document a partner is
in, and the shared timer. Dropped: Logos in Search Everything (it already
exists).

## 1. Co-editing across several documents

Part of the collaboration rework. A shared timer now exists on its own (Send pill → timer button); a multi-doc session could offer to share one.

**Problem.** Inviting someone to a set of docs (a 1AC, its blocks and the 2AC
frontlines) means one invite per doc.

**Likely design.** Pick the docs (or a whole window or workspace) and send one
link. Joining it opens all of them, one room per doc, so each stays an
ordinary session. Leaving can be per doc or all at once.

**Already in place.** Each person's color comes from their pairing code
(`collab/user-color.ts`), so the same partner has the same color in every doc,
and a partner stays (dimmed) on every doc of theirs they aren't focused on.

**Must stay compatible with upstream CardMirror.** One room per doc and the
existing invite format mean an upstream user can still join each doc on its
own. A multi-doc invite needs an upstream-readable fallback, such as a list of
ordinary single-doc invites.

**Open questions.** What does a partner who joins only some of the docs see?
And should ending the session for one doc end it for all?
