// @vitest-environment jsdom
/**
 * Shared timer (fork, 2026-12-07), against an in-process relay. One side is
 * this app (the real timer state and shared-timer module); the partner is
 * played by a second rooms client posting and reading the room directly.
 */
import { describe, it, expect, beforeAll, afterAll, beforeEach, afterEach, vi } from 'vitest';

const sent = vi.hoisted(() => ({ items: [] as Array<{ codes: string[]; item: unknown; opts: unknown }> }));
vi.mock('../../src/editor/pairing/relay-client.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/pairing/relay-client.js')>();
  return {
    ...mod,
    relayClient: {
      send: async (codes: string[], item: unknown, opts: unknown) => {
        sent.items.push({ codes, item, opts });
        return { ok: codes.length, fail: 0, authFail: 0 };
      },
    },
  };
});
const dialogs = vi.hoisted(() => ({ confirm: true, choice: null as string | null, confirmed: [] as string[] }));
vi.mock('../../src/editor/text-prompt.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/text-prompt.js')>();
  return {
    ...mod,
    confirmDialog: async (message: string) => {
      dialogs.confirmed.push(message);
      return dialogs.confirm;
    },
    promptForChoice: async () => dialogs.choice,
  };
});
vi.mock('../../src/editor/toast.js', () => ({ showToast: vi.fn() }));

import { settings } from '../../src/editor/settings.js';
import { showToast } from '../../src/editor/toast.js';
import {
  applySharedTimerState,
  getTimerState,
  loadSpeechPreset,
  markTimerExpired,
  pauseTimer,
  resetTimer,
  setTimerVisible,
  startTimer,
  subscribeTimerActions,
  setSharedTimerLink,
} from '../../src/editor/timer-state.js';
import {
  endSharedTimer,
  joinSharedTimer,
  leaveSharedTimer,
  localizeFields,
  parseTimerMessage,
  shareTimerWith,
  sharedTimerMenu,
  type TimerMessage,
} from '../../src/editor/collab/shared-timer.js';
import { parseTimerInvite, TIMER_INVITE_MIN_VERSION } from '../../src/editor/pairing/timer-invite.js';
import { decodeShareCode, decryptBlob, encodeShareCode, encryptBlob, generateRoomKeyBytes, importRoomKey } from '../../src/editor/collab/collab-crypto.js';
import { RoomsClient, RoomsError } from '../../src/editor/collab/room-client.js';
import { startRoomsMock, type RoomsMock } from './_rooms-mock.js';
import { sleep } from './_loro-helpers.js';

let mock: RoomsMock;
let partner: RoomsClient;

beforeAll(async () => {
  (window as unknown as { electronAPI?: unknown }).electronAPI = {};
  mock = await startRoomsMock();
  partner = new RoomsClient({ baseUrl: () => mock.url, token: () => mock.token });
  settings.set('pairingRelayUrl', mock.url);
  settings.set('pairingRelayToken', mock.token);
  settings.set('pairingEnabled', true);
  settings.set('pairingDisplayName', 'Sam');
});
afterAll(async () => {
  await mock.close();
});
beforeEach(() => {
  sent.items = [];
  dialogs.confirm = true;
  dialogs.choice = null;
  dialogs.confirmed = [];
  vi.mocked(showToast).mockClear();
  resetTimer();
});
afterEach(async () => {
  await leaveSharedTimer({ quiet: true });
});

/** Read the room as the partner: every message, decrypted, in order. */
async function readRoom(code: string): Promise<TimerMessage[]> {
  const d = decodeShareCode(code)!;
  const key = await importRoomKey(d.keyBytes);
  const res = await partner.fetchUpdates(d.roomId, 0);
  const out: TimerMessage[] = [];
  for (const u of res.updates) {
    const m = parseTimerMessage(await decryptBlob(key, u.blob));
    if (m) out.push(m);
  }
  return out;
}
async function postAsPartner(code: string, msg: TimerMessage): Promise<void> {
  const d = decodeShareCode(code)!;
  const key = await importRoomKey(d.keyBytes);
  await partner.postUpdate(d.roomId, await encryptBlob(key, new TextEncoder().encode(JSON.stringify(msg))));
}
const lastState = (msgs: TimerMessage[]) => [...msgs].reverse().find((m) => m.t === 'state') as Extract<TimerMessage, { t: 'state' }>;
async function until(cond: () => boolean, ms = 4000): Promise<void> {
  const t0 = Date.now();
  while (!cond()) {
    if (Date.now() - t0 > ms) throw new Error('timed out');
    await sleep(25);
  }
}

