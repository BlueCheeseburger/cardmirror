// @vitest-environment jsdom
/**
 * The "already open" question on its own: wording, button order, the
 * greyed-out second view with its reason, and the keys.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { askAlreadyOpen, SECOND_VIEW_COLLAB_REASON } from '../../src/editor/already-open-prompt.js';

const dialog = (): HTMLElement => document.querySelector<HTMLElement>('.pmd-route-dialog')!;
const buttons = (): HTMLButtonElement[] => [...dialog().querySelectorAll<HTMLButtonElement>('button')];
const key = (k: string): void => {
  dialog().dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
};

afterEach(() => {
  document.body.innerHTML = '';
});

describe('askAlreadyOpen', () => {
  it('names the file and says what a second view is', () => {
    void askAlreadyOpen({ name: 'Neg Case.cmir' });
    expect(dialog().textContent).toContain('"Neg Case.cmir" is already open.');
    expect(dialog().textContent).toContain('not a copy');
    expect(buttons().map((b) => b.textContent)).toEqual(['Cancel', 'Open a second view', 'Go to it']);
    key('Escape');
  });

  it('says when the open copy is in another window', () => {
    void askAlreadyOpen({ name: 'Neg Case.cmir', elsewhere: true });
    expect(dialog().textContent).toContain('"Neg Case.cmir" is already open in another window.');
    key('Escape');
  });

  it('Enter goes to it; Esc cancels; the buttons answer', async () => {
    let p = askAlreadyOpen({ name: 'A.cmir' });
    key('Enter');
    expect(await p).toBe('go');
    p = askAlreadyOpen({ name: 'A.cmir' });
    key('Escape');
    expect(await p).toBeNull();
    p = askAlreadyOpen({ name: 'A.cmir' });
    buttons().find((b) => b.textContent === 'Open a second view')!.click();
    expect(await p).toBe('second-view');
  });

  it('greys out Open a second view with the reason as its tooltip', async () => {
    const p = askAlreadyOpen({ name: 'A.cmir', secondViewUnavailable: SECOND_VIEW_COLLAB_REASON });
    const second = buttons().find((b) => b.textContent === 'Open a second view')!;
    expect(second.disabled).toBe(true);
    expect(second.title).toBe(SECOND_VIEW_COLLAB_REASON);
    // Enter still goes to it.
    key('Enter');
    expect(await p).toBe('go');
  });
});
