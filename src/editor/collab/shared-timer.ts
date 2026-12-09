/**
 * Shared timer (fork, 2026-12-07): one timer for several people, kept in
 * step through a small room on the relay.
 *
 * How it works:
 *   - A shared timer is a relay room of its own (no document), with its own
 *     key. Whoever shares first (the Send pill's timer button) creates it and
 *     is its host; an invite (pairing/timer-invite.ts) carries the room and
 *     key to each partner, who joins from the Receive pill.
 *   - Every press (start, pause, reset, a preset, a prep side, a typed time)
 *     posts the timer's shared fields as one encrypted update. Everyone
 *     applies every update in the relay's order, so the last press anyone
 *     made is the one everyone ends up with. Your own press shows at once;
 *     your own echo is skipped unless it is still your latest.
 *   - Times: a running clock is sent as "running since" on the sender's
 *     clock. A live update keeps the elapsed time it was sent with (so a
 *     machine whose clock is off still shows the same time left); a catch-up
 *     after joining or reconnecting trusts the clocks (minutes-old events
 *     have no better reference).
 *   - One window holds the connection (`shared.owner`); the app's other
 *     windows follow through the existing cross-window timer sync, and their
 *     presses reach the owner the same way. When the owner window closes,
 *     another takes over; after a restart the first window reconnects.
 *   - You are in one shared timer at a time, and while in it your timer IS
 *     the shared one: there is no separate timer of your own to start.
 *     Sharing again invites to the same one; joining another asks to leave
 *     this one first.
 *   - Leaving keeps the time where it is, as your own timer again. The host
 *     can also end it for everyone (the room is deleted; partners are told).
 *
 * Partners on CardMirror without shared timers never join, so nothing
 * changes for them.
 */

import { settings } from '../settings.js';
import { showToast } from '../toast.js';
import { confirmDialog, promptForChoice } from '../text-prompt.js';
import { RELAY_FIX_PATH } from '../relay-decline.js';
import {
  applySharedTimerState,
  getTimerState,
  setSharedTimerLink,
  sharedTimerFields,
  subscribeTimer,
  subscribeTimerActions,
  SHARED_TIMER_FIELDS,
  type SharedTimerFields,
  type SharedTimerLink,
  type TimerState,
} from '../timer-state.js';
import { decodeShareCode, decryptBlob, encodeShareCode, encryptBlob, generateRoomKeyBytes, importRoomKey } from './collab-crypto.js';
import { RoomStream, RoomsError, type RoomsClient } from './room-client.js';
import { ensureBakedRelay, relayClient, relayClientWithGuestPass } from './collab-relay.js';
import { collabEnabled } from './collab-gate.js';
import { relayClient as pairingRelayClient } from '../pairing/relay-client.js';
import { buildTimerInviteItem, TIMER_INVITE_MIN_VERSION, type TimerInvitePayload } from '../pairing/timer-invite.js';

/** This window, for `shared.owner`. */
const WINDOW_ID = `w${Math.random().toString(36).slice(2, 10)}`;
/** An update older than this when it arrives is treated as catch-up. */
const LIVE_MS = 5000;

/** One message in the room (encrypted JSON). */
export type TimerMessage =
  | { v: 1; t: 'state'; id: string; from: string; name: string; sentAt: number; s: SharedTimerFields }
  | { v: 1; t: 'hello' | 'bye' | 'end'; id: string; from: string; name: string; sentAt: number };

function myName(): string {
  return settings.get('pairingDisplayName').trim() || 'Your partner';
}

const newId = (): string => Math.random().toString(36).slice(2, 12);

/** A partner's state, with a running clock's start moved onto this
 *  machine's clock (see the header). Pure; exported for tests. */
export function localizeFields(s: SharedTimerFields, sentAt: number, now: number): SharedTimerFields {
  if (!s.running || s.runningSince === null) return { ...s };
  const age = now - sentAt;
  if (age >= 0 && age <= LIVE_MS) {
    const elapsedAtSend = Math.max(0, sentAt - s.runningSince);
    return { ...s, runningSince: now - elapsedAtSend };
  }
  return { ...s, runningSince: Math.min(s.runningSince, now) };
}

