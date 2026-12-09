/**
 * Shared-timer invites over the pairing mailbox (fork, 2026-12-07).
 *
 * Like a session invite (room-invite.ts): a sealed pairing message whose
 * item carries a `timer-invite` payload instead of a card. The Send pill's
 * timer button sends one; the Receive pill shows it as a row with Join.
 *
 * Zero collab imports, so the Receive pill can recognise one without
 * loading the collab module.
 */

import type { SendItem } from './relay-client.js';
import type { InboxItem } from './inbox-store.js';

export const TIMER_INVITE_ITEM_TYPE = 'timer-invite';

/** First build that understands timer invites. The envelope carries it, so
 *  an older build of this fork drops the invite with the "update to
 *  receive" notice instead of showing a row it can't act on. (Upstream
 *  CardMirror, versioned without the -bcb suffix, may still receive it: the
 *  label then explains what it is.) */
export const TIMER_INVITE_MIN_VERSION = '1.18.2-bcb.4';

export interface TimerInvitePayload {
  /** `cmshare1.<roomId>.<key>`: the timer's room on the relay and its key. */
  code: string;
  /** The room's guest pass, for a partner without a relay account (null
   *  when the relay doesn't mint them). */
  guestPass: string | null;
  /** The sender's display name ("Sam"), for the row and the join prompt. */
  from: string;
}

export function buildTimerInviteItem(payload: TimerInvitePayload): SendItem {
  return {
    // What a client that doesn't know this item type shows.
    label: `${payload.from ? `${payload.from}'s` : 'A'} shared timer (needs a CardMirror with shared timers)`,
    type: TIMER_INVITE_ITEM_TYPE,
    sliceJson: { code: payload.code, guestPass: payload.guestPass, from: payload.from },
  };
}

/** Payload of an inbox timer-invite row, or null when the item isn't one. */
export function parseTimerInvite(item: Pick<InboxItem, 'type' | 'sliceJson'>): TimerInvitePayload | null {
  if (item.type !== TIMER_INVITE_ITEM_TYPE) return null;
  const p = item.sliceJson;
  if (!p || typeof p !== 'object') return null;
  const r = p as Record<string, unknown>;
  const code = r['code'];
  if (typeof code !== 'string' || !/^cmshare1\./.test(code)) return null;
  return {
    code,
    guestPass: typeof r['guestPass'] === 'string' && r['guestPass'] ? r['guestPass'] : null,
    from: typeof r['from'] === 'string' ? r['from'] : '',
  };
}
