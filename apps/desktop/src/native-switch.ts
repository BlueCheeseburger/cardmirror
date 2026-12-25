/**
 * Switching to CardMirror Native, and back (Settings → General →
 * CardMirror Native).
 *
 * Native is a separate program that installs next to this one. This module
 * finds an installed copy, downloads and installs one, uninstalls it, and
 * starts it once this app has closed. main.ts owns the windows and the quit;
 * everything here is told what it needs, so the parts that matter can be
 * tested without Electron.
 *
 * Rules it keeps:
 *   - Only one of the two apps runs at a time during a switch. The two share
 *     the quick card and flashcard files, and this app writes them back whole.
 *   - Nothing is installed unless its SHA-256 matches the release's list and
 *     (on a Mac) the bundle is CardMirror Native with its signature whole.
 *   - Whatever fails, there is still a CardMirror to open.
 *   - Uninstalling removes the program only. Neither app's data is touched.
 */

import { execFile, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export type NativePlatform = 'darwin' | 'win32' | 'linux';

const RELEASES_API = 'https://api.github.com/repos/BlueCheeseburger/cardmirror/releases?per_page=100';
const TAG_PREFIX = 'native-v';
export const NATIVE_BUNDLE_ID = 'com.cardmirror.native';
const MAC_APP = 'CardMirror Native.app';
const WIN_EXE = 'cardmirror-native.exe';
const LINUX_APPIMAGE = 'CardMirror-Native.AppImage';
const LINUX_DESKTOP = 'cardmirror-native-appimage.desktop';

/** The oldest Native that takes everything the hand-off file holds (the flow
 *  and the lists, not only settings and files). An older copy that is already
 *  installed is updated on the way over. */
export const MIN_NATIVE_VERSION = '1.22.0-bcb.1.1';

/** About how big the download is, said before it starts. */
export const DOWNLOAD_MB: Record<NativePlatform, number> = { darwin: 60, win32: 20, linux: 35 };

/** Read by Native as it starts (`switching.rs`). */
export const HANDOFF_FILE = 'switch-from-electron.json';
/** Left by Native for this app as it goes back. */
export const RETURN_FILE = 'switch-from-native.json';
/** Both apps' lists as they were after the last switch (`native-carry.ts`),
 *  written by whichever app received it. */
export const BASE_FILE = 'last-switch.json';
/** Documents left behind longer ago than this don't reopen by themselves. */
const FRESH_MS = 10 * 60 * 1000;

// ─── Versions and releases ─────────────────────────────────────────

/** Semver order, with `1.22.0-bcb.1 < 1.22.0-bcb.1.1 < 1.22.0-bcb.2`. */
export function compareVersions(a: string, b: string): number {
  const split = (v: string): [number[], string[]] => {
    const dash = v.indexOf('-');
    const core = dash < 0 ? v : v.slice(0, dash);
    return [core.split('.').map((n) => Number(n) || 0), dash < 0 ? [] : v.slice(dash + 1).split('.')];
  };
  const [ac, ap] = split(a);
  const [bc, bp] = split(b);
  for (let i = 0; i < 3; i++) {
    const d = (ac[i] ?? 0) - (bc[i] ?? 0);
    if (d) return Math.sign(d);
  }
  if (!ap.length || !bp.length) return Math.sign(bp.length - ap.length);
  for (let i = 0; i < Math.max(ap.length, bp.length); i++) {
    const x = ap[i];
    const y = bp[i];
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    if (x === y) continue;
    const xn = /^\d+$/.test(x);
    const yn = /^\d+$/.test(y);
    if (xn && yn) return Math.sign(Number(x) - Number(y));
    if (xn !== yn) return xn ? -1 : 1;
    return x < y ? -1 : 1;
  }
  return 0;
}

interface GithubAsset {
  name: string;
  browser_download_url: string;
  size: number;
}
export interface GithubRelease {
  tag_name: string;
  draft?: boolean;
  assets?: GithubAsset[];
}

export interface NativeDownload {
  version: string;
  name: string;
  url: string;
  size: number;
  sumsUrl: string;
}

/** Whether Native is built for this computer. */
export function nativeSupported(platform: string, arch: string): platform is NativePlatform {
  if (platform === 'darwin') return true; // one build for both kinds of Mac
  return (platform === 'win32' || platform === 'linux') && arch === 'x64';
}

const ASSET_ENDINGS: Record<NativePlatform, string> = {
  darwin: '_universal.dmg',
  win32: '_x64-setup.exe',
  linux: '_x86_64.AppImage',
};

/** The newest Native release this app can hand over to, with its installer
 *  for `platform` and its list of checksums. */
export function pickNativeRelease(releases: readonly GithubRelease[], platform: NativePlatform): NativeDownload | null {
  let best: NativeDownload | null = null;
  for (const r of releases) {
    if (r.draft || typeof r.tag_name !== 'string' || !r.tag_name.startsWith(TAG_PREFIX)) continue;
    const version = r.tag_name.slice(TAG_PREFIX.length);
    if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) continue;
    if (compareVersions(version, MIN_NATIVE_VERSION) < 0) continue;
    if (best && compareVersions(version, best.version) <= 0) continue;
    const file = r.assets?.find((a) => a.name.endsWith(ASSET_ENDINGS[platform]));
    const sums = r.assets?.find((a) => a.name === 'SHA256SUMS');
    if (!file || !sums) continue;
    best = { version, name: file.name, url: file.browser_download_url, size: file.size, sumsUrl: sums.browser_download_url };
  }
  return best;
}