describe('timer-state hooks', () => {
  it('a press is an action; a partner state, an expiry and the panel are not', () => {
    const seen: number[] = [];
    const off = subscribeTimerActions(() => seen.push(1));
    loadSpeechPreset(8);
    expect(seen.length).toBe(1);
    applySharedTimerState({ speechBaseRemainingMs: 5000, speechTotalMs: 5000 });
    markTimerExpired();
    setTimerVisible(true);
    setTimerVisible(false);
    expect(seen.length).toBe(1);
    off();
  });

  it('hiding the panel pauses your own timer, but not a shared one', () => {
    loadSpeechPreset(8);
    setTimerVisible(true);
    startTimer();
    setTimerVisible(false);
    expect(getTimerState().running).toBe(false);
    setTimerVisible(true);
    setSharedTimerLink({ code: 'cmshare1.x.y', guestPass: null, role: 'member', hostName: 'X', owner: 'nobody', status: 'offline' });
    startTimer();
    setTimerVisible(false);
    expect(getTimerState().running).toBe(true);
    setSharedTimerLink(null);
    pauseTimer();
  });
});

describe('clocks', () => {
  const base = { mode: 'speech' as const, running: true, speechBaseRemainingMs: 480000, affPrepBaseRemainingMs: 0, negPrepBaseRemainingMs: 0, expiredMode: null, stopwatch: false, speechStopwatchBaseMs: 0, speechTotalMs: 480000 };
  it('a live update keeps the elapsed time it was sent with, whatever the clocks say', () => {
    // Sender's clock: started at 1000, sent at 4000 (3 s in). Ours reads 900000.
    const out = localizeFields({ ...base, runningSince: 1000 }, 4000, 4000 + 200);
    expect(4200 - out.runningSince!).toBe(3000);
  });
  it('a catch-up (old update) trusts the clocks', () => {
    const out = localizeFields({ ...base, runningSince: 1000 }, 4000, 600000);
    expect(out.runningSince).toBe(1000);
  });
  it('junk is not a message', () => {
    const enc = (o: unknown) => new TextEncoder().encode(JSON.stringify(o));
    expect(parseTimerMessage(enc({ v: 2 }))).toBeNull();
    expect(parseTimerMessage(new Uint8Array([1, 2, 3]))).toBeNull();
    expect(parseTimerMessage(enc({ v: 1, t: 'nope', id: 'a', from: 'b' }))).toBeNull();
  });
});

describe('sharing your timer (Send pill)', () => {
  it('creates the shared timer from yours, invites, keeps everyone in step, and can end it', async () => {
    loadSpeechPreset(8);
    await shareTimerWith({ codes: ['cmk1.david'], label: 'David' });

    // The invite: a timer-invite item with the room, the floor and your name.
    expect(sent.items).toHaveLength(1);
    const item = sent.items[0]!.item as { type: string; sliceJson: unknown };
    const invite = parseTimerInvite(item as never)!;
    expect(invite.from).toBe('Sam');
    expect((sent.items[0]!.opts as { minReceiverVersion: string }).minReceiverVersion).toBe(TIMER_INVITE_MIN_VERSION);
    const link = getTimerState().shared!;
    expect(link.role).toBe('host');
    expect(link.code).toBe(invite.code);
    await until(() => getTimerState().shared?.status === 'synced');

    // The room starts with your 8:00.
    await until(() => false, 300).catch(() => {});
    expect(lastState(await readRoom(invite.code)).s.speechTotalMs).toBe(480000);

    // The partner presses Start: you follow.
    const t = Date.now();
    await postAsPartner(invite.code, {
      v: 1, t: 'state', id: 'p1', from: 'david', name: 'David', sentAt: t,
      s: { ...lastState(await readRoom(invite.code)).s, running: true, runningSince: t },
    });
    await until(() => getTimerState().running);

    // You press Pause: the partner sees it.
    pauseTimer();
    await until(() => false, 400).catch(() => {});
    expect(lastState(await readRoom(invite.code)).s.running).toBe(false);

    // Sharing again doesn't start a second shared timer: it invites to this one.
    await shareTimerWith({ codes: ['cmk1.dash'], label: 'Dash' });
    expect(parseTimerInvite(sent.items[1]!.item as never)!.code).toBe(invite.code);

    // The partner says hello and bye: you're told.
    await postAsPartner(invite.code, { v: 1, t: 'bye', id: 'p2', from: 'david', name: 'David', sentAt: Date.now() });
    await until(() => vi.mocked(showToast).mock.calls.some((c) => c[0] === 'David left the shared timer'));

    // End it for everyone: the room is gone and your timer is your own.
    await endSharedTimer();
    expect(getTimerState().shared).toBeNull();
    const d = decodeShareCode(invite.code)!;
    await expect(partner.fetchUpdates(d.roomId, 0)).rejects.toBeInstanceOf(RoomsError);
  }, 20000);
});

