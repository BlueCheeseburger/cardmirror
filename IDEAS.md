# Pinned ideas

Ideas the user has pinned for later. **Not planned work: don't build any of
these until the user asks for that one.** Each has the problem, a likely
design, what it touches today, and the open questions to settle first.
Added 2026-12-07; both are for the **collaboration rework**, to be done
together.

Built since (removed from here): author search answers first, the reading bar
on the focused document, no reading bar in cross-ex, one color per person (from
the pairing code, never red), and dimmed dots on every document a partner is
in. Dropped: Logos in Search Everything (it already exists).

## 1. Timer and prep time shared in a co-editing session

Save for after the collaboration rework.

**Problem.** Partners in a session each run their own timer, so prep time
drifts and one person can't see how much the other has used.

**Likely design.**
- A **Share timer** toggle in the session menu. When it is on, the speech clock
  and both sides' prep balances belong to the room, not to each machine.
- Send events, not ticks. Each start, pause, reset or prep switch goes out as
  "clock X, running since this time, N ms left", and every machine counts down
  locally from that. Nothing is sent once a second, and a late joiner gets the
  current state straight away.
- Anyone can start or pause. The last change wins, and the timer shows who made
  it ("Paused by Sam").
- Today's timer is the same in every window of one app, so sharing only adds the
  room on top. It stays separate from each person's own speech presets.

**Touches.** `timer-state.ts` (the shared state), the session's Loro meta map or
presence channel (`collab-session.ts`), and `timer-ui.ts` (the shared look).

**Open questions.**
- Machine clocks differ by a second or two. Is "running since" good enough, or
  should the relay stamp the time?
- Should a partner on upstream CardMirror (with no shared timer) just keep their
  own clock?

## 2. Co-editing across several documents

Do with idea 1, as part of the collaboration rework.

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