/** Parse and check a decrypted message; null when it isn't one. */
export function parseTimerMessage(bytes: Uint8Array): TimerMessage | null {
  try {
    const m = JSON.parse(new TextDecoder().decode(bytes)) as Record<string, unknown>;
    if (m['v'] !== 1 || typeof m['id'] !== 'string' || typeof m['from'] !== 'string') return null;
    const base = {
      v: 1 as const,
      id: m['id'],
      from: m['from'],
      name: typeof m['name'] === 'string' ? m['name'] : '',
      sentAt: typeof m['sentAt'] === 'number' ? m['sentAt'] : 0,
    };
    if (m['t'] === 'state') {
      const s = m['s'];
      if (!s || typeof s !== 'object') return null;
      const fields: Record<string, unknown> = {};
      for (const k of SHARED_TIMER_FIELDS) fields[k] = (s as Record<string, unknown>)[k];
      return { ...base, t: 'state', s: fields as SharedTimerFields };
    }
    if (m['t'] === 'hello' || m['t'] === 'bye' || m['t'] === 'end') return { ...base, t: m['t'] };
    return null;
  } catch {
    return null;
  }
}

// ── The connection (in the owner window only) ─────────────────────────

class Connection {
  private stream: RoomStream | null = null;
  private cursor = 0;
  private stopped = false;
  private posting = false;
  private queued: TimerMessage | null = null;
  /** The id of the newest state this window has sent (own echoes of older
   *  ones are skipped). */
  private latestOwnStateId: string | null = null;
  private unsubAction: (() => void) | null = null;
  /** Set when this window ended or left it, so the room's end isn't
   *  reported back as news. */
  quitting = false;

  constructor(
    readonly link: SharedTimerLink,
    private readonly client: RoomsClient,
    private readonly roomId: string,
    private readonly key: CryptoKey,
  ) {}

  /** Read what happened so far (the latest state wins), then go live. */
  async start(): Promise<void> {
    await this.catchUp();
    this.unsubAction = subscribeTimerActions((s) => this.onLocalAction(s));
    const o = this.client.opts;
    this.stream = new RoomStream({
      baseUrl: o.baseUrl,
      token: o.token,
      ...(o.routingCode ? { routingCode: o.routingCode } : {}),
      ...(o.credentials ? { credentials: o.credentials } : {}),
      roomId: this.roomId,
      callbacks: {
        onHello: () => {
          setStatus('synced');
          void this.catchUp().catch(() => {});
          this.flush();
        },
        onUpdate: (u) => void this.receive(u.seq, u.blob, true),
        onPresence: () => {},
        onEnded: () => this.ended(),
        onFull: () => {
          showToast('This shared timer is full.');
          void leaveLocally();
        },
        onDown: () => setStatus('offline'),
        onAuthDead: () => {
          if (this.client.opts.guestAuth) {
            showToast("The shared timer's pass stopped working; you've left it.");
            void leaveLocally();
          } else {
            setStatus('offline');
          }
        },
      },
    });
    this.stream.start();
  }

  stop(): void {
    this.stopped = true;
    this.stream?.stop();
    this.stream = null;
    this.unsubAction?.();
    this.unsubAction = null;
  }

  private async catchUp(): Promise<void> {
    for (let page = 0; page < 50; page++) {
      const res = await this.client.fetchUpdates(this.roomId, this.cursor);
      for (const u of res.updates) await this.receive(u.seq, u.blob, false);
      this.cursor = Math.max(this.cursor, res.lastSeq);
      if (!res.more) break;
    }
  }

  private async receive(seq: number, blob: Uint8Array, live: boolean): Promise<void> {
    if (this.stopped || seq <= this.cursor) return;
    this.cursor = seq;
    let msg: TimerMessage | null = null;
    try {
      msg = parseTimerMessage(await decryptBlob(this.key, blob));
    } catch {
      return; // not ours / corrupt: skip it alone
    }
    if (!msg) return;
    const mine = msg.from === WINDOW_ID || msg.from === getMachineId();
    if (msg.t === 'state') {
      // A live echo of an older press of ours: a newer one is on its way.
      // (In a catch-up, every state applies in order; the last one wins.)
      if (live && mine && msg.id !== this.latestOwnStateId) return;
      applySharedTimerState(localizeFields(msg.s, msg.sentAt, Date.now()));
      return;
    }
    if (!live || mine) return;
    const who = msg.name || 'Your partner';
    if (msg.t === 'hello') showToast(`${who} joined the shared timer`);
    else if (msg.t === 'bye') showToast(`${who} left the shared timer`);
  }