/** A partner's shared timer: a room with one state in it. */
async function partnersTimer(fields: Partial<Extract<TimerMessage, { t: 'state' }>['s']> = {}): Promise<string> {
  const { roomId } = await partner.createRoom();
  const code = encodeShareCode(roomId, generateRoomKeyBytes());
  await postAsPartner(code, {
    v: 1, t: 'state', id: 'h1', from: 'david', name: 'David', sentAt: Date.now(),
    s: { mode: 'speech', running: false, runningSince: null, speechBaseRemainingMs: 300000, affPrepBaseRemainingMs: 480000, negPrepBaseRemainingMs: 480000, expiredMode: null, stopwatch: false, speechStopwatchBaseMs: 0, speechTotalMs: 300000, ...fields },
  });
  return code;
}

describe('joining from the Receive pill', () => {
  it('your timer takes theirs; leaving keeps the time as your own', async () => {
    const code = await partnersTimer();
    expect(await joinSharedTimer({ code, guestPass: null, from: 'David' })).toBe(true);
    expect(getTimerState().speechTotalMs).toBe(300000);
    expect(getTimerState().shared?.role).toBe('member');
    // They're told you joined.
    await until(() => false, 300).catch(() => {});
    expect((await readRoom(code)).some((m) => m.t === 'hello' && m.name === 'Sam')).toBe(true);

    await leaveSharedTimer();
    expect(getTimerState().shared).toBeNull();
    expect(getTimerState().speechTotalMs).toBe(300000);
    expect((await readRoom(code)).some((m) => m.t === 'bye')).toBe(true);
  }, 15000);

  it('asks before replacing a running timer of your own; No keeps the invite', async () => {
    const code = await partnersTimer();
    loadSpeechPreset(8);
    startTimer();
    dialogs.confirm = false;
    expect(await joinSharedTimer({ code, guestPass: null, from: 'David' })).toBe(false);
    expect(dialogs.confirmed[0]).toMatch(/switches to David's/);
    expect(getTimerState().shared).toBeNull();
    expect(getTimerState().running).toBe(true);
    pauseTimer();
  });

  it('one shared timer at a time: joining another asks to leave this one', async () => {
    const a = await partnersTimer();
    const b = await partnersTimer({ speechTotalMs: 180000, speechBaseRemainingMs: 180000 });
    expect(await joinSharedTimer({ code: a, guestPass: null, from: 'David' })).toBe(true);
    dialogs.confirm = false;
    expect(await joinSharedTimer({ code: b, guestPass: null, from: 'Dash' })).toBe(false);
    expect(decodeShareCode(getTimerState().shared!.code)!.roomId).toBe(decodeShareCode(a)!.roomId);
    dialogs.confirm = true;
    expect(await joinSharedTimer({ code: b, guestPass: null, from: 'Dash' })).toBe(true);
    expect(decodeShareCode(getTimerState().shared!.code)!.roomId).toBe(decodeShareCode(b)!.roomId);
    expect(getTimerState().speechTotalMs).toBe(180000);
    // Joining the one you're in just says so.
    expect(await joinSharedTimer({ code: b, guestPass: null, from: 'Dash' })).toBe(true);
    expect(vi.mocked(showToast).mock.calls.some((c) => /already in Dash's/.test(String(c[0])))).toBe(true);
  }, 15000);

  it('a timer that has ended: the row is used up', async () => {
    const code = await partnersTimer();
    await partner.deleteRoom(decodeShareCode(code)!.roomId);
    expect(await joinSharedTimer({ code, guestPass: null, from: 'David' })).toBe(true);
    expect(getTimerState().shared).toBeNull();
  });

  it('when the host ends it, you are told and your timer is your own again', async () => {
    const code = await partnersTimer();
    await joinSharedTimer({ code, guestPass: null, from: 'David' });
    await until(() => getTimerState().shared?.status === 'synced');
    await partner.deleteRoom(decodeShareCode(code)!.roomId);
    await until(() => getTimerState().shared === null, 6000);
    expect(vi.mocked(showToast).mock.calls.some((c) => /David ended the shared timer/.test(String(c[0])))).toBe(true);
  }, 15000);

  it('the menu: a member can only leave', async () => {
    const code = await partnersTimer();
    await joinSharedTimer({ code, guestPass: null, from: 'David' });
    dialogs.choice = 'leave';
    await sharedTimerMenu();
    expect(getTimerState().shared).toBeNull();
  });
});
