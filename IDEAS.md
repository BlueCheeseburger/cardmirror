# Pinned ideas

Ideas the user has pinned for later. **Not planned work: don't build any of
these until the user asks for that one.** Each has the problem, a likely
design, what it touches today, and the open questions to settle first.
Added 2026-12-07.

## 1. Timer and prep time shared in a co-editing session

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

## 2. Logos in Search Everything

**Today.** `g` searches only Logos, and `e g` searches all evidence. Since
1.18.2-bcb.2, a search that finds nothing ends with **Search Logos for "…"**.

**Directions to choose from.**
- **Mixed results:** with no prefix, show the top 2 or 3 Logos hits in their own
  **LOGOS** section under your own cards, loaded after the local results so
  local search stays instant.
- **Preview** a Logos card in the side preview (cite, then the highlighted text)
  before inserting it, as file cards already do.
- **Already have it:** mark a Logos hit whose tag and cite match a card in your
  files ("in Neg/Cap K"), so you don't paste a second copy.
- **Author search over Logos:** `a stein` could also bring Logos cards by Stein
  and Logos indicts of Stein.

**Open questions.** Rate limits and latency on the Logos API. Should mixed
results be a setting?

## 3. Author search: indicts and answers first

**Today** (`author-search.ts`, the `a` prefix), there are three groups in a
fixed order:
1. **CARDS BY STEIN**: cards whose cite names the author, newest file first.
2. **RESPONSES TO STEIN**: headings that name the author *and* contain an
   "attack word" (AT, A2, hack, biased, funded, reject, indict, …; editable in
   Settings). The most attack words comes first.
3. **HEADINGS THAT NAME STEIN**: headings that name the author with no attack
   word.

The pills are:
- **badges**: the author's name on their own cards, then **RESPONSE TO STEIN**
  or **NAMES STEIN**;
- **chips**: the attack words the heading matched, so you can see *why* it
  counted as a response.

It goes by wording only. A heading counts as an answer because of the words in
it, not because anything understood it.

**Idea.**
- Put **RESPONSES TO** first, since that is usually what you want mid-round.
  Possibly make the order a setting.
- Rank responses by strength (an "indict" or "hack" outranks a bare "AT") and by
  how recent they are.
- Count a card *under* a "Stein is wrong" block heading as a response even when
  its own tag doesn't name Stein.

**Open questions.** Should a year in the query ("stein 21") only narrow the
**CARDS BY** group, as now, or also the responses?

## 4. Reading-position bar on the focused document

**Today** (`pace-marker.ts`), the blue bar between the outline and the
document follows the **speech document**, and only falls back to the focused one
when there is none.

**Idea.** Draw it on the document you're looking at (the focused pane or
window), since that's the one you're reading from. Keep the speech doc's clock
driving it.

**Open question.** Should the bar hide on a focused document that isn't being
read (a blocks file you're only pulling from)? Perhaps show it only when the
focused doc is the speech doc or was opened from it.

## 5. No reading-position bar during cross-ex

**Problem.** The smallest speech preset is cross-ex (3:00). Nobody reads a doc
top to bottom in cross-ex, so the bar is just noise there.

**Idea.** A new setting, **Hide the reading-position bar during cross-ex**, on
by default. It sits next to the existing pace-guides setting (`paceGuides`).
"Cross-ex" means the shortest speech preset that is running, or a preset named
CX if presets get names.

**Open question.** Should it key on the shortest preset, or on a fixed length
(3 minutes or less)?

## 6. Co-editing across several documents, and a color for life

**Problems.**
- Inviting someone to a set of docs (a 1AC, its blocks and the 2AC frontlines)
  means one invite per doc.
- Your dot color is different in every doc. It comes from the per-document
  editing id (`peerColor` in `collab-cursors.ts`), so the same partner is green
  in one doc and orange in the next.

**Likely design.**
- **Invite to several docs at once:** pick the docs (or a whole window or
  workspace) and send one link. Joining it opens all of them, one room per doc,
  so each stays an ordinary session. Leaving can be per doc or all at once.
- **A color for life:** derive it from the user's own CardMirror code (the
  `cmk1.` code), or let them pick it once in Settings. Send it in presence, and
  use it for the dot, cursor and selection in every doc and session.
- **No red.** Red reads as an error or a warning, so no one's dot should be
  red. Today's color is any hue picked from the editing id (`hsl(h, 70%, 45%)`),
  so roughly one person in nine gets a red or red-pink dot. Skip hues from about
  345° to 20° (squeeze the rest of the wheel into what's left). The same goes for
  a chosen color: the picker leaves red out.
- **Works with upstream CardMirror:** the color is an extra presence field.
  Upstream peers that don't send it get the hash color from their id as now, and
  peers that don't know the field ignore it. The room format and relay don't
  change, so sessions between this fork and upstream keep working.

**Open questions.**
- Does upstream's presence decoder really ignore unknown fields? Check before
  relying on it.
- What happens when two people pick the same color (nudge the hue, or allow it)?
- The `cmk1.` code is a pairing secret, so derive a color from a *hash* of it,
  never send the code itself.

## 7. A partner's dot on every window they're in

**Today**, each session's dots show only with that session's own document,
so you can't tell from one window that your partner is busy in another doc.

**Idea.** For each person, show their dot on every window or pane of a doc they
are in. The doc they're focused on gets a full-strength dot, and the others get
a dimmed one (about 40% opacity), so you can see at a glance where everyone is.
This pairs with idea 6, since one color per person is what makes it readable.

**Open question.** Should hovering a dimmed dot say "Sam is in 2AC frontlines",
and clicking it jump there?