  private onLocalAction(s: TimerState): void {
    if (this.stopped || this.quitting) return;
    if (getTimerState().shared?.owner !== WINDOW_ID) return;
    this.send({ v: 1, t: 'state', id: newId(), from: getMachineId(), name: myName(), sentAt: Date.now(), s: sharedTimerFields(s) });
  }

  /** Post a message; while one is in flight, the newest waiting one
   *  replaces any older one (a press supersedes the one before). */
  send(msg: TimerMessage): void {
    if (msg.t === 'state') this.latestOwnStateId = msg.id;
    this.queued = msg;
    this.flush();
  }

  private flush(): void {
    if (this.posting || !this.queued || this.stopped) return;
    const msg = this.queued;
    this.queued = null;
    this.posting = true;
    void (async () => {
      try {
        await this.client.postUpdate(this.roomId, await encryptBlob(this.key, new TextEncoder().encode(JSON.stringify(msg))));
      } catch (err) {
        if (err instanceof RoomsError && err.status === 410) {
          this.ended();
          return;
        }
        // Offline or refused: keep it (unless something newer is waiting)
        // and try again on the next hello.
        this.queued ??= msg;
        setStatus('offline');
      } finally {
        this.posting = false;
      }
      if (this.queued && getTimerState().shared?.status === 'synced') this.flush();
    })();
  }

  /** Post a note and wait for it (leaving / ending say so first). */
  async postNow(msg: TimerMessage): Promise<void> {
    try {
      await this.client.postUpdate(this.roomId, await encryptBlob(this.key, new TextEncoder().encode(JSON.stringify(msg))), { keepalive: true });
    } catch {
      /* best effort */
    }
  }

  async deleteRoom(): Promise<void> {
    await this.client.deleteRoom(this.roomId);
  }

  private ended(): void {
    if (this.stopped) return;
    const by = getTimerState().shared?.hostName;
    if (!this.quitting) showToast(`${by ? `${by} ended` : 'The host ended'} the shared timer. Your timer is your own again.`);
    void leaveLocally();
  }
}

/** One id per app install, so a restart's reconnect recognises its own
 *  earlier posts. */
let machineId: string | null = null;
function getMachineId(): string {
  if (machineId) return machineId;
  try {
    machineId = localStorage.getItem('pmd-shared-timer-id');
    if (!machineId) {
      machineId = `m${Math.random().toString(36).slice(2, 12)}`;
      localStorage.setItem('pmd-shared-timer-id', machineId);
    }
  } catch {
    machineId = WINDOW_ID;
  }
  return machineId;
}

let conn: Connection | null = null;
let connecting = false;

function setStatus(status: 'synced' | 'offline'): void {
  const link = getTimerState().shared;
  if (link && link.status !== status && link.owner === WINDOW_ID) setSharedTimerLink({ ...link, status });
}

/** Stop the connection and drop the link; the time stays as it is. */
async function leaveLocally(): Promise<void> {
  conn?.stop();
  conn = null;
  if (getTimerState().shared) setSharedTimerLink(null);
}

function clientFor(link: SharedTimerLink): RoomsClient | null {
  // Own credentials outrank the pass (they're strictly more capable).
  return relayClient() ?? (link.guestPass ? relayClientWithGuestPass(link.guestPass) : null);
}

/** Make this window hold the connection when nobody does, and drop it when
 *  another window has taken over. Called on every timer change. */
