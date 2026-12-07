// @vitest-environment jsdom
/** The shared-timer icon under ↻: hidden unless shared; crossed out offline. */
import { describe, it, expect, afterEach } from 'vitest';
import { mountTimerUI, setTimerSyncState } from '../../src/editor/timer-ui.js';
import { settings } from '../../src/editor/settings.js';

const icon = (): HTMLElement => document.querySelector('#timer-reset-btn .pmd-timer-sync')!;
const panel = (): HTMLElement => document.getElementById('timer-panel')!;

describe('shared-timer icon', () => {
  afterEach(() => {
    setTimerSyncState('off');
    settings.set('timerSyncPreview', 'off');
  });
  it('hidden while not shared; shown when synced; crossed out offline; ↻ stays', () => {
    document.body.innerHTML = '<div id="timer-panel"></div>';
    mountTimerUI();
    expect(document.querySelector('#timer-reset-btn .pmd-timer-reset-glyph')?.textContent).toBe('↻');
    expect(icon().hidden).toBe(true);
    expect(panel().classList.contains('pmd-timer-synced')).toBe(false);
    setTimerSyncState('synced');
    expect(icon().hidden).toBe(false);
    expect(panel().classList.contains('pmd-timer-synced')).toBe(true);
    expect(icon().classList.contains('pmd-timer-sync-offline')).toBe(false);
    setTimerSyncState('offline');
    expect(icon().classList.contains('pmd-timer-sync-offline')).toBe(true);
    setTimerSyncState('off');
    expect(icon().hidden).toBe(true);
    // The settings-file preview shows it too.
    settings.set('timerSyncPreview', 'synced');
    expect(icon().hidden).toBe(false);
  });
});
