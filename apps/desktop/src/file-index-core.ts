/**
 * File-index service CORE — the brain of the out-of-process file search.
 *
 * Owns everything the main process used to do for the command-palette
 * file search, and one thing the renderer used to do:
 *   - the persisted listing cache ({userData}/cmir-file-index.json —
 *     same file, same format as before),
 *   - recursive scans + background revalidation of search roots,
 *   - pruning roots that left settings (pruneIndexRoots),
 *   - SEARCH itself: ranked, exclusion- and format-filtered,
 *     pin-partitioned, windowed results,
 *   - and folder browsing derived on demand from those same indexed paths.
 *
 * Motivation (2026-07-30): the browser process paid for the index
 * (load, walk, persist) and every launch shipped the whole corpus over
 * IPC into the renderer (structured-cloning ~55k entries), which
 * stalled both processes during the seconds after boot — visible as a
 * window resize freezing on the stale frame. Moving index AND search
 * here means the corpus never crosses a process boundary again: the
 * renderer sends a query, a few KB of ranked rows come back.
 *
 * Ranking is the SAME code the renderer used — this module imports
 * `searchFiles` / `matchesAllTokens` etc. from src/editor/file-search.ts
 * (pure TS, no DOM), so palette semantics cannot drift.
 *
 * Pure Node (no `electron` import): unit-tested directly against temp
 * dirs; the utilityProcess entry (file-index-service.ts) is a thin
 * message shim over this. Excluded from the desktop tsc build (the
 * cross-tree import violates its rootDir) — esbuild bundles it, and the
 * root typecheck covers it via the test imports.
 */

import * as fsp from 'node:fs/promises';
import * as path from 'node:path';
import { pruneIndexRoots } from './cmir-index-prune.js';
import { classifyFlowBytes } from './flow-classify.js';
import {
  makeFileEntry,
  searchFiles,
  suggestFiles,
  isPathExcluded,
  fileFormat,
  type FileEntry,
} from '../../../src/editor/file-search.js';
import type {
  FileBrowseParams,
  FileBrowseResult,
  FileIndexQueryParams,
  FileIndexQueryResult,
  FileIndexRefreshResult,
  FileIndexRow,
  FlowQueryParams,
  FlowQueryResult,
  LocateCurrentFileResult,
} from '../../../src/editor/file-index-protocol.js';
import {
  deriveBrowse,
  deriveBrowseAcrossRoots,
  locateInRoots,
  normalizeRelativeDirectory,
} from '../../../src/editor/file-browse.js';
export type { FileIndexRow } from '../../../src/editor/file-index-protocol.js';

/** On-disk entry shape — unchanged from the main-process era so the
 *  existing cache file carries over. `size` is unused today but kept
 *  for a future content index (reparse only changed files). */
export interface StoredEntry {
  path: string;
  relPath: string;
  mtimeMs: number;
  size: number;
  /** .xlsx only (fork, 2026-12-10): 2 = a CardMirror flow, 1 = looks like a
   *  flow, 0 = another spreadsheet, -1 = not read yet (a cloud placeholder).
   *  Spreadsheets never join the document listing; flows are searched on
   *  their own (`queryFlows`). */
  flowColumns?: number;
}

/** Flows bigger than this aren't read to classify them. */
const FLOW_MAX_BYTES = 16 * 1024 * 1024;

function isSpreadsheet(p: string): boolean {
  return /\.xlsx$/i.test(p);
}

/** A macOS Finder alias's data starts with a bookmark: `book` + 4 zero
 *  bytes + `mark` (fork, 2026-12-08). Finder names an alias "1AC.docx alias",
 *  but renamed back to "1AC.docx" it would otherwise list as a document. */
export function looksLikeMacAlias(head: Uint8Array): boolean {
  if (head.length < 12) return false;
  const ascii = (from: number, to: number): string => String.fromCharCode(...head.subarray(from, to));
  return ascii(0, 4) === 'book' && head[4] === 0 && head[5] === 0 && head[6] === 0 && head[7] === 0 && ascii(8, 12) === 'mark';
}

