/**
 * Is this .xlsx a debate flow? (Search Everything lists flows, fork
 * 2026-12-10.)
 *
 * One rule for every spreadsheet: at least two tabs, and a tab whose top rows
 * head separate columns 1AC, 1NC, 2AC, 1AR, 2NR and 2AR. The neg block
 * (2NC / 1NR) isn't looked at.
 *
 *   2 = a flow with the hidden `_cardmirror` sheet CardMirror saves: listed
 *       first.
 *   1 = any other flow.
 *   0 = not a flow: not listed.
 *
 * Reads only the workbook, shared strings and sheets out of the zip, and only
 * the first part of each: enough to see the headers, never a whole big file.
 *
 * Pure (bytes in, verdict out) so it can be tested without the file system.
 */

import { strFromU8, unzipSync } from 'fflate';

export type FlowKind = 0 | 1 | 2;

/** Read at most this much of each XML part when checking the shape. */
const SAMPLE_BYTES = 256 * 1024;
/** The columns a flow has to have (the neg block is left out). */
const SPEECHES = ['1AC', '1NC', '2AC', '1AR', '2NR', '2AR'];
const SPEECH = new RegExp(`\\b(${SPEECHES.join('|')})\\b`, 'i');
/** Rows (from the top) a header may sit in. */
const HEADER_ROWS = 3;

function textOf(xml: string): string {
  let out = '';
  for (const m of xml.matchAll(/<(?:\w+:)?t\b[^>]*>([^<]*)/g)) out += m[1];
  return out;
}

export function classifyFlowBytes(bytes: Uint8Array): FlowKind {
  let zip: Record<string, Uint8Array>;
  try {
    zip = unzipSync(bytes, {
      filter: (f) => f.name === 'xl/workbook.xml' || f.name === 'xl/sharedStrings.xml' || /^xl\/worksheets\/sheet\d+\.xml$/.test(f.name),
    });
  } catch {
    return 0;
  }
  const workbook = zip['xl/workbook.xml'];
  if (!workbook) return 0;
  const wb = strFromU8(workbook);
  const cardmirror = /<(?:\w+:)?sheet\b[^>]*\bname="_cardmirror"/.test(wb);
  // The hidden CardMirror sheet isn't one of the flow's tabs.
  const tabs = (wb.match(/<(?:\w+:)?sheet\b/g) ?? []).length - (cardmirror ? 1 : 0);
  if (tabs < 2) return 0;
  const sst = zip['xl/sharedStrings.xml'];
  const shared = sst
    ? Array.from(strFromU8(sst.subarray(0, SAMPLE_BYTES)).matchAll(/<(?:\w+:)?si\b[^>]*>([\s\S]*?)<\/(?:\w+:)?si>/g), (m) => textOf(m[1]!))
    : [];
  for (const [name, data] of Object.entries(zip)) {
    if (!name.startsWith('xl/worksheets/')) continue;
    const xml = strFromU8(data.subarray(0, SAMPLE_BYTES));
    // Speech name → the column it heads.
    const columns = new Map<string, string>();
    for (const m of xml.matchAll(/<(?:\w+:)?c\b([^>]*?)(?:\/>|>([\s\S]*?)<\/(?:\w+:)?c>)/g)) {
      const attrs = m[1]!;
      const ref = /\br="([A-Z]+)(\d+)"/.exec(attrs);
      if (!ref || Number(ref[2]) > HEADER_ROWS) continue;
      const body = m[2] ?? '';
      const v = /<(?:\w+:)?v\b[^>]*>([^<]*)/.exec(body)?.[1];
      const text = /\bt="s"/.test(attrs) ? (shared[Number(v)] ?? '') : (v ?? textOf(body));
      const speech = text.length <= 40 ? SPEECH.exec(text)?.[1] : undefined;
      if (speech) columns.set(speech.toUpperCase(), ref[1]!);
    }
    if (columns.size === SPEECHES.length && new Set(columns.values()).size === SPEECHES.length) {
      return cardmirror ? 2 : 1;
    }
  }
  return 0;
}
