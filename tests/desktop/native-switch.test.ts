import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  BASE_FILE,
  HANDOFF_FILE,
  MIN_NATIVE_VERSION,
  NATIVE_BUNDLE_ID,
  RETURN_FILE,
  SwitchError,
  canHandOver,
  compareVersions,
  downloadNative,
  expectedSha256,
  findNative,
  finishReturn,
  hasWaitingCards,
  installNative,
  launchCommand,
  nativeCandidates,
  nativeDataDir,
  nativeSupported,
  pickNativeRelease,
  readReturnNote,
  regValue,
  uninstallNative,
  writeHandoff,
  type GithubRelease,
} from '../../apps/desktop/src/native-switch.js';

let dir: string;
beforeEach(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cm-native-switch-'));
});
afterEach(() => fs.rmSync(dir, { recursive: true, force: true }));

const asset = (name: string) => ({ name, size: 5, browser_download_url: `https://x/${name}` });
const files = (v: string) => [
  asset(`native-update_${v}_universal.dmg`),
  asset(`native-update_${v}_x64-setup.exe`),
  asset(`native-update_${v}_x86_64.AppImage`),
  asset('SHA256SUMS'),
];
const release = (v: string, more: Partial<GithubRelease> = {}): GithubRelease => ({ tag_name: `native-v${v}`, assets: files(v), ...more });

describe('choosing a release', () => {
  it('orders versions the way semver does', () => {
    const order = ['0.4.0', '1.19.0-bcb.1', '1.22.0-bcb.1', '1.22.0-bcb.1.1', '1.22.0-bcb.2', '1.22.0-bcb.10', '1.22.0', '1.23.0-bcb.1'];
    for (let i = 1; i < order.length; i++) {
      expect(compareVersions(order[i - 1]!, order[i]!)).toBe(-1);
      expect(compareVersions(order[i]!, order[i - 1]!)).toBe(1);
    }
    expect(compareVersions('1.22.0-bcb.1', '1.22.0-bcb.1')).toBe(0);
  });

  it('takes the newest Native release with a file for this system', () => {
    const list: GithubRelease[] = [
      { tag_name: 'v1.30.0-bcb.1', assets: files('1.30.0-bcb.1') }, // this app's own
      release('1.24.0-bcb.1', { draft: true }),
      release('1.23.0-bcb.2', { assets: [asset('native-update_1.23.0-bcb.2_x64-setup.exe'), asset('SHA256SUMS')] }),
      release('1.23.0-bcb.1'),
      release(MIN_NATIVE_VERSION),
      release('0.4.0'),
    ];
    expect(pickNativeRelease(list, 'darwin')?.name).toBe('native-update_1.23.0-bcb.1_universal.dmg');
    expect(pickNativeRelease(list, 'win32')?.version).toBe('1.23.0-bcb.2');
    expect(pickNativeRelease(list, 'linux')?.name).toBe('native-update_1.23.0-bcb.1_x86_64.AppImage');
  });

  it('never takes one that can’t be handed settings, or can’t be checked', () => {
    expect(pickNativeRelease([release('0.4.0')], 'darwin')).toBeNull();
    expect(pickNativeRelease([release('1.23.0', { assets: files('1.23.0').slice(0, 3) })], 'darwin')).toBeNull();
  });

  it('knows which computers it is made for', () => {
    expect(nativeSupported('darwin', 'arm64')).toBe(true);
    expect(nativeSupported('darwin', 'x64')).toBe(true);
    expect(nativeSupported('win32', 'x64')).toBe(true);
    expect(nativeSupported('win32', 'arm64')).toBe(false);
    expect(nativeSupported('linux', 'arm64')).toBe(false);
  });
});

describe('downloading', () => {
  const body = Buffer.from('an installer');
  const good = createHash('sha256').update(body).digest('hex');
  const server = (sum: string, file: () => Response = () => new Response(body)): typeof fetch =>
    (async (url: string) => {
      if (url.includes('api.github.com')) return new Response(JSON.stringify([release('1.23.0')]));
      if (url.endsWith('SHA256SUMS')) return new Response(`${sum}  native-update_1.23.0_universal.dmg\n`);
      return file();
    }) as unknown as typeof fetch;
  const get = (f: typeof fetch) => downloadNative('darwin', dir, new AbortController().signal, () => {}, f);

  it('keeps a file whose hash matches', async () => {
    const got = await get(server(good));
    expect(got.version).toBe('1.23.0');
    expect(fs.readFileSync(got.file)).toEqual(body);
  });

  it('throws away one that doesn’t match', async () => {
    await expect(get(server('0'.repeat(64)))).rejects.toThrow(SwitchError);
    expect(fs.readdirSync(dir)).toEqual([]);
  });

  it('says so in plain words when the connection fails', async () => {
    await expect(get(server(good, () => new Response('', { status: 503 })))).rejects.toThrow(/didn’t finish/);
    await expect(get((async () => Promise.reject(new Error('ECONNRESET'))) as unknown as typeof fetch)).rejects.toThrow(/didn’t finish/);
  });

  it('reads a sums file', () => {
    expect(expectedSha256(`${good} *a.dmg\n${'1'.repeat(64)}  b.dmg`, 'a.dmg')).toBe(good);
    expect(expectedSha256(`${good}  a.dmg`, 'b.dmg')).toBeNull();
  });
});