/** Aliases are small; a file bigger than this is never one (and isn't read). */
const ALIAS_MAX_BYTES = 4 * 1024 * 1024;

/** Backward-compatible name used by the existing core tests. */
export type FileIndexQuery = FileIndexQueryParams;

export interface FileIndexCore {
  /** Report the current roots: prune departed ones, ensure the rest are
   *  scanned (cold roots scan in the background; `onChanged` fires when
   *  their listing lands), revalidate the already-cached ones. */
  configure(roots: string[]): Promise<void>;
  /** Forced, immediate re-walk of every root — cached or not, no
   *  revalidation delay — for the user-invoked refresh command. Prunes
   *  departed roots like `configure`, waits out any walk already in
   *  flight for a root rather than racing it, publishes + notifies per
   *  root whose listing changed, and reports what it found. */
  refresh(roots: string[]): Promise<FileIndexRefreshResult>;
  query(q: FileIndexQuery): Promise<FileIndexQueryResult>;
  browse(q: FileBrowseParams): Promise<FileBrowseResult>;
  locateCurrentFile(args: {
    filePath: string;
    roots: string[];
    exclusions: string[];
  }): Promise<LocateCurrentFileResult>;
  /** mtimes for specific paths (the pin warm pass) — honors roots +
   *  exclusions so an excluded pin stays dormant. */
  entriesForPaths(args: {
    paths: string[];
    roots: string[];
    exclusions: string[];
  }): Promise<Array<{ path: string; mtimeMs: number }>>;
  /** The files a scope sees (listing + exclusion/format filters) — what the
   *  tagline index crawls. */
  visibleFiles(args: {
    roots: string[];
    exclusions: string[];
    formats: 'both' | 'cmir' | 'docx';
  }): Array<{ path: string; relPath: string; name: string; mtimeMs: number }>;
  /** Flows in the search folders (fork): .xlsx files that look like flows,
   *  CardMirror's own first, then ranked like file search. */
  queryFlows(q: FlowQueryParams): Promise<FlowQueryResult>;
  /** Settle all in-flight scans/revalidations/writes (tests). */
  idle(): Promise<void>;
}

