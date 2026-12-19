/**
 * A flow shared over the relay (co-flowing). The transport is the one
 * document co-editing uses: a room on the relay that stores and forwards
 * encrypted blobs, with a key that only the people holding the share code
 * have. What goes in the blobs is flow operations (flow-sync-ops.ts).
 *
 * One window runs the session (the dock picks it with a Web Lock); it joins
 * by replaying the room's log, then sends what you change and applies what
 * others send. Offline, changes wait and go when the connection is back.
 *
 * No DOM, so it can be tested against a real relay.
 */

import { base64ToBytes, bytesToBase64, decryptBlob, encryptBlob, generateRoomKeyBytes, importRoomKey } from '../collab/collab-crypto.js';
import { RoomStream, RoomsError, type RoomsClient } from '../collab/room-client.js';
import { peerColor } from '../collab/user-color.js';
import { cloneDoc, type FlowDoc } from './flow-model.js';
import {
  acceptOps,
  applyOps,
  diffDocs,
  emptyDoc,
  type Clock,
  type FlowOp,
  type Stamps,
} from './flow-sync-ops.js';

// ── The code you share ─────────────────────────────────────────────────────

const CODE_PREFIX = 'cmflow1';

function toBase64Url(bytes: Uint8Array): string {
  return bytesToBase64(bytes).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function fromBase64Url(s: string): Uint8Array {
  return base64ToBytes(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4));
}

/** `cmflow1.<room>.<key>`: not a document share code, so the document join
 *  flow never mistakes one for the other. */
export function encodeFlowCode(roomId: string, keyBytes: Uint8Array): string {
  return `${CODE_PREFIX}.${roomId}.${toBase64Url(keyBytes)}`;
}

/** Whether text pasted as a share code is meant for a flow (it may still be
 *  cut short; decodeFlowCode says). */
export function isFlowCode(text: string): boolean {
  return text.trim().startsWith(`${CODE_PREFIX}.`);
}

export function decodeFlowCode(code: string): { roomId: string; keyBytes: Uint8Array } | null {
  const parts = code.trim().split('.');
  if (parts.length !== 3 || parts[0] !== CODE_PREFIX || !/^[0-9a-f]{16,64}$/.test(parts[1]!)) return null;
  try {
    const keyBytes = fromBase64Url(parts[2]!);
    return keyBytes.byteLength === 32 ? { roomId: parts[1]!, keyBytes } : null;
  } catch {
    return null;
  }
}

// ── Session ────────────────────────────────────────────────────────────────

export type FlowSessionStatus = 'connecting' | 'live' | 'offline' | 'ended' | 'full' | 'auth';

export interface FlowPeer {
  id: string;
  color: string;
  sheetId: string;
  row: number;
  col: number;
  at: number;
}

export interface FlowSessionOptions {
  client: RoomsClient;
  roomId: string;
  keyBytes: Uint8Array;
  /** The flow as it is now. */
  getDoc(): FlowDoc;
  /** Other people changed the flow: here is the new one. */
  onRemote(doc: FlowDoc): void;
  onStatus?(status: FlowSessionStatus): void;
  onPeers?(peers: FlowPeer[]): void;
  /** Wait between retries of a failed send (ms), for tests. */
  retryMs?: number;
  /** Stream reconnect bounds, for tests. */
  streamOpts?: { minBackoffMs?: number; maxBackoffMs?: number };
}

const SEND_DELAY_MS = 120;
const PRESENCE_MS = 200;
const PRESENCE_BEAT_MS = 12_000;
const PRESENCE_TTL_MS = 40_000;
const OPS_PER_BLOB = 800;

export class FlowSession {
  readonly roomId: string;
  readonly code: string;
  /** This run's id (a new one each time the session connects). */
  readonly id: string;
  private readonly client: RoomsClient;
  private readonly keyBytes: Uint8Array;
  private key!: CryptoKey;
  /** What everyone agrees the flow is, as far as this machine knows. */
  private base: FlowDoc = emptyDoc();
  private stamps: Stamps = new Map();
  private clock: Clock;
  private seq = 0;
  private outbox: FlowOp[] = [];
  private sendTimer: ReturnType<typeof setTimeout> | null = null;
  private sending = false;
  private retryMs: number;
  private stream: RoomStream | null = null;
  private catching = false;
  private again = false;
  private stopped = false;
  private status: FlowSessionStatus = 'connecting';
  private peers = new Map<string, FlowPeer>();
  private cursor: { sheetId: string; row: number; col: number } | null = null;
  private presenceTimer: ReturnType<typeof setTimeout> | null = null;
  private beat: ReturnType<typeof setInterval> | null = null;
  private lastPresence = 0;

  constructor(private readonly opts: FlowSessionOptions) {
    this.client = opts.client;
    this.roomId = opts.roomId;
    this.keyBytes = opts.keyBytes;
    this.code = encodeFlowCode(opts.roomId, opts.keyBytes);
    this.id = `f${Math.random().toString(36).slice(2, 10)}`;
    this.clock = { id: this.id, c: 0 };
    this.retryMs = opts.retryMs ?? 2000;
  }

