// @vitest-environment jsdom
/** The timer's preset buttons say what each preset is for on hover. */
import { describe, it, expect, vi } from 'vitest';
import { mountTimerUI } from '../../src/editor/timer-ui.js';

describe('timer preset tooltips', () => {
  it('Cross-ex, Rebuttal, Constructive', async () => {
    vi.useFakeTimers();
    document.body.innerHTML = '<div id="timer-panel"></div>';
    mountTimerUI();
    const tipFor = async (id: string): Promise<string> => {
      const b = document.getElementById(id)!;
      b.dispatchEvent(new Event('pointerover', { bubbles: true }));
      await vi.advanceTimersByTimeAsync(600);
      const text = document.querySelector('.pmd-ribbon-tooltip')?.textContent ?? '';
      b.dispatchEvent(new Event('pointerout', { bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      return text;
    };
    expect(await tipFor('timer-preset-1-btn')).toBe('Cross-ex');
    expect(await tipFor('timer-preset-2-btn')).toBe('Rebuttal');
    expect(await tipFor('timer-preset-3-btn')).toBe('Constructive');
    vi.useRealTimers();
  });
});
