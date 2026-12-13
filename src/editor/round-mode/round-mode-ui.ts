/**
 * Round Mode's controls: the two confirmations and the log export. Fork:
 * Round Mode is reached only through Search Everything (Toggle Round Mode,
 * Export Round Mode Log); there is no ribbon button and no Settings section.
 */

import { getHost } from '../host/index.js';
import { settings } from '../settings.js';
import { showToast } from '../toast.js';
import {
  loadRoundMode,
  readRoundLog,
  roundAppInfo,
  roundModeActive,
  roundModeAvailable,
  roundModeState,
  startRoundMode,
  stopRoundMode,
  clearPastRounds,
  subscribeRoundMode,
} from './round-mode.js';
import { formatElapsed } from './round-store.js';
import { formatRoundTime, renderRoundReport, type RoundContact } from './round-report.js';
import { machineIdForCode } from './round-hash.js';

/** What Round Mode turns off, named feature by feature. Deliberately a
 *  list of what is blocked, never of what is left on. */
const AI_LINE =
  'These AI features are blocked: Ask AI, Repair Text, AI translation, generating alt text or a table from an image, and drafting flashcards.';

function onSince(now = Date.now()): string {
  const a = roundModeState().active;
  return a ? `on for ${formatElapsed(now - a.startedAt)}, since ${formatRoundTime(a.startedAt)}` : 'off';
}

/** Write the round's report wherever the user chooses. Resolves true
 *  when a file was saved. */
export async function exportRoundLog(): Promise<boolean> {
  const active = roundModeState().active;
  if (!active) {
    showToast('Round Mode is off: there is no log to export.');
    return false;
  }
  const { lines, verdict } = await readRoundLog();
  const round = roundModeState().active;
  if (!round) return false;
  // Match declared machine ids to this device's contacts.
  const byRid = new Map<string, RoundContact>();
  const byCode = new Map<string, RoundContact>();
  for (const p of settings.get('pairingPartners')) {
    const contact = { name: p.name, code: p.code };
    byCode.set(p.code, contact);
    const rid = await machineIdForCode(p.code);
    if (rid) byRid.set(rid, contact);
  }
  const now = Date.now();
  const text = renderRoundReport({
    active: round,
    lines,
    verdict,
    past: roundModeState().past,
    now,
    app: roundAppInfo(),
    contactForRid: (rid) => byRid.get(rid) ?? null,
    contactForCode: (code) => byCode.get(code) ?? null,
  });
  const d = new Date(now);
  const two = (n: number): string => String(n).padStart(2, '0');
  const name = `round-mode-report-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}.txt`;
  const saved = await getHost().saveAs(name, new TextEncoder().encode(text), {
    filters: [{ name: 'Text', extensions: ['txt'] }],
  });
  if (saved) showToast(verdict.ok ? 'Round Mode report saved' : 'Round Mode report saved (the log failed its check; see the report)');
  return saved !== null;
}

async function confirmStart(): Promise<void> {
  const { promptForChoice } = await import('../text-prompt.js');
  const choice = await promptForChoice<'on'>({
    message: 'Turn on Round Mode?',
    detail:
      'Until you turn it off:\n' +
      `• ${AI_LINE}\n` +
      '• CardMirror keeps a log on this device of edits other people make in co-editing sessions you have open, and of cards you send and receive. The log is never sent anywhere; you can export it yourself.\n' +
      '• The time you turned it on is kept, through restarts and crashes.',
    detailInline: true,
    buttonsFromLeft: true,
    choices: [{ value: 'on', label: 'Turn on Round Mode', primary: true }],
  });
  if (choice === 'on') {
    await startRoundMode();
    if (roundModeActive()) showToast('Round Mode is on');
    else showToast("Round Mode could not be turned on: this device can't store its record.");
  }
}

async function confirmStop(): Promise<void> {
  const { promptForChoice } = await import('../text-prompt.js');
  for (;;) {
    if (!roundModeActive()) return;
    const choice = await promptForChoice<'export' | 'off'>({
      message: 'Turn off Round Mode?',
      detail: `Round Mode has been ${onSince()}.\n\nAI features become available again, and the start and end times of this round are kept.`,
      emphasis: "Turning it off deletes this round's log. It cannot be recovered. Export it first if anyone may ask to see it.",
      detailInline: true,
      buttonsFromLeft: true,
      choices: [
        { value: 'export', label: 'Export the log first…' },
        { value: 'off', label: 'Turn off and delete the log', primary: true },
      ],
    });
    if (choice === 'export') {
      await exportRoundLog();
      continue; // back to the question, with the log exported or not
    }
    if (choice === 'off') {
      await stopRoundMode();
      showToast("Round Mode is off; this round's log was deleted");
    }
    return;
  }
}