  /** A new room holding `doc`. Returns once the room has it. */
  static async host(opts: Omit<FlowSessionOptions, 'roomId' | 'keyBytes'>): Promise<FlowSession> {
    const { roomId } = await opts.client.createRoom();
    const session = new FlowSession({ ...opts, roomId, keyBytes: generateRoomKeyBytes() });
    session.key = await importRoomKey(session.keyBytes);
    const ops = diffDocs(emptyDoc(), opts.getDoc(), session.clock);
    session.base = cloneDoc(opts.getDoc());
    acceptOps(session.stamps, session.clock, ops);
    session.outbox = ops;
    await session.flush(true);
    session.connect();
    return session;
  }

  /** The flow in an existing room (replays everything people did to it). */
  static async join(opts: FlowSessionOptions): Promise<{ session: FlowSession; doc: FlowDoc }> {
    const session = new FlowSession(opts);
    session.key = await importRoomKey(session.keyBytes);
    await session.catchUp(true);
    if (!session.base.sheets.length) throw new RoomsError(404, 'that flow has nothing in it');
    session.connect();
    return { session, doc: cloneDoc(session.base) };
  }

  // ── Sending ──────────────────────────────────────────────────────────────

  /** The flow changed here (by typing, or from another of this app's
   *  windows): work out what, and send it shortly. */
  localChanged(): void {
    if (this.stopped) return;
    this.capture();
    if (this.outbox.length) this.scheduleSend();
  }

  /** Turn what changed since the last look into operations. */
  private capture(): void {
    const doc = this.opts.getDoc();
    const ops = diffDocs(this.base, doc, this.clock);
    if (!ops.length) return;
    const won = acceptOps(this.stamps, this.clock, ops);
    applyOps(this.base, won);
    this.outbox.push(...ops);
  }

  private scheduleSend(): void {
    if (this.sendTimer !== null) return;
    this.sendTimer = setTimeout(() => {
      this.sendTimer = null;
      void this.flush(false);
    }, SEND_DELAY_MS);
  }

  private async flush(throwOnFail: boolean): Promise<void> {
    if (this.sending || this.stopped) return;
    this.sending = true;
    try {
      while (this.outbox.length && !this.stopped) {
        const batch = this.outbox.slice(0, OPS_PER_BLOB);
        const blob = await encryptBlob(this.key, new TextEncoder().encode(JSON.stringify({ v: 1, from: this.id, ops: batch })));
        try {
          const seq = await this.client.postUpdate(this.roomId, blob);
          // Ours: the stream echoes it back, and there's nothing to apply.
          this.seq = Math.max(this.seq, seq <= this.seq + 1 ? seq : this.seq);
        } catch (err) {
          if (throwOnFail) throw err;
          if (err instanceof RoomsError && err.status === 410) return void this.end('ended');
          this.setStatus('offline');
          this.sendTimer = setTimeout(() => {
            this.sendTimer = null;
            void this.flush(false);
          }, this.retryMs);
          return;
        }
        this.outbox.splice(0, batch.length);
      }
      if (this.status === 'offline') this.setStatus('live');
    } finally {
      this.sending = false;
    }
  }

  // ── Receiving ────────────────────────────────────────────────────────────

  private connect(): void {
    this.stream = new RoomStream({
      baseUrl: this.client.opts.baseUrl,
      token: this.client.opts.token,
      routingCode: this.client.opts.routingCode,
      credentials: this.client.opts.credentials,
      fetchImpl: this.client.opts.fetchImpl,
      roomId: this.roomId,
      sid: this.id,
      ...this.opts.streamOpts,
      callbacks: {
        onHello: () => {
          this.setStatus('live');
          void this.catchUp(false);
          this.postPresence(true);
        },
        onUpdate: (u) => {
          if (u.seq <= this.seq) return;
          if (u.seq === this.seq + 1) void this.take([u]);
          else void this.catchUp(false);
        },
        onPresence: (blob) => void this.takePresence(blob),
        onEnded: () => this.end('ended'),
        onFull: () => this.end('full'),
        onAuthDead: () => this.setStatus('auth'),
        onDown: () => this.setStatus('offline'),
      },
    });
    this.stream.start();
    this.beat = setInterval(() => {
      this.postPresence(true);
      this.prunePeers();
    }, PRESENCE_BEAT_MS);
  }

  /** Fetch what we haven't seen. `initial`: the first replay (own blobs
   *  from an earlier run of this session count too). */
  private async catchUp(initial: boolean): Promise<void> {
    if (this.catching) {
      this.again = true;
      return;
    }
    this.catching = true;
    try {
      do {
        this.again = false;
        let more = true;
        while (more && !this.stopped) {
          const page = await this.client.fetchUpdates(this.roomId, this.seq);
          await this.take(page.updates, initial);
          this.seq = Math.max(this.seq, page.lastSeq);
          more = page.more;
        }
      } while (this.again && !this.stopped);
    } catch (err) {
      if (initial) throw err;
      if (err instanceof RoomsError && err.status === 410) this.end('ended');
      else this.setStatus('offline');
    } finally {
      this.catching = false;
    }
  }