export function createFileIndexCore(opts: {
  dataDir: string;
  onChanged: (root: string) => void;
  /** Delay before a known root's revalidation WALK starts (default 3s).
   *  Configure fires on palette open — exactly when the user starts
   *  typing — and the walk's stat storm competes with those queries on
   *  this process's one thread; the delay lets the typing burst finish
   *  first. Cold-root scans are never delayed (no data without them).
   *  Tests pass 0. */
  revalidateDelayMs?: number;
}): FileIndexCore {
  const indexPath = path.join(opts.dataDir, 'cmir-file-index.json');
  const mem = new Map<string, StoredEntry[]>();
  /** Per-root search entries derived from `mem` (lowercase match fields
   *  precomputed once per listing, not per query). */
  const derived = new Map<string, FileEntry[]>();
  /** Per-root flows (search entries + kind), kept apart from documents. */
  const derivedFlows = new Map<string, { entry: FileEntry; kind: number }[]>();
  /** Flow verdicts by path + mtime + size, so a rescan reads nothing new. */
  const flowMemo = new Map<string, { mtimeMs: number; size: number; kind: number }>();
  let loadPromise: Promise<void> | null = null;
  // In-flight revalidation walks by root. A Map (not a Set) so `refresh`
  // can await one instead of racing it.
  const revalidating = new Map<string, Promise<void>>();
  const revalidateTimers = new Map<string, ReturnType<typeof setTimeout>>();
  const scanning = new Map<string, Promise<void>>();
  let writeTail: Promise<void> = Promise.resolve();

  function ensureLoaded(): Promise<void> {
    if (!loadPromise) {
      loadPromise = (async () => {
        try {
          const text = await fsp.readFile(indexPath, 'utf8');
          const parsed = JSON.parse(text) as { roots?: Record<string, unknown> };
          if (parsed && parsed.roots && typeof parsed.roots === 'object') {
            for (const [root, entries] of Object.entries(parsed.roots)) {
              if (Array.isArray(entries)) setRoot(root, entries as StoredEntry[]);
            }
          }
        } catch (err) {
          if ((err as NodeJS.ErrnoException).code !== 'ENOENT') {
            console.warn('[file-index] failed to read index:', err);
          }
        }
      })();
    }
    return loadPromise;
  }

  function setRoot(root: string, entries: StoredEntry[]): void {
    mem.set(root, entries);
    derived.set(
      root,
      entries.filter((e) => !isSpreadsheet(e.path)).map((e) => makeFileEntry(e.path, e.relPath, e.mtimeMs)),
    );
    derivedFlows.set(
      root,
      entries
        .filter((e) => isSpreadsheet(e.path) && (e.flowColumns ?? 0) >= 1)
        .map((e) => ({ entry: makeFileEntry(e.path, e.relPath, e.mtimeMs), kind: e.flowColumns ?? 0 })),
    );
    for (const e of entries) {
      if (isSpreadsheet(e.path) && typeof e.flowColumns === 'number' && e.flowColumns >= 0) {
        flowMemo.set(e.path, { mtimeMs: e.mtimeMs, size: e.size, kind: e.flowColumns });
      }
    }
  }

  /** Read an .xlsx just enough to say whether it's a flow (see flow-classify).
   *  Cloud placeholders that hold no data yet aren't read (that would
   *  download them): -1, asked again on the next scan. */
  async function flowKind(full: string, st: { mtimeMs: number; size: number; blocks?: number }): Promise<number> {
    const hit = flowMemo.get(full);
    if (hit && hit.mtimeMs === st.mtimeMs && hit.size === st.size) return hit.kind;
    if (st.size > FLOW_MAX_BYTES) return 0;
    if (process.platform !== 'win32' && st.blocks === 0 && st.size > 0) return -1;
    let kind = 0;
    try {
      kind = classifyFlowBytes(new Uint8Array(await fsp.readFile(full)));
    } catch {
      return -1;
    }
    flowMemo.set(full, { mtimeMs: st.mtimeMs, size: st.size, kind });
    return kind;
  }

  function persist(): Promise<void> {
    const snapshot = Object.fromEntries(mem);
    writeTail = writeTail.catch(() => {}).then(async () => {
      const tmpPath = `${indexPath}.tmp`;
      await fsp.writeFile(tmpPath, JSON.stringify({ version: 1, roots: snapshot }));
      await fsp.rename(tmpPath, indexPath);
    });
    return writeTail;
  }

  /** Whether a file is a Finder alias, by its first bytes; remembered per
   *  path + mtime + size so a rescan reads nothing new. Not read: files too
   *  big to be one, and cloud placeholders that hold no data yet (no blocks:
   *  reading them would download them). Shortcuts and symlinks never get
   *  this far: a `.lnk` doesn't end in .docx or .cmir, and a symlink's
   *  directory entry isn't a plain file. */
  const aliasMemo = new Map<string, { mtimeMs: number; size: number; alias: boolean }>();
  async function isAlias(full: string, st: { mtimeMs: number; size: number; blocks?: number }): Promise<boolean> {
    if (st.size < 12 || st.size > ALIAS_MAX_BYTES) return false;
    // Windows: stat reports no blocks for any file, so an online-only cloud
    // file can't be told apart, and reading one would download it. Finder
    // aliases are a Mac format anyway (Windows' own shortcuts end in .lnk).
    if (process.platform === 'win32') return false;
    if (st.blocks === 0) return false;
    const hit = aliasMemo.get(full);
    if (hit && hit.mtimeMs === st.mtimeMs && hit.size === st.size) return hit.alias;
    let alias = false;
    try {
      const fh = await fsp.open(full, 'r');
      try {
        const head = new Uint8Array(16);
        const { bytesRead } = await fh.read(head, 0, 16, 0);
        alias = looksLikeMacAlias(head.subarray(0, bytesRead));
      } finally {
        await fh.close();
      }
    } catch {
      alias = false;
    }
    aliasMemo.set(full, { mtimeMs: st.mtimeMs, size: st.size, alias });
    return alias;
  }

  /** Walk `root` recursively for openable files (`.cmir` + `.docx`),
   *  recording mtime + size. (Moved verbatim from main.ts.) Finder aliases
   *  named like documents are left out. */
  async function scan(root: string): Promise<StoredEntry[]> {
    const out: StoredEntry[] = [];
    const isOpenable = (name: string): boolean => {
      // Skip Word's `~$…docx` owner/lock files — not real documents.
      if (name.startsWith('~$')) return false;
      const lower = name.toLowerCase();
      return lower.endsWith('.cmir') || lower.endsWith('.docx') || lower.endsWith('.xlsx');
    };
    async function walk(cur: string): Promise<void> {
      let entries;
      try {
        entries = await fsp.readdir(cur, { withFileTypes: true });
      } catch {
        return; // unreadable dir — skip
      }
      for (const ent of entries) {
        const full = path.join(cur, ent.name);
        if (ent.isDirectory()) await walk(full);
        else if (ent.isFile() && isOpenable(ent.name)) {
          try {
            const st = await fsp.stat(full);
            if (await isAlias(full, st)) continue;
            out.push({
              path: full,
              relPath: path.relative(root, full),
              mtimeMs: st.mtimeMs,
              size: st.size,
              ...(isSpreadsheet(full) ? { flowColumns: await flowKind(full, st) } : {}),
            });
          } catch {
            /* vanished between readdir and stat — skip */
          }
        }
      }
    }
    await walk(root);
    return out;
  }

  /** Added / removed / mtime-changed since the cached listing? */
  function listingsDiffer(a: StoredEntry[], b: StoredEntry[]): boolean {
    if (a.length !== b.length) return true;
    const prev = new Map(a.map((e) => [e.path, e.mtimeMs]));
    return b.some((e) => prev.get(e.path) !== e.mtimeMs);
  }

  /** How many files were added, removed, or re-saved between two
   *  listings (the refresh command's report). */
  function countChanges(a: StoredEntry[], b: StoredEntry[]): number {
    const prev = new Map(a.map((e) => [e.path, e.mtimeMs]));
    let n = 0;
    for (const e of b) {
      const was = prev.get(e.path);
      if (was === undefined || was !== e.mtimeMs) n++;
      prev.delete(e.path);
    }
    return n + prev.size; // + removed
  }

  /** Coalesced, delayed revalidation kick (see revalidateDelayMs). */
  function scheduleRevalidate(root: string): void {
    if (revalidateTimers.has(root) || revalidating.has(root)) return;
    const timer = setTimeout(() => {
      revalidateTimers.delete(root);
      revalidate(root);
    }, opts.revalidateDelayMs ?? 3000);
    revalidateTimers.set(root, timer);
  }

  /** Cold root: scan now (background), publish + notify when it lands. */
  function ensureScanned(root: string): void {
    if (mem.has(root)) {
      scheduleRevalidate(root);
      return;
    }
    if (scanning.has(root)) return;
    const job = scan(root)
      .then(async (fresh) => {
        setRoot(root, fresh);
        await persist();
        opts.onChanged(root);
      })
      .catch((err) => console.warn('[file-index] scan failed:', root, err))
      .finally(() => scanning.delete(root));
    scanning.set(root, job);
  }

  function revalidate(root: string): void {
    if (revalidating.has(root)) return;
    const job = scan(root)
      .then(async (fresh) => {
        const prev = mem.get(root);
        if (!prev || listingsDiffer(prev, fresh)) {
          setRoot(root, fresh);
          await persist();
          opts.onChanged(root);
        }
      })
      .catch(() => {})
      .finally(() => revalidating.delete(root));
    revalidating.set(root, job);
  }

  /** Forced re-walk of one root for `refresh`: cancels a pending delayed
   *  revalidation, waits out a walk already running (its result would be
   *  stale a moment later anyway), then walks and publishes. Registers
   *  itself in `revalidating` so configure/revalidate skip the root
   *  meanwhile. Returns the change count against the previous listing
   *  (a cold root counts every file as new). */
  async function forceRescan(root: string): Promise<number> {
    const timer = revalidateTimers.get(root);
    if (timer) {
      clearTimeout(timer);
      revalidateTimers.delete(root);
    }
    await scanning.get(root)?.catch(() => {});
    await revalidating.get(root)?.catch(() => {});
    let changed = 0;
    const job = scan(root).then(async (fresh) => {
      const prev = mem.get(root);
      changed = prev ? countChanges(prev, fresh) : fresh.length;
      if (!prev || changed > 0) {
        setRoot(root, fresh);
        await persist();
        opts.onChanged(root);
      }
    });
    revalidating.set(root, job.catch(() => {}));
    try {
      await job;
    } finally {
      revalidating.delete(root);
    }
    return changed;
  }

  /** Merged, de-duplicated (by path), exclusion- and format-filtered
   *  search entries for the requested roots. */
  function visibleEntries(
    roots: string[],
    exclusions: string[],
    formats: FileIndexQuery['formats'],
    /** Every configured search folder, for the exclusion rule: a search folder
     *  inside an excluded folder is still searched (see `isPathExcluded`). */
    allRoots: string[] = roots,
  ): FileEntry[] {
    const byPath = new Map<string, FileEntry>();
    for (const root of roots) {
      const list = derived.get(root);
      if (!list) continue;
      for (const f of list) {
        if (!byPath.has(f.path)) byPath.set(f.path, f);
      }
    }
    const out: FileEntry[] = [];
    for (const f of byPath.values()) {
      if (exclusions.length > 0 && isPathExcluded(f.path, exclusions, allRoots)) continue;
      if (formats !== 'both' && fileFormat(f.path) !== formats) continue;
      out.push(f);
    }
    return out;
  }

  function indexRow(f: FileEntry, pins: Set<string>): FileIndexRow {
    return {
      path: f.path,
      relPath: f.relPath,
      name: f.name,
      mtimeMs: f.mtimeMs,
      pinned: pins.has(f.path),
    };
  }

  return {
    async configure(roots: string[]): Promise<void> {
      await ensureLoaded();
      const dropped = pruneIndexRoots(mem, roots);
      pruneIndexRoots(derived, roots);
      if (dropped) await persist();
      for (const root of roots) ensureScanned(root);
    },

    async refresh(roots: string[]): Promise<FileIndexRefreshResult> {
      await ensureLoaded();
      const dropped = pruneIndexRoots(mem, roots);
      pruneIndexRoots(derived, roots);
      if (dropped) await persist();
      // A root that is not a directory right now (unmounted drive, cloud
      // folder mid-sync, renamed on disk) is reported, not walked: walking
      // it would replace a good cached listing with an empty one.
      const present = new Set<string>();
      await Promise.all(
        roots.map(async (root) => {
          const st = await fsp.stat(root).catch(() => null);
          if (st?.isDirectory()) present.add(root);
        }),
      );
      const counts = await Promise.all(
        roots.map((root) => (present.has(root) ? forceRescan(root).catch(() => 0) : 0)),
      );
      return {
        roots: roots.length,
        files: roots.reduce((n, root) => n + (mem.get(root)?.length ?? 0), 0),
        changedFiles: counts.reduce((a, b) => a + b, 0),
        missingRoots: roots.filter((r) => !present.has(r)),
      };
    },

    async query(q: FileIndexQuery): Promise<FileIndexQueryResult> {
      await ensureLoaded();
      const entries = visibleEntries(q.roots, q.exclusions, q.formats);
      const ranked = q.fuzzy
        ? suggestFiles(entries, q.query, q.limit)
        : searchFiles(entries, q.query, q.tiebreak, q.folderPriority);
      // ★ manual pins float above the rest (preserving rank inside each
      // partition) in `f`-mode only — the everything search keeps pure
      // rank order, matching the pre-service palette. Flags either way.
      const pins = new Set(q.pins);
      const ordered =
        !q.partitionPins || pins.size === 0
          ? ranked
          : [...ranked.filter((f) => pins.has(f.path)), ...ranked.filter((f) => !pins.has(f.path))];
      const rows = ordered.slice(0, Math.max(0, q.limit)).map((f) => ({
        ...indexRow(f, pins),
      }));
      return { rows, total: ordered.length };
    },

    async browse(q: FileBrowseParams): Promise<FileBrowseResult> {
      await ensureLoaded();
      if (q.location === null) {
        return deriveBrowseAcrossRoots(q.roots, (root) => visibleEntries([root], q.exclusions, q.formats, q.roots), {
          query: q.query,
          sep: path.sep,
          tiebreak: q.tiebreak,
          folderPriority: q.folderPriority,
          pins: q.pins,
          limit: q.limit,
        });
      }
      const root = q.location.root;
      const relDir = normalizeRelativeDirectory(q.location.relativeDirectory, path.sep);
      if (!q.roots.includes(root) || relDir === null) return { rows: [], total: 0, valid: false };
      return deriveBrowse({
        entries: visibleEntries([root], q.exclusions, q.formats, q.roots),
        relDir,
        query: q.query,
        sep: path.sep,
        tiebreak: q.tiebreak,
        folderPriority: q.folderPriority,
        pins: q.pins,
        limit: q.limit,
      });
    },

    async locateCurrentFile(args): Promise<LocateCurrentFileResult> {
      await ensureLoaded();
      const located = locateInRoots(args.filePath, args.roots, path.sep);
      if (!located) return { ok: false, reason: 'outside-roots' };
      if (isPathExcluded(args.filePath, args.exclusions, args.roots)) return { ok: false, reason: 'excluded' };
      return { ok: true, location: located };
    },

    async entriesForPaths(args): Promise<Array<{ path: string; mtimeMs: number }>> {
      await ensureLoaded();
      const wanted = new Set(args.paths);
      const out: Array<{ path: string; mtimeMs: number }> = [];
      for (const f of visibleEntries(args.roots, args.exclusions, 'both')) {
        if (wanted.has(f.path)) out.push({ path: f.path, mtimeMs: f.mtimeMs });
      }
      return out;
    },

    visibleFiles(args) {
      return visibleEntries(args.roots, args.exclusions, args.formats).map((f) => ({
        path: f.path,
        relPath: f.relPath,
        name: f.name,
        mtimeMs: f.mtimeMs,
      }));
    },

    async queryFlows(q: FlowQueryParams): Promise<FlowQueryResult> {
      await ensureLoaded();
      const kinds = new Map<string, number>();
      const byPath = new Map<string, FileEntry>();
      for (const root of q.roots) {
        for (const f of derivedFlows.get(root) ?? []) {
          if (byPath.has(f.entry.path)) continue;
          if (q.exclusions.length > 0 && isPathExcluded(f.entry.path, q.exclusions, q.roots)) continue;
          byPath.set(f.entry.path, f.entry);
          kinds.set(f.entry.path, f.kind);
        }
      }
      const ranked = searchFiles([...byPath.values()], q.query, 'recency');
      // CardMirror's own flows first, keeping rank inside each group.
      const ordered = [
        ...ranked.filter((f) => kinds.get(f.path) === 2),
        ...ranked.filter((f) => kinds.get(f.path) !== 2),
      ];
      return {
        rows: ordered.slice(0, Math.max(0, q.limit)).map((f) => ({
          path: f.path,
          relPath: f.relPath,
          name: f.name,
          mtimeMs: f.mtimeMs,
          cardmirror: kinds.get(f.path) === 2,
        })),
        total: ordered.length,
      };
    },

    async idle(): Promise<void> {
      // Flush delayed revalidations first (tests must not wait out the
      // real-world delay), then settle: a scan can queue a persist and a
      // revalidate can start while we await.
      for (let i = 0; i < 50; i++) {
        for (const [root, timer] of [...revalidateTimers]) {
          clearTimeout(timer);
          revalidateTimers.delete(root);
          revalidate(root);
        }
        const jobs = [...scanning.values()];
        if (jobs.length === 0 && revalidating.size === 0 && revalidateTimers.size === 0) break;
        await Promise.allSettled(jobs);
        await new Promise((r) => setTimeout(r, 10));
      }
      await writeTail.catch(() => {});
    },
  };
}
