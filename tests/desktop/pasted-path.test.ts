/**
 * Search Everything's pasted file path → candidate files, per platform.
 * Pure rules (apps/desktop/src/pasted-path.ts); main then checks the
 * candidates exist and may be read.
 */
import { describe, expect, it } from 'vitest';
import { pastedPathCandidates, resolvePastedPath, unquotePastedPath } from '../../apps/desktop/src/pasted-path.js';

const mac = { platform: 'darwin' as const, home: '/Users/me', dropboxRoots: ['/Users/me/Dropbox', '/Users/me/Library/CloudStorage/Dropbox'] };
const win = { platform: 'win32' as const, home: 'C:\\Users\\me', dropboxRoots: ['C:\\Users\\me\\Dropbox', 'D:\\Dropbox (Team)'] };

describe('unquotePastedPath', () => {
  it('drops one pair of matching quotes, straight or curly, and surrounding space', () => {
    expect(unquotePastedPath('  "/a/b.docx"  ')).toBe('/a/b.docx');
    expect(unquotePastedPath("'/a/b.docx'")).toBe('/a/b.docx');
    expect(unquotePastedPath('\u201C/a/b.docx\u201D')).toBe('/a/b.docx');
    expect(unquotePastedPath('\u2018/a/b.docx\u2019')).toBe('/a/b.docx');
    // Unmatched quotes are left alone.
    expect(unquotePastedPath('"/a/b.docx')).toBe('"/a/b.docx');
  });
});

describe('pastedPathCandidates', () => {
  it('a full macOS path: as given, then under each Dropbox folder', () => {
    expect(pastedPathCandidates('/Users/me/Dropbox/Neg/1NC.docx', mac)[0]).toBe('/Users/me/Dropbox/Neg/1NC.docx');
  });

  it('a Dropbox path: under each Dropbox folder (after trying it as a full path)', () => {
    expect(pastedPathCandidates('/Neg files/1NC.docx', mac)).toEqual([
      '/Neg files/1NC.docx',
      '/Users/me/Dropbox/Neg files/1NC.docx',
      '/Users/me/Library/CloudStorage/Dropbox/Neg files/1NC.docx',
    ]);
    // No leading slash, either slash.
    expect(pastedPathCandidates('Neg files\\1NC.cmir', mac)).toEqual([
      '/Users/me/Dropbox/Neg files/1NC.cmir',
      '/Users/me/Library/CloudStorage/Dropbox/Neg files/1NC.cmir',
    ]);
  });

  it('quoted either way', () => {
    expect(pastedPathCandidates('"/Neg files/1NC.docx"', mac)).toEqual(pastedPathCandidates('/Neg files/1NC.docx', mac));
    expect(pastedPathCandidates("'C:\\Users\\me\\Dropbox\\1NC.docx'", win)).toEqual(['C:\\Users\\me\\Dropbox\\1NC.docx']);
  });

  it('a full Windows path, a network path, and Dropbox paths on Windows', () => {
    expect(pastedPathCandidates('C:\\Users\\me\\Dropbox\\Neg\\1NC.docx', win)).toEqual(['C:\\Users\\me\\Dropbox\\Neg\\1NC.docx']);
    expect(pastedPathCandidates('\\\\server\\share\\1NC.docx', win)).toEqual(['\\\\server\\share\\1NC.docx']);
    // "/Neg/1NC.docx" on Windows is only ever a Dropbox path.
    expect(pastedPathCandidates('/Neg/1NC.docx', win)).toEqual([
      'C:\\Users\\me\\Dropbox\\Neg\\1NC.docx',
      'D:\\Dropbox (Team)\\Neg\\1NC.docx',
    ]);
  });

  it('~ means the home folder', () => {
    expect(pastedPathCandidates('~/Dropbox/1NC.docx', mac)).toEqual(['/Users/me/Dropbox/1NC.docx']);
  });

  it('nothing for text that is not a path to a file the editor opens', () => {
    expect(pastedPathCandidates('1NC.docx', mac)).toEqual([]);
    expect(pastedPathCandidates('/Neg/notes.txt', mac)).toEqual([]);
    expect(pastedPathCandidates('nuclear war', mac)).toEqual([]);
    // A Windows drive path means nothing on a Mac.
    expect(pastedPathCandidates('C:\\a\\1NC.docx', mac)).toEqual([]);
  });
});

describe('resolvePastedPath (read scope)', () => {
  const files = new Set(['/Users/me/Dropbox/Neg files/1NC.docx', '/Users/me/Secret/Other.docx']);
  const make = (clipboardText: string, readable: string[] = []) => {
    const granted: string[] = [];
    const looked: string[] = [];
    return {
      granted,
      looked,
      deps: {
        env: mac,
        clipboardText,
        isReadAllowed: async (p: string) => readable.includes(p),
        isFile: async (p: string) => {
          looked.push(p);
          return files.has(p);
        },
        grant: (p: string) => void granted.push(p),
      },
    };
  };

  it('the path the user just pasted: found under Dropbox and granted', async () => {
    const t = make('"/Neg files/1NC.docx"\n');
    expect(await resolvePastedPath('/Neg files/1NC.docx', t.deps)).toBe('/Users/me/Dropbox/Neg files/1NC.docx');
    expect(t.granted).toEqual(['/Users/me/Dropbox/Neg files/1NC.docx']);
  });

  it('a path already readable needs no clipboard and no new grant', async () => {
    const t = make('', ['/Users/me/Dropbox/Neg files/1NC.docx']);
    expect(await resolvePastedPath('/Users/me/Dropbox/Neg files/1NC.docx', t.deps)).toBe('/Users/me/Dropbox/Neg files/1NC.docx');
    expect(t.granted).toEqual([]);
  });

  it('neither pasted nor readable: refused without even looking at the disk', async () => {
    const t = make('something else');
    expect(await resolvePastedPath('/Users/me/Secret/Other.docx', t.deps)).toBeNull();
    expect(t.looked).toEqual([]);
    expect(t.granted).toEqual([]);
  });

  it('pasted but no such file: null', async () => {
    const t = make('/Neg/Missing.docx');
    expect(await resolvePastedPath('/Neg/Missing.docx', t.deps)).toBeNull();
    expect(t.granted).toEqual([]);
  });
});
