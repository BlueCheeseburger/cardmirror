import type { FileTiebreak, FolderPriority } from './file-search.js';

/** One ranked file hit — the compact row shared by search and browse. */
export interface FileIndexRow {
  path: string;
  relPath: string;
  name: string;
  mtimeMs: number;
  pinned: boolean;
}

export interface FileIndexQueryParams {
  query: string;
  roots: string[];
  exclusions: string[];
  formats: 'both' | 'cmir' | 'docx';
  tiebreak: FileTiebreak;
  /** Highest-priority / preferred folder sections. Optional — absent
   *  means every folder ranks equally. */
  folderPriority?: FolderPriority;
  pins: string[];
  /** Float pinned rows above the rest for scoped file search. */
  partitionPins: boolean;
  limit: number;
  /** "Did you mean": names a typo or two from `query` (`suggestFiles`)
   *  instead of the ordinary matches. For when those found nothing. */
  fuzzy?: boolean;
}

export interface FileIndexQueryResult {
  rows: FileIndexRow[];
  total: number;
}

/** Flows in the search folders (fork, 2026-12-10). */
export interface FlowQueryParams {
  query: string;
  roots: string[];
  exclusions: string[];
  limit: number;
}

export interface FlowIndexRow {
  path: string;
  relPath: string;
  name: string;
  mtimeMs: number;
  /** Saved by CardMirror (has the hidden `_cardmirror` sheet). */
  cardmirror: boolean;
}

export interface FlowQueryResult {
  rows: FlowIndexRow[];
  total: number;
}

/** A directory within one configured root. Empty relativeDirectory is the
 *  root. Segments use the index service's native separator. */
export interface FileBrowseLocation {
  root: string;
  relativeDirectory: string;
}

export type FileBrowseRow =
  | {
      kind: 'folder';
      name: string;
      relativeDirectory: string;
      /** Directory of the folder relative to the browsed directory ('' for
       *  an immediate subfolder) — the search view reaches any depth. */
      subPath?: string;
      /** The root this row belongs to — set on an all-roots search
       *  (`location: null`), where rows come from several roots. */
      root?: string;
    }
  | ({
      kind: 'file';
      /** Directory of the file relative to the browsed directory ('' when
       *  it sits directly inside it) — the search view reaches any depth. */
      subPath: string;
      /** See the folder row's `root`. */
      root?: string;
    } & FileIndexRow);

export interface FileBrowseParams {
  roots: string[];
  /** The directory to browse — or null for the ROOTS level, where a query
   *  searches every root (folders at any depth + files, each row tagged
   *  with its `root`); an empty query there returns nothing (the palette
   *  lists the roots itself). */
  location: FileBrowseLocation | null;
  /** '' lists the directory (subfolders + direct files); otherwise every
   *  file beneath it is searched, plus subfolders whose name matches. */
  query: string;
  exclusions: string[];
  formats: 'both' | 'cmir' | 'docx';
  tiebreak: FileTiebreak;
  /** Highest-priority / preferred folder sections. Optional — absent
   *  means every folder ranks equally. */
  folderPriority?: FolderPriority;
  pins: string[];
  limit: number;
}

export interface FileBrowseResult {
  rows: FileBrowseRow[];
  total: number;
  /** False when the requested root/directory was invalid or disappeared. */
  valid: boolean;
}

/** Outcome of a forced re-walk of every search root (the "Refresh File
 *  Search Index" command). */
export interface FileIndexRefreshResult {
  /** Roots walked (the configured list, departed ones already pruned). */
  roots: number;
  /** Openable files now indexed across those roots. */
  files: number;
  /** Files added, removed, or re-saved since the previous listing. */
  changedFiles: number;
  /** Roots that do not exist (or cannot be read) on disk right now. */
  missingRoots: string[];
}

export type LocateCurrentFileFailure = 'outside-roots' | 'excluded';

export type LocateCurrentFileResult =
  | { ok: true; location: FileBrowseLocation }
  | { ok: false; reason: LocateCurrentFileFailure };

/** One card-tagline hit (`q` my cards). */
export type { TaglineRow } from './tagline-search.js';

export interface TaglineQueryParams {
  query: string;
  roots: string[];
  exclusions: string[];
  formats: 'both' | 'cmir' | 'docx';
  limit: number;
}

/** `e a <name>`: the author's cards and the headings that answer them. */
export interface AuthorQueryParams extends TaglineQueryParams {
  /** The words that make a heading naming the author read as a response. */
  attackWords: string[];
}

export type AuthorQueryResult = import('./author-search.js').AuthorResult & {
  status: TaglineQueryResult['status'];
};

export interface TaglineQueryResult {
  rows: import('./tagline-search.js').TaglineRow[];
  total: number;
  status: {
    /** Files whose taglines are indexed. */
    indexed: number;
    /** Files in the search folders. */
    files: number;
    /** The background build is still running. */
    running: boolean;
    /** The size cap was reached, so the oldest files are not included. */
    capped: boolean;
  };
}
