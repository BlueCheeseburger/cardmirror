/**
 * What the windows of one document tell each other (remote-window.ts
 * carries these as notes through the document host). Shared by a
 * single-pane window and a three-pane pane, so a document can have views
 * in both kinds of window at once.
 *
 * The first window of a document does its file work (journal, autosave,
 * saving); the others ask it to, and follow what it reports.
 */

import type { DocDiskInfo } from './disk-conflict.js';

export type SiblingNote =
  /** Save the document (sent to the window doing the file work). */
  | { t: 'please-save' }
  /** The window closing held the speech-document pin: the lowest-
   *  numbered window left takes it. */
  | { t: 'take-speech' }
  /** The cloud badge's state, from the window doing the file work. */
  | { t: 'disk'; handle: string; info: DocDiskInfo | null }
  /** A "changed on disk" decision made in a window that does not do
   *  the file work. */
  | { t: 'disk-choice'; choice: 'theirs' | 'mine' | 'both' }
  /** A save landed. `version` is the document version it wrote: a
   *  window showing exactly that version is clean. */
  | {
      t: 'saved';
      version: number;
      filename: string | null;
      handle: unknown | null;
      format: 'cmir' | 'docx' | null;
      docId: string | null;
    };