describe('the installed copy', () => {
  it('needs a version that reads the hand-off', () => {
    const at = (version: string | null) => canHandOver({ path: '/x', version, system: false });
    expect(at('0.4.0')).toBe(false);
    expect(at(null)).toBe(false);
    expect(at(MIN_NATIVE_VERSION)).toBe(true);
    expect(at('1.23.0-bcb.1')).toBe(true);
  });

  it('looks beside this app first', () => {
    expect(nativeCandidates('darwin', '/Users/a', '/Applications/CardMirror.app')).toEqual([
      '/Applications/CardMirror Native.app',
      '/Users/a/Applications/CardMirror Native.app',
    ]);
  });

  it('reads what the Windows installer wrote down', () => {
    const out = [
      '',
      'HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\CardMirror Native',
      '    DisplayName    REG_SZ    CardMirror Native',
      '    DisplayVersion    REG_SZ    1.22.0-bcb.1',
      '    InstallLocation    REG_SZ    "C:\\Users\\A B\\AppData\\Local\\CardMirror Native"',
      '    NoModify    REG_DWORD    0x1',
    ].join('\r\n');
    expect(regValue(out, 'InstallLocation')).toBe('C:\\Users\\A B\\AppData\\Local\\CardMirror Native');
    expect(regValue(out, 'DisplayVersion')).toBe('1.22.0-bcb.1');
    expect(regValue(out, 'Nothing')).toBeNull();
  });

  it('finds Native’s data folder beside this app’s, and cards waiting in it', () => {
    const data = nativeDataDir(path.join(dir, '@cardmirror', 'desktop'));
    expect(data).toBe(path.join(dir, 'CardMirror'));
    expect(hasWaitingCards(data)).toBe(false);
    fs.mkdirSync(data);
    fs.writeFileSync(path.join(data, 'flashcards.json'), '{}');
    expect(hasWaitingCards(data)).toBe(false);
    fs.writeFileSync(path.join(data, 'unsaved-learn-store.json'), '[]');
    expect(hasWaitingCards(data)).toBe(true);
  });
});

/** A bundle at `at`, as far as Info.plist goes. */
function fakeBundle(at: string, id: string): void {
  fs.mkdirSync(path.join(at, 'Contents'), { recursive: true });
  fs.writeFileSync(
    path.join(at, 'Contents', 'Info.plist'),
    `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>${id}</string><key>CFBundleShortVersionString</key><string>1.22.0-bcb.1</string></dict></plist>`,
  );
}

describe.runIf(process.platform === 'darwin')('on a Mac', () => {
  const self = () => path.join(dir, 'CardMirror.app');
  const app = () => path.join(dir, 'CardMirror Native.app');

  it('finds only CardMirror Native', async () => {
    fakeBundle(app(), 'com.example.other');
    expect((await findNative('darwin', dir, self()))?.path).not.toBe(app());
    fakeBundle(app(), NATIVE_BUNDLE_ID);
    expect(await findNative('darwin', dir, self())).toEqual({ path: app(), version: '1.22.0-bcb.1', system: false });
  });

  it('puts only CardMirror Native in the Trash', async () => {
    const trashed: string[] = [];
    const trash = async (p: string) => void trashed.push(p);
    fakeBundle(app(), 'com.cardmirror.app');
    await expect(uninstallNative('darwin', { path: app(), version: null, system: false }, dir, trash)).rejects.toThrow(SwitchError);
    expect(trashed).toEqual([]);
    fakeBundle(app(), NATIVE_BUNDLE_ID);
    await uninstallNative('darwin', { path: app(), version: null, system: false }, dir, trash);
    expect(trashed).toEqual([app()]);
  });

  it('leaves the copy that was there when the new one is no good', async () => {
    fakeBundle(app(), NATIVE_BUNDLE_ID);
    const bad = path.join(dir, 'bad.dmg');
    fs.writeFileSync(bad, 'not a disk image');
    const old = { path: app(), version: '0.4.0', system: false };
    await expect(installNative('darwin', bad, '1.23.0', dir, self(), old)).rejects.toThrow(SwitchError);
    expect(fs.existsSync(path.join(app(), 'Contents', 'Info.plist'))).toBe(true);
    expect(fs.readdirSync(dir).filter((n) => n.startsWith('.'))).toEqual([]);
  });
});