  private queue: Promise<void> = Promise.resolve();

  /** Decrypt and apply updates, in order. */
  private take(updates: { seq: number; blob: Uint8Array }[], initial = false): Promise<void> {
    this.queue = this.queue.then(async () => {
      const merged: FlowOp[] = [];
      for (const u of updates) {
        if (u.seq <= this.seq && !initial) continue;
        this.seq = Math.max(this.seq, u.seq);
        let msg: { from?: string; ops?: FlowOp[] };
        try {
          msg = JSON.parse(new TextDecoder().decode(await decryptBlob(this.key, u.blob))) as typeof msg;
        } catch {
          continue; // not ours, or damaged
        }
        if (msg.from === this.id || !Array.isArray(msg.ops)) continue;
        merged.push(...msg.ops);
      }
      if (!merged.length || this.stopped) return;
      // Pin down what was typed here first, so those edits get stamps that
      // beat what arrives (they happened later).
      if (!initial) this.capture();
      const won = acceptOps(this.stamps, this.clock, merged);
      if (!won.length) return;
      applyOps(this.base, won);
      if (initial) return;
      const doc = cloneDoc(this.opts.getDoc());
      applyOps(doc, won);
      this.opts.onRemote(doc);
    });
    return this.queue;
  }

  // ── Presence ─────────────────────────────────────────────────────────────

  /** Where this person is in the flow. */
  setCursor(sheetId: string, row: number, col: number): void {
    this.cursor = { sheetId, row, col };
    if (this.presenceTimer !== null) return;
    const wait = Math.max(0, PRESENCE_MS - (Date.now() - this.lastPresence));
    this.presenceTimer = setTimeout(() => {
      this.presenceTimer = null;
      this.postPresence(false);
    }, wait);
  }

  private postPresence(force: boolean): void {
    if (!this.cursor || this.stopped || !this.stream?.connected) return;
    if (!force && Date.now() - this.lastPresence < PRESENCE_MS / 2) return;
    this.lastPresence = Date.now();
    const body = JSON.stringify({ from: this.id, ...this.cursor });
    void encryptBlob(this.key, new TextEncoder().encode(body))
      .then((blob) => this.client.postPresence(this.roomId, blob, this.id))
      .catch(() => {
        /* presence is best effort */
      });
  }

  private async takePresence(blob: Uint8Array): Promise<void> {
    try {
      const p = JSON.parse(new TextDecoder().decode(await decryptBlob(this.key, blob))) as Partial<FlowPeer> & { from?: string };
      if (typeof p.from !== 'string' || p.from === this.id || typeof p.sheetId !== 'string') return;
      this.peers.set(p.from, {
        id: p.from,
        color: peerColor(p.from),
        sheetId: p.sheetId,
        row: Number(p.row) || 0,
        col: Number(p.col) || 0,
        at: Date.now(),
      });
      this.opts.onPeers?.([...this.peers.values()]);
    } catch {
      /* damaged or wrong key */
    }
  }

  private prunePeers(): void {
    let gone = false;
    for (const [id, p] of this.peers) {
      if (Date.now() - p.at > PRESENCE_TTL_MS) {
        this.peers.delete(id);
        gone = true;
      }
    }
    if (gone) this.opts.onPeers?.([...this.peers.values()]);
  }

  // ── Ending ───────────────────────────────────────────────────────────────

  private setStatus(status: FlowSessionStatus): void {
    if (this.status === status || this.stopped) return;
    this.status = status;
    this.opts.onStatus?.(status);
  }

  private end(status: 'ended' | 'full'): void {
    this.setStatus(status);
    this.stop();
  }

  /** Stop talking to the relay (the flow stays as it is here). */
  stop(): void {
    if (this.stopped) return;
    this.stopped = true;
    this.stream?.stop();
    if (this.sendTimer !== null) clearTimeout(this.sendTimer);
    if (this.presenceTimer !== null) clearTimeout(this.presenceTimer);
    if (this.beat !== null) clearInterval(this.beat);
  }

  /** Close the room for everyone (the person who started it). */
  async close(): Promise<void> {
    this.stop();
    try {
      await this.client.deleteRoom(this.roomId);
    } catch (err) {
      if (!(err instanceof RoomsError && (err.status === 410 || err.status === 404))) throw err;
    }
  }

  /** The flow as everyone agrees it is. */
  snapshot(): FlowDoc {
    return cloneDoc(this.base);
  }

  get state(): FlowSessionStatus {
    return this.status;
  }

  /** Test hook: has everything been sent? */
  get idle(): boolean {
    return !this.outbox.length && !this.sending && this.sendTimer === null;
  }
}