/** `name`'s hash in a `sha256sum` list. */
export function expectedSha256(list: string, name: string): string | null {
  for (const line of list.split(/\r?\n/)) {
    const m = /^([0-9a-fA-F]{64})\s+\*?(.+)$/.exec(line.trim());
    if (m && m[2]!.split('/').pop() === name) return m[1]!.toLowerCase();
  }
  return null;
}

/** An error whose message is written for the person to read. */
export class SwitchError extends Error {}

const OFFLINE = 'The download didn’t finish. Nothing was changed, and you’re still in CardMirror.';

/** Download the newest Native for this computer to `dir`, checked against
 *  its published hash. */
export async function downloadNative(
  platform: NativePlatform,
  dir: string,
  signal: AbortSignal,
  onProgress: (done: number, total: number) => void,
  fetcher: typeof fetch = fetch,
): Promise<{ file: string; version: string }> {
  const get = async (url: string): Promise<Response> => {
    let res: Response;
    try {
      res = await fetcher(url, { signal, headers: { 'User-Agent': 'CardMirror' } });
    } catch (err) {
      if (signal.aborted) throw err;
      throw new SwitchError(OFFLINE);
    }
    if (!res.ok) throw new SwitchError(OFFLINE);
    return res;
  };
  const releases = (await (await get(RELEASES_API)).json()) as GithubRelease[];
  const pick = Array.isArray(releases) ? pickNativeRelease(releases, platform) : null;
  if (!pick) throw new SwitchError('There’s no CardMirror Native for this computer right now. Nothing was changed.');
  const want = expectedSha256(await (await get(pick.sumsUrl)).text(), pick.name);
  if (!want) throw new SwitchError('The download couldn’t be checked, so it wasn’t installed. Nothing was changed.');

  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, path.basename(pick.name));
  const res = await get(pick.url);
  if (!res.body) throw new SwitchError(OFFLINE);
  const hash = createHash('sha256');
  const out = fs.createWriteStream(file);
  let done = 0;
  onProgress(0, pick.size);
  try {
    for await (const chunk of res.body as unknown as AsyncIterable<Uint8Array>) {
      hash.update(chunk);
      done += chunk.byteLength;
      if (!out.write(chunk)) await new Promise<void>((r) => out.once('drain', () => r()));
      onProgress(done, pick.size);
    }
    await new Promise<void>((resolve, reject) => {
      out.once('error', reject);
      out.end(() => resolve());
    });
  } catch (err) {
    out.destroy();
    fs.rmSync(file, { force: true });
    if (signal.aborted) throw err;
    throw new SwitchError(OFFLINE);
  }
  if (hash.digest('hex') !== want) {
    fs.rmSync(file, { force: true });
    throw new SwitchError('The download was damaged, so it wasn’t installed. Nothing was changed.');
  }
  return { file, version: pick.version };
}