let closing = false;
async function reconcile(): Promise<void> {
  if (closing) return;
  const link = getTimerState().shared;
  if (!link) {
    conn?.stop();
    conn = null;
    return;
  }
  if (link.owner && link.owner !== WINDOW_ID) {
    if (conn) {
      conn.stop();
      conn = null;
    }
    return;
  }
  if (conn || connecting) return;
  if (!link.owner) setSharedTimerLink({ ...link, owner: WINDOW_ID, status: 'offline' });
  connecting = true;
  try {
    await ensureBakedRelay();
    const decoded = decodeShareCode(link.code);
    const client = clientFor(link);
    if (!decoded || !client) {
      setStatus('offline');
      return;
    }
    const c = new Connection(link, client, decoded.roomId, await importRoomKey(decoded.keyBytes));
    conn = c;
    await c.start().catch((err: unknown) => {
      if (err instanceof RoomsError && (err.status === 410 || err.status === 404)) {
        showToast('The shared timer has ended. Your timer is your own again.');
        void leaveLocally();
      } else {
        setStatus('offline');
      }
    });
  } finally {
    connecting = false;
  }
}

let installed = false;
/** Boot hook (index.ts): follow the shared-timer link in this window. */
export function installSharedTimer(): void {
  if (installed) return;
  installed = true;
  subscribeTimer(() => void reconcile());
  void reconcile();
  // Hand the connection to another window when this one closes.
  window.addEventListener('pagehide', () => {
    const link = getTimerState().shared;
    if (link && link.owner === WINDOW_ID) {
      closing = true;
      conn?.stop();
      conn = null;
      setSharedTimerLink({ ...link, owner: null, status: 'offline' });
    }
  });
}

// ── What the UI calls ─────────────────────────────────────────────────

function preflight(): RoomsClient | null | false {
  if (!collabEnabled()) {
    showToast('Shared timers need collaboration turned on (Settings → Collaboration).');
    return false;
  }
  if (!settings.get('pairingEnabled')) {
    showToast('Card sharing is off, and timer invites travel through it.');
    return false;
  }
  return null;
}

/** The Send pill's timer button: share your timer with this partner or
 *  group. Starts a shared timer from yours when you aren't in one;
 *  otherwise invites them to the one you're in (you can't run two). */
export async function shareTimerWith(target: { codes: string[]; label: string; via?: string }): Promise<void> {
  if (preflight() === false) return;
  if (target.codes.length === 0) {
    showToast(`${target.label} has no pairing code yet`);
    return;
  }
  installSharedTimer();
  let link = getTimerState().shared;
  if (!link) {
    await ensureBakedRelay();
    const client = relayClient();
    if (!client) {
      showToast(`Sharing a timer needs a relay connection. ${RELAY_FIX_PATH}`);
      return;
    }
    let roomId: string;
    let guestPass: string | null;
    const keyBytes = generateRoomKeyBytes();
    try {
      ({ roomId, guestPass } = await client.createRoom());
    } catch {
      showToast("Couldn't reach the relay to share your timer.");
      return;
    }
    link = { code: encodeShareCode(roomId, keyBytes), guestPass, role: 'host', hostName: myName(), owner: WINDOW_ID, status: 'offline' };
    const c = new Connection(link, client, roomId, await importRoomKey(keyBytes));
    conn = c;
    setSharedTimerLink(link);
    // The room starts with your timer as it is now.
    c.send({ v: 1, t: 'state', id: newId(), from: getMachineId(), name: myName(), sentAt: Date.now(), s: sharedTimerFields(getTimerState()) });
    await c.start().catch(() => setStatus('offline'));
  }
  const payload: TimerInvitePayload = { code: link.code, guestPass: link.guestPass, from: myName() };
  const res = await pairingRelayClient.send(target.codes, buildTimerInviteItem(payload), {
    ...(target.via ? { via: target.via } : {}),
    minReceiverVersion: TIMER_INVITE_MIN_VERSION,
  });
  if (res.fail === 0) showToast(`Shared your timer with ${target.label} ✓`);
  else if (res.ok === 0) showToast(`Couldn't reach ${target.label}`);
  else showToast(`Shared your timer with ${target.label} (${res.fail} failed)`);
}

/** Join from a Receive-pill row. True when the row is used up (joined, or
 *  the timer no longer exists); false to keep it (cancelled, offline). */
