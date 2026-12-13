/**
 * Turning what ` (send to speech doc) picked up in a document into flow rows,
 * when the flow is the speech doc.
 *
 * The input is the same item list the plugin API's extractSelection returns
 * (plugin-extract.ts): pockets, hats, blocks, tags, analytics, undertags and
 * cites, in document order. The output is one or more runs of rows, each
 * bound for a tab: a pocket names the tab its cards go to.
 *
 * Same shape the Policy Flow plugin sent, so a flow built either way reads
 * the same: a tag and its card's cite share one row ("Tag — Smith '24"),
 * hats are bold and double underlined with a blank row on each side, blocks
 * bold and underlined, and the cards under them indented.
 */

import type { ExtractedItem } from '../plugin-api.js';
import { shortCite } from './flow-cite.js';
import type { FlowCell } from './flow-model.js';

export interface FlowSendRun {
  /** The pocket these rows came under, or null to land in the open tab. */
  pocket: string | null;
  /** Rows in order; null is a blank spacer row. */
  rows: (FlowCell | null)[];
}

export interface FlowSendOptions {
  /** Write pocket/hat/block titles as rows (Settings → Flow). Off = only
   *  the cards come over; a pocket still picks the tab. */
  sectionTitles: boolean;
}

export function planFlowSend(items: readonly ExtractedItem[], opts: FlowSendOptions): FlowSendRun[] {
  const runs: FlowSendRun[] = [];
  let run: FlowSendRun = { pocket: null, rows: [] };
  let inHat = false;
  let inBlock = false;
  /** The last tag/analytic row, waiting for its cite. */
  let lastCard: FlowCell | null = null;

  const push = (cell: FlowCell | null): void => {
    // Never two blank rows in a row, and never a run that opens on one.
    if (cell === null && (run.rows.length === 0 || run.rows[run.rows.length - 1] === null)) return;
    run.rows.push(cell);
  };

  for (const item of items) {
    switch (item.kind) {
      case 'pocket': {
        if (run.rows.length > 0 || run.pocket !== null) runs.push(run);
        run = { pocket: item.text, rows: [] };
        inHat = false;
        inBlock = false;
        lastCard = null;
        if (opts.sectionTitles) push({ text: item.text, bold: true, dunder: true, src: item.source });
        break;
      }
      case 'hat': {
        inHat = true;
        inBlock = false;
        lastCard = null;
        if (opts.sectionTitles) {
          push(null);
          push({ text: item.text, bold: true, dunder: true, src: item.source });
          push(null);
        }
        break;
      }
      case 'block': {
        inBlock = true;
        lastCard = null;
        if (opts.sectionTitles) {
          push({ text: item.text, bold: true, underline: true, ...(inHat ? { indent: 1 } : {}), src: item.source });
        }
        break;
      }
      case 'tag':
      case 'analytic': {
        const indent = (inHat ? 1 : 0) + (inBlock ? 1 : 0);
        lastCard = {
          text: item.text,
          ...(indent ? { indent } : {}),
          src: item.source,
        };
        push(lastCard);
        break;
      }
      case 'cite': {
        if (lastCard && !lastCard.text.includes(' — ')) {
          const short = shortCite(item.text);
          if (short) lastCard.text = `${lastCard.text} — ${short}`;
        }
        break;
      }
      case 'undertag':
        // An undertag is the card's sub-label; the flow has the tag already.
        break;
    }
  }
  // Drop a trailing spacer.
  while (run.rows.length > 0 && run.rows[run.rows.length - 1] === null) run.rows.pop();
  if (run.rows.length > 0 || run.pocket !== null) runs.push(run);
  return runs.filter((r) => r.rows.length > 0 || r.pocket !== null);
}