let asking = false;
/** The toggle: confirm, then turn Round Mode on or off. */
export async function toggleRoundMode(): Promise<void> {
  if (!roundModeAvailable() || asking) return;
  asking = true;
  try {
    await loadRoundMode();
    if (roundModeActive()) await confirmStop();
    else await confirmStart();
  } finally {
    asking = false;
  }
}

/** How many past rounds the history dialog lists (newest first). */
const HISTORY_SHOWN = 15;

/** Round Mode History (fork; Search Everything, or a click on the pill):
 *  whether a round is on, the past rounds' start and end times, and the
 *  way to clear them. Turning a round off and exporting its log are offered
 *  here too while one is on. */
export async function showRoundModeHistory(): Promise<void> {
  if (!roundModeAvailable()) return;
  await loadRoundMode();
  const { active, past } = roundModeState();
  const lines: string[] = [];
  lines.push(active ? `Round Mode is ${onSince()}. ${active.count} log ${active.count === 1 ? 'record' : 'records'} so far.` : 'Round Mode is off.');
  lines.push('');
  if (past.length === 0) {
    lines.push('No past rounds on this device.');
  } else {
    lines.push(`Past rounds on this device (${past.length}), newest first:`);
    for (const p of [...past].reverse().slice(0, HISTORY_SHOWN)) {
      lines.push(`• ${formatRoundTime(p.startedAt)}  to  ${formatRoundTime(p.endedAt)}  (${formatElapsed(p.endedAt - p.startedAt)})`);
    }
    if (past.length > HISTORY_SHOWN) lines.push(`…and ${past.length - HISTORY_SHOWN} earlier (all of them are in an exported report).`);
  }
  lines.push('');
  lines.push("Only each round's start and end times are kept, on this device. A round's log is deleted when the round ends.");
  type Pick = 'off' | 'export' | 'clear';
  const choices: Array<{ value: Pick; label: string; primary?: boolean }> = [];
  if (active) {
    choices.push({ value: 'export', label: 'Export the log…' });
    choices.push({ value: 'off', label: 'Turn off Round Mode…' });
  }
  if (past.length > 0) choices.push({ value: 'clear', label: 'Clear past rounds' });
  const { promptForChoice } = await import('../text-prompt.js');
  const choice = await promptForChoice<Pick>({
    message: 'Round Mode History',
    detail: lines.join('\n'),
    detailInline: true,
    buttonsFromLeft: true,
    choices,
    cancelLabel: 'Close',
  });
  if (choice === 'export') await exportRoundLog();
  else if (choice === 'off') await toggleRoundMode();
  else if (choice === 'clear') {
    const sure = await promptForChoice<'yes'>({
      message: 'Clear past rounds?',
      detail: `The start and end times of ${past.length} past ${past.length === 1 ? 'round' : 'rounds'} are deleted from this device. This cannot be undone.`,
      detailInline: true,
      buttonsFromLeft: true,
      choices: [{ value: 'yes', label: 'Clear past rounds', primary: true }],
      cancelLabel: 'Cancel',
    });
    if (sure === 'yes') {
      await clearPastRounds();
      showToast('Past rounds cleared');
    }
  }
}

/** "1:05" for an hour and five minutes, "0:42" for 42 minutes. */
export function roundPillElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 60000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

/** The small pill at the right of the status bar while a round is on
 *  (fork): a red dot, "Round Mode" and how long it has been on. Hover for
 *  when it started; click for Round Mode History. Hidden while off. */
export function installRoundModePill(): void {
  if (!roundModeAvailable()) return;
  const bar = document.getElementById('status-bar');
  if (!bar || document.getElementById('round-mode-pill')) return;
  const pill = document.createElement('button');
  pill.id = 'round-mode-pill';
  pill.type = 'button';
  pill.className = 'status-segment pmd-round-pill';
  pill.hidden = true;
  const dot = document.createElement('span');
  dot.className = 'pmd-round-pill-dot';
  dot.setAttribute('aria-hidden', 'true');
  const label = document.createElement('span');
  label.className = 'pmd-round-pill-text';
  pill.append(dot, label);
  pill.addEventListener('click', () => void showRoundModeHistory());
  // On the right, before the notice and update chips.
  bar.insertBefore(pill, document.getElementById('notice-chip') ?? null);
  let timer: number | null = null;
  const refresh = (): void => {
    const a = roundModeState().active;
    pill.hidden = !a;
    document.documentElement.classList.toggle('pmd-round-mode-active', !!a);
    if (!a) {
      if (timer !== null) window.clearInterval(timer);
      timer = null;
      return;
    }
    label.textContent = `Round Mode · ${roundPillElapsed(Date.now() - a.startedAt)}`;
    pill.title = `Round Mode is ${onSince()}. Click for Round Mode History.`;
    pill.setAttribute('aria-label', `Round Mode is ${onSince()}`);
    // The elapsed time ticks once a minute while a round is on.
    timer ??= window.setInterval(refresh, 30000);
  };
  refresh();
  subscribeRoundMode(refresh);
  void loadRoundMode().then(refresh);
}