export async function joinSharedTimer(invite: TimerInvitePayload): Promise<boolean> {
  if (preflight() === false) return false;
  const decoded = decodeShareCode(invite.code);
  if (!decoded) {
    showToast("This timer invite can't be read.");
    return true;
  }
  const who = invite.from || 'your partner';
  const cur = getTimerState().shared;
  if (cur) {
    const same = decodeShareCode(cur.code)?.roomId === decoded.roomId;
    if (same) {
      showToast(`You're already in ${who}'s shared timer.`);
      return true;
    }
    const ok = await confirmDialog(
      `You're in ${cur.role === 'host' ? 'a timer you shared' : `${cur.hostName || 'a partner'}'s shared timer`}. You can only be in one at a time.`,
      { title: `Leave it and join ${who}'s?`, okLabel: 'Leave and join' },
    );
    if (!ok) return false;
    await leaveSharedTimer({ quiet: true });
  } else {
    const s = getTimerState();
    const busy = s.running || s.speechBaseRemainingMs > 0 || s.stopwatch;
    if (busy) {
      const ok = await confirmDialog(
        `Your timer switches to ${who}'s, and stays in step with it until you leave.`,
        { title: `Join ${who}'s timer?`, okLabel: 'Join' },
      );
      if (!ok) return false;
    }
  }
  installSharedTimer();
  await ensureBakedRelay();
  const link: SharedTimerLink = { code: invite.code, guestPass: invite.guestPass, role: 'member', hostName: invite.from, owner: WINDOW_ID, status: 'offline' };
  const client = clientFor(link);
  if (!client) {
    showToast(`Joining a shared timer needs a relay connection. ${RELAY_FIX_PATH}`);
    return false;
  }
  const c = new Connection(link, client, decoded.roomId, await importRoomKey(decoded.keyBytes));
  try {
    conn?.stop();
    conn = c;
    setSharedTimerLink(link);
    await c.start();
  } catch (err) {
    conn = null;
    c.stop();
    setSharedTimerLink(null);
    if (err instanceof RoomsError && (err.status === 410 || err.status === 404)) {
      showToast(`${who}'s shared timer has already ended.`);
      return true;
    }
    showToast(`Couldn't reach ${who}'s shared timer. Try again in a moment.`);
    return false;
  }
  c.send({ v: 1, t: 'hello', id: newId(), from: getMachineId(), name: myName(), sentAt: Date.now() });
  showToast(`Joined ${who}'s timer`);
  return true;
}

/** Leave the shared timer: partners are told, and your timer keeps its
 *  time as your own. */
export async function leaveSharedTimer(opts: { quiet?: boolean } = {}): Promise<void> {
  const link = getTimerState().shared;
  if (!link) return;
  if (conn) {
    conn.quitting = true;
    await conn.postNow({ v: 1, t: 'bye', id: newId(), from: getMachineId(), name: myName(), sentAt: Date.now() });
  }
  await leaveLocally();
  if (!opts.quiet) showToast('Left the shared timer. Your timer is your own again.');
}

/** Host only: end the shared timer for everyone. */
export async function endSharedTimer(): Promise<void> {
  const link = getTimerState().shared;
  if (!link || link.role !== 'host') return;
  if (conn) {
    conn.quitting = true;
    await conn.postNow({ v: 1, t: 'end', id: newId(), from: getMachineId(), name: myName(), sentAt: Date.now() });
    try {
      await conn.deleteRoom();
    } catch {
      /* already gone, or offline: partners' own leave still works */
    }
  }
  await leaveLocally();
  showToast('Ended the shared timer for everyone.');
}

/** The icon's click and the command: what to do with the shared timer. */
export async function sharedTimerMenu(): Promise<void> {
  const link = getTimerState().shared;
  if (!link) {
    showToast("You're not in a shared timer. Share yours from the Send pill's timer button.");
    return;
  }
  const isHost = link.role === 'host';
  const pick = await promptForChoice<'leave' | 'end'>({
    message: isHost ? 'Your shared timer' : `${link.hostName || 'Your partner'}'s shared timer`,
    detail: isHost
      ? 'Leave it to keep your time as your own while the others carry on, or end it for everyone.'
      : 'Leaving keeps the time where it is, as your own timer again.',
    detailInline: true,
    choices: isHost
      ? [
          { value: 'end', label: 'End for everyone', primary: true },
          { value: 'leave', label: 'Leave' },
        ]
      : [{ value: 'leave', label: 'Leave shared timer', primary: true }],
  });
  if (pick === 'end') await endSharedTimer();
  else if (pick === 'leave') await leaveSharedTimer();
}