describe.skipIf(process.platform === 'win32')('on Linux', () => {
  it('installs an AppImage with a menu entry, and removes both', async () => {
    const got = path.join(dir, 'download');
    fs.writeFileSync(got, 'image');
    const native = await installNative('linux', got, '1.22.0-bcb.1', dir, null, null);
    expect(fs.statSync(native.path).mode & 0o111).not.toBe(0);
    expect(await findNative('linux', dir, null)).toEqual(native);
    const entry = path.join(dir, '.local/share/applications/cardmirror-native-appimage.desktop');
    expect(fs.readFileSync(entry, 'utf8')).toContain(`Exec="${native.path}" %F`);
    await uninstallNative('linux', native, dir, async (p) => fs.rmSync(p));
    expect(await findNative('linux', dir, null)).toBeNull();
    expect(fs.existsSync(entry)).toBe(false);
  });

  it('leaves a package manager’s copy to the package manager', async () => {
    const trash = async (): Promise<void> => {
      throw new Error('must not be called');
    };
    await expect(uninstallNative('linux', { path: '/usr/bin/cardmirror-native', version: null, system: true }, dir, trash)).rejects.toThrow(/package manager/);
  });
});

describe('handing over', () => {
  it('writes a file only this user can read', () => {
    writeHandoff(dir, { app: '/Applications/CardMirror.app', settings: { theme: 'dark' }, files: ['/a.docx'] }, 5);
    const file = path.join(dir, HANDOFF_FILE);
    expect(JSON.parse(fs.readFileSync(file, 'utf8'))).toEqual({
      version: 1,
      returns: 1,
      at: 5,
      app: '/Applications/CardMirror.app',
      settings: { theme: 'dark' },
      files: ['/a.docx'],
    });
    if (process.platform !== 'win32') expect(fs.statSync(file).mode & 0o777).toBe(0o600);
    expect(fs.readdirSync(dir)).toEqual([HANDOFF_FILE]);
  });

  it('reads the note Native leaves, and puts it away only when told', () => {
    const file = path.join(dir, RETURN_FILE);
    expect(readReturnNote(dir)).toBeNull();
    fs.writeFileSync(file, JSON.stringify({ version: 1, at: 1000, carry: { pins: ['/a'] } }));
    fs.writeFileSync(path.join(dir, BASE_FILE), JSON.stringify({ native: { pins: [] } }));
    expect(readReturnNote(dir, 2000)).toEqual({ carry: { pins: ['/a'] }, base: { native: { pins: [] } }, fresh: true });
    expect(readReturnNote(dir, 1000 + 11 * 60_000)?.fresh).toBe(false);
    // One going the other way is older than this one.
    writeHandoff(dir, { app: '/x', settings: null, files: [] });
    finishReturn(dir, { native: { pins: ['/a'] } });
    expect(fs.readdirSync(dir)).toEqual([BASE_FILE]);
    expect(JSON.parse(fs.readFileSync(path.join(dir, BASE_FILE), 'utf8'))).toEqual({ native: { pins: ['/a'] } });
    // Half a note doesn't stay, and one that couldn't be used leaves the base.
    fs.writeFileSync(file, '{ half');
    expect(readReturnNote(dir)).toBeNull();
    expect(fs.existsSync(file)).toBe(false);
    finishReturn(dir, null);
    expect(fs.readdirSync(dir)).toEqual([BASE_FILE]);
  });

  it('waits for this app on Windows, and quotes both paths', () => {
    const { cmd, args } = launchCommand('win32', 42, "C:\\It's\\n.exe", 'C:\\c.exe');
    expect(cmd).toBe('powershell');
    expect(args.at(-1)).toContain('Wait-Process -Id 42');
    expect(args.at(-1)).toContain("-FilePath 'C:\\It''s\\n.exe'");
    expect(args.at(-1)).toContain("catch { Start-Process -FilePath 'C:\\c.exe' }");
  });

  // The script is what decides whether someone is left with no app open, so
  // it is run, with programs that write down that they were started.
  describe.skipIf(process.platform === 'win32')('the helper', () => {
    const prog = (name: string): string => {
      const p = path.join(dir, name);
      fs.writeFileSync(p, `#!/bin/bash\necho "${name.replace(/'/g, '')}" >> '${dir}/log'\n`, { mode: 0o755 });
      return p;
    };
    const start = (target: string, self: string): string => {
      const { cmd, args } = launchCommand('linux', 999999, target, self);
      spawnSync(cmd, args, { timeout: 10_000 });
      return fs.readFileSync(path.join(dir, 'log'), 'utf8').trim();
    };
    it('opens Native', () => {
      expect(start(prog("it's native"), prog('self'))).toBe('its native');
    });
    it('opens this app again when Native is gone', () => {
      expect(start(path.join(dir, 'missing'), prog('self'))).toBe('self');
    });
    it('starts nothing while this app is still there', () => {
      const { args } = launchCommand('linux', process.pid, prog('native'), prog('self'));
      const quick = args[1]!.replace('seq 1 600', 'seq 1 2').replace('sleep 0.5', 'sleep 0.05');
      expect(spawnSync('/bin/bash', ['-c', quick]).status).toBe(1);
      expect(fs.existsSync(path.join(dir, 'log'))).toBe(false);
    });
  });
});