// ─── The installed copy ────────────────────────────────────────────

export interface InstalledNative {
  /** The app: a bundle (Mac), an .exe (Windows), an AppImage or a program
   *  the system's package manager installed (Linux). */
  path: string;
  /** Null when it can't be told without starting the app. */
  version: string | null;
  /** Installed by the package manager, which has to remove it. */
  system: boolean;
}

function run(cmd: string, args: string[], timeout = 120_000): Promise<string> {
  return new Promise((resolve, reject) => {
    execFile(cmd, args, { timeout, windowsHide: true, maxBuffer: 8 * 1024 * 1024 }, (err, stdout) => {
      if (err) reject(err);
      else resolve(stdout.trim());
    });
  });
}

/** Where a Mac or Linux copy may be, the most likely first. `self` is this
 *  app's own bundle or AppImage. */
export function nativeCandidates(platform: NativePlatform, home: string, self: string | null): string[] {
  const { dirname, join } = path.posix;
  if (platform === 'darwin') {
    const beside = self ? [dirname(self)] : [];
    return [...new Set([...beside, '/Applications', join(home, 'Applications')])].map((d) => join(d, MAC_APP));
  }
  return [join(home, 'Applications', LINUX_APPIMAGE), '/usr/bin/cardmirror-native'];
}

async function macBundleInfo(app: string): Promise<{ id: string; version: string } | null> {
  const plist = path.join(app, 'Contents', 'Info.plist');
  if (!fs.existsSync(plist)) return null;
  try {
    const key = (k: string): Promise<string> => run('/usr/bin/plutil', ['-extract', k, 'raw', '-o', '-', plist]);
    return { id: await key('CFBundleIdentifier'), version: await key('CFBundleShortVersionString') };
  } catch {
    return null;
  }
}

/** Beside the AppImage: what is in it, since starting it is the only other
 *  way to ask. */
const versionNote = (appImage: string): string => `${appImage}.version`;

const WIN_UNINSTALL_KEY = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\CardMirror Native';

/** `name`'s value in `reg query` output. */
export function regValue(output: string, name: string): string | null {
  for (const line of output.split(/\r?\n/)) {
    const m = /^\s+(.+?)\s{4}REG_\w+\s{4}(.*)$/.exec(line);
    if (m && m[1] === name) return m[2]!.trim().replace(/^"|"$/g, '');
  }
  return null;
}

export async function findNative(platform: NativePlatform, home: string, self: string | null): Promise<InstalledNative | null> {
  if (platform === 'win32') {
    try {
      const out = await run('reg', ['query', WIN_UNINSTALL_KEY]);
      const dir = regValue(out, 'InstallLocation');
      const exe = dir ? path.win32.join(dir, WIN_EXE) : null;
      return exe && fs.existsSync(exe) ? { path: exe, version: regValue(out, 'DisplayVersion'), system: false } : null;
    } catch {
      return null; // no such key: not installed
    }
  }
  for (const p of nativeCandidates(platform, home, self)) {
    if (platform === 'darwin') {
      const info = await macBundleInfo(p);
      if (info?.id === NATIVE_BUNDLE_ID) return { path: p, version: info.version, system: false };
    } else if (fs.existsSync(p)) {
      const system = p.startsWith('/usr/');
      let version: string | null = null;
      try {
        if (!system) version = fs.readFileSync(versionNote(p), 'utf8').trim() || null;
      } catch {
        /* unknown */
      }
      return { path: p, version, system };
    }
  }
  return null;
}

