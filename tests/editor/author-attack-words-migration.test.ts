// @vitest-environment jsdom
/**
 * The author-search attack words changed on 2026-12-07 (A2 out; strike and the
 * forms of agree in). A stored copy of the old default, never edited, moves to
 * the new list; a list the user edited is kept as it is.
 */
import { describe, it, expect, vi } from 'vitest';
import { DEFAULT_ATTACK_WORDS, PREVIOUS_DEFAULT_ATTACK_WORDS } from '../../src/editor/author-search.js';

async function loadWith(stored: Record<string, unknown>): Promise<string> {
  localStorage.clear();
  localStorage.setItem('pmd-settings', JSON.stringify(stored));
  vi.resetModules();
  const { settings } = await import('../../src/editor/settings.js');
  return settings.get('authorAttackWords');
}

describe('authorAttackWords migration', () => {
  it('the old default becomes the new one', async () => {
    expect(await loadWith({ authorAttackWords: PREVIOUS_DEFAULT_ATTACK_WORDS })).toBe(DEFAULT_ATTACK_WORDS.join(', '));
  });
  it('an edited list is kept', async () => {
    expect(await loadWith({ authorAttackWords: 'AT, A2, hack' })).toBe('AT, A2, hack');
    localStorage.clear();
  });
});
