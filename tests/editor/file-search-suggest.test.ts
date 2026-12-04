/**
 * "Did you mean": file names a typo or two from the query, for when the
 * ordinary file search found nothing.
 */
import { describe, expect, it } from 'vitest';
import { allowedTypos, editDistance, makeFileEntry, suggestFiles } from '../../src/editor/file-search.js';

const files = [
  makeFileEntry('/r/Neg/Cap K.cmir', 'Neg/Cap K.cmir', 5),
  makeFileEntry('/r/Neg/Capitalism Good.docx', 'Neg/Capitalism Good.docx', 4),
  makeFileEntry('/r/Aff/Warming DA AT.docx', 'Aff/Warming DA AT.docx', 3),
  makeFileEntry('/r/Aff/Nuclear War Impacts.cmir', 'Aff/Nuclear War Impacts.cmir', 2),
  makeFileEntry('/r/Old/Cap K 2019.docx', 'Old/Cap K 2019.docx', 1),
];
const names = (q: string, limit?: number): string[] => suggestFiles(files, q, limit).map((f) => f.name);

describe('editDistance', () => {
  it('counts a swap of two letters as one edit', () => {
    expect(editDistance('cpa', 'cap')).toBe(1);
    expect(editDistance('warmng', 'warming')).toBe(1);
    expect(editDistance('kitten', 'sitting')).toBe(3);
    expect(editDistance('same', 'same')).toBe(0);
  });
  it('stops early past the cap', () => {
    expect(editDistance('abcdef', 'uvwxyz', 1)).toBe(2);
  });
});

describe('allowedTypos', () => {
  it('none for one or two letters, one up to five, two beyond', () => {
    expect([allowedTypos('k'), allowedTypos('da'), allowedTypos('cap'), allowedTypos('nuclr'), allowedTypos('warmng')]).toEqual([0, 0, 1, 1, 2]);
  });
});

describe('suggestFiles', () => {
  it('finds names a swapped letter away: "cpa k" → Cap K', () => {
    expect(names('cpa k')[0]).toBe('Cap K');
  });

  it('a missing letter, at the start of a longer word: "warmng" → Warming DA AT', () => {
    expect(names('warmng')).toEqual(['Warming DA AT']);
  });

  it('two typos in a long word (seven letters may be two off)', () => {
    expect(names('nculaer war')).toEqual(['Nuclear War Impacts']);
    // A two-letter word still has to match exactly.
    expect(names('nuclaer wr')).toEqual([]);
  });

  it('ranks by fewest edits, then the newest file', () => {
    // "cpa k" is one edit from both Cap K files: the newer first.
    expect(names('cpa k')).toEqual(['Cap K', 'Cap K 2019']);
  });

  it('words too short to guess at, or too far off: nothing', () => {
    expect(names('xq')).toEqual([]);
    expect(names('zebra')).toEqual([]);
    // One- and two-letter words must match exactly.
    expect(names('cap x')).toEqual([]);
  });

  it('skips exact matches (the ordinary search already had them) and honours the limit', () => {
    expect(names('cap k')).toEqual([]);
    expect(names('cpa', 1)).toEqual(['Cap K']);
  });
});