/** Whether it is new enough to be handed settings and files. A copy whose
 *  version can't be told is taken as too old. */
export function canHandOver(native: InstalledNative): boolean {
  return native.version !== null && compareVersions(native.version, MIN_NATIVE_VERSION) >= 0;
}

/** Whether Native is open. Unknown counts as open: the callers replace or
 *  remove the program. */
export async function nativeRunning(platform: NativePlatform): Promise<boolean> {
  try {
    if (platform === 'win32') {
      return (await run('tasklist', ['/FI', `IMAGENAME eq ${WIN_EXE}`, '/NH', '/FO', 'CSV'])).toLowerCase().includes(WIN_EXE);
    }
    // The program's own name at the end of its path, so this app's helper
    // and a text editor with that file open don't count.
    await run('/usr/bin/pgrep', ['-f', platform === 'darwin' ? 'MacOS/cardmirror-native( |$)' : '(^|/)cardmirror-native( |$)']);
    return true;
  } catch (err) {
    // pgrep says 1 for "none".
    return (err as { code?: unknown }).code !== 1;
  }
}

/** Native's own data folder, beside this app's (`shared.rs`, `own_dir`).
 *  `userData` is `<app data>/@cardmirror/desktop`. */
export function nativeDataDir(userData: string): string {
  return path.join(path.dirname(path.dirname(userData)), 'CardMirror');
}

/** Cards changed in Native while this app was open wait there until Native
 *  next runs alone. */
export function hasWaitingCards(dataDir: string): boolean {
  try {
    return fs.readdirSync(dataDir).some((n) => n.startsWith('unsaved-') && n.endsWith('.json'));
  } catch {
    return false;
  }
}

// ─── Install and uninstall ─────────────────────────────────────────

function writable(dir: string): boolean {
  try {
    fs.accessSync(dir, fs.constants.W_OK);
    return true;
  } catch {
    return false;
  }
}

/** Install a verified download. `old` is replaced where it is. Nothing is
 *  removed until the new copy is in place. */
export async function installNative(
  platform: NativePlatform,
  file: string,
  version: string,
  home: string,
  self: string | null,
  old: InstalledNative | null,
): Promise<InstalledNative> {
  if (platform === 'win32') {
    // Per-user, no questions, and it doesn't open the app.
    await run(file, ['/S'], 5 * 60_000);
    const got = await findNative(platform, home, self);
    if (!got) throw new SwitchError('Windows didn’t install it. Nothing was changed.');
    return got;
  }
  if (platform === 'linux') {
    const dest = old && !old.system ? old.path : path.join(home, 'Applications', LINUX_APPIMAGE);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    const tmp = `${dest}.new`;
    fs.copyFileSync(file, tmp);
    fs.chmodSync(tmp, 0o755);
    fs.renameSync(tmp, dest);
    fs.writeFileSync(versionNote(dest), version);
    writeDesktopEntry(home, dest);
    return { path: dest, version, system: false };
  }

  const beside = self && !self.startsWith('/Volumes/') && !self.includes('/AppTranslocation/') ? path.dirname(self) : null;
  const dir = old
    ? path.dirname(old.path)
    : ([beside, '/Applications'].find((d): d is string => !!d && writable(d)) ?? path.join(home, 'Applications'));
  fs.mkdirSync(dir, { recursive: true });
  const dest = path.join(dir, MAC_APP);
  const fresh = path.join(dir, `.${MAC_APP}.new`);
  const aside = path.join(dir, `.${MAC_APP}.old`);
  const mount = fs.mkdtempSync(path.join(os.tmpdir(), 'cardmirror-native-'));
  fs.rmSync(fresh, { recursive: true, force: true });
  try {
    await run('/usr/bin/hdiutil', ['attach', '-nobrowse', '-readonly', '-noautoopen', '-mountpoint', mount, file]);
    try {
      await run('/usr/bin/ditto', [path.join(mount, MAC_APP), fresh]);
    } finally {
      await run('/usr/bin/hdiutil', ['detach', mount]).catch(() => run('/usr/bin/hdiutil', ['detach', '-force', mount]).catch(() => ''));
    }
    const info = await macBundleInfo(fresh);
    if (info?.id !== NATIVE_BUNDLE_ID) throw new Error(`not CardMirror Native: ${info?.id ?? 'no bundle'}`);
    await run('/usr/bin/codesign', ['--verify', '--deep', '--strict', fresh]);
    fs.rmSync(aside, { recursive: true, force: true });
    if (fs.existsSync(dest)) fs.renameSync(dest, aside);
    try {
      fs.renameSync(fresh, dest);
    } catch (err) {
      if (fs.existsSync(aside)) fs.renameSync(aside, dest);
      throw err;
    }
    fs.rmSync(aside, { recursive: true, force: true });
    return { path: dest, version: info.version, system: false };
  } catch (err) {
    console.warn('Installing CardMirror Native failed:', err);
    throw new SwitchError('CardMirror Native couldn’t be installed. Nothing was changed.');
  } finally {
    fs.rmSync(fresh, { recursive: true, force: true });
    fs.rmSync(mount, { recursive: true, force: true });
  }
}

const desktopEntryPath = (home: string): string => path.join(home, '.local', 'share', 'applications', LINUX_DESKTOP);

/** An app menu entry, as an AppImage adds none. */
function writeDesktopEntry(home: string, appImage: string): void {
  const file = desktopEntryPath(home);
  const quoted = `"${appImage.replace(/(["`$\\])/g, '\\$1').replace(/%/g, '%%')}"`;
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(
      file,
      `[Desktop Entry]\nType=Application\nName=CardMirror Native\nExec=${quoted} %F\nIcon=cardmirror\nTerminal=false\nCategories=Office;\n`,
    );
  } catch (err) {
    console.warn('No menu entry for CardMirror Native:', err);
  }
}

/** Remove the program. `trash` puts a file or folder in the Trash. */
export async function uninstallNative(
  platform: NativePlatform,
  native: InstalledNative,
  home: string,
  trash: (p: string) => Promise<void>,
): Promise<void> {
  if (native.system) {
    throw new SwitchError('CardMirror Native was installed with your system’s package manager. Remove the cardmirror-native package there.');
  }
  if (platform === 'win32') {
    const uninstaller = path.win32.join(path.win32.dirname(native.path), 'uninstall.exe');
    if (!fs.existsSync(uninstaller)) throw new SwitchError('Its uninstaller is missing. Remove CardMirror Native from Windows Settings → Apps.');
    // It carries on as a copy of itself, so its exit says nothing: wait for
    // the program to be gone. Silent, it keeps Native's data.
    await run(uninstaller, ['/S']);
    for (let i = 0; i < 60 && fs.existsSync(native.path); i++) await new Promise((r) => setTimeout(r, 500));
    if (fs.existsSync(native.path)) throw new SwitchError('Windows didn’t remove it. Try Windows Settings → Apps.');
    return;
  }
  if (platform === 'darwin') {
    // Looked at again right before: only ever this one program.
    if ((await macBundleInfo(native.path))?.id !== NATIVE_BUNDLE_ID) throw new SwitchError('CardMirror Native isn’t where it was. Nothing was removed.');
    await trash(native.path);
    return;
  }
  await trash(native.path);
  fs.rmSync(versionNote(native.path), { force: true });
  fs.rmSync(desktopEntryPath(home), { force: true });
}

// ─── Handing over ──────────────────────────────────────────────────

export interface Handoff {
  /** This app, for Native's way back. */
  app: string;
  /** What Settings → Export settings… writes (never an API key), or null
   *  when the person left the box unticked. */
  settings: Record<string, unknown> | null;
  /** The saved documents that were open. */
  files: string[];
  /** The flow, recents and the like (`native-carry.ts`). */
  carry?: unknown;
}

function writeWhole(file: string, data: unknown): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(`${file}.tmp`, JSON.stringify(data), { mode: 0o600 });
  fs.renameSync(`${file}.tmp`, file);
}

function readObject(file: string): Record<string, unknown> | null {
  try {
    const v = JSON.parse(fs.readFileSync(file, 'utf8')) as unknown;
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** Leave `h` for Native to read as it starts. `returns`: this app reads a
 *  note back, so Native can send more than file names. */
export function writeHandoff(dataDir: string, h: Handoff, now = Date.now()): void {
  writeWhole(path.join(dataDir, HANDOFF_FILE), { version: 1, returns: 1, at: now, ...h });
}

export interface ReturnNote {
  carry: Record<string, unknown>;
  base: Record<string, unknown>;
  fresh: boolean;
}

/** What Native left for this app, if anything. It stays until `finishReturn`. */
export function readReturnNote(dataDir: string, now = Date.now()): ReturnNote | null {
  const file = path.join(dataDir, RETURN_FILE);
  if (!fs.existsSync(file)) return null;
  const note = readObject(file);
  const carry = note?.['carry'];
  if (!carry || typeof carry !== 'object') {
    fs.rmSync(file, { force: true });
    return null;
  }
  const at = typeof note?.['at'] === 'number' ? note['at'] : 0;
  return { carry: carry as Record<string, unknown>, base: readObject(path.join(dataDir, BASE_FILE)) ?? {}, fresh: Math.abs(now - at) < FRESH_MS };
}

/** The note has been dealt with. `base` is null when it couldn't be used. */
export function finishReturn(dataDir: string, base: unknown): void {
  if (base && typeof base === 'object') writeWhole(path.join(dataDir, BASE_FILE), base);
  fs.rmSync(path.join(dataDir, RETURN_FILE), { force: true });
  // An older one going the other way would undo what this one brought.
  fs.rmSync(path.join(dataDir, HANDOFF_FILE), { force: true });
}

const shq = (s: string): string => `'${s.replace(/'/g, `'\\''`)}'`;
const psq = (s: string): string => `'${s.replace(/'/g, "''")}'`;

/** The helper that waits for this app to be gone, then opens `target`; if
 *  that can't be opened, `self` again. Exported for tests. */
export function launchCommand(platform: NativePlatform, pid: number, target: string, self: string): { cmd: string; args: string[] } {
  if (platform === 'win32') {
    const script =
      `Wait-Process -Id ${pid} -Timeout 300 -ErrorAction SilentlyContinue; ` +
      `if (Get-Process -Id ${pid} -ErrorAction SilentlyContinue) { exit 1 }; ` +
      `try { Start-Process -FilePath ${psq(target)} -ErrorAction Stop } catch { Start-Process -FilePath ${psq(self)} }`;
    return { cmd: 'powershell', args: ['-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden', '-Command', script] };
  }
  const wait = `for _ in $(seq 1 600); do kill -0 ${pid} 2>/dev/null || break; sleep 0.5; done; kill -0 ${pid} 2>/dev/null && exit 1; `;
  if (platform === 'darwin') return { cmd: '/bin/bash', args: ['-c', `${wait}open ${shq(target)} || open ${shq(self)}`] };
  // This app's own AppImage surroundings aren't the other's. Without FUSE an
  // AppImage can still unpack itself and run.
  const clean = 'unset APPDIR APPIMAGE ARGV0 OWD; ldconfig -p 2>/dev/null | grep -q libfuse.so.2 || export APPIMAGE_EXTRACT_AND_RUN=1; ';
  return { cmd: '/bin/bash', args: ['-c', `${wait}${clean}if [ -x ${shq(target)} ]; then exec ${shq(target)}; else exec ${shq(self)}; fi`] };
}

/** Start the helper. Called as the app quits, after every window agreed. */
export function openAfterExit(platform: NativePlatform, target: string, self: string): void {
  const { cmd, args } = launchCommand(platform, process.pid, target, self);
  spawn(cmd, args, { detached: true, stdio: 'ignore', windowsHide: true }).unref();
}
