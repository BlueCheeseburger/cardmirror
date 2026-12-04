// @vitest-environment jsdom
/**
 * The keyboard map on the Keyboard shortcuts screen: key-string parsing, the
 * live binding list (defaults + the user's overrides), and rebinding from the
 * map itself.
 */
import { describe, expect, it, beforeEach, afterEach } from 'vitest';
import { parseKeyString, collectBindings, buildKeyboardMap, comboDisplay } from '../../src/editor/keyboard-map.js';
import { settings } from '../../src/editor/settings.js';

const keyEl = (root: HTMLElement, legend: string): HTMLElement => {
  const k = [...root.querySelectorAll<HTMLElement>('.pmd-kbmap-key')].find(
    (e) => e.querySelector('.pmd-kbmap-lg')?.textContent === legend,
  );
  if (!k) throw new Error(`no key ${legend}`);
  return k;
};

/** Switch the map to the main-modifier layer (Ctrl here; Cmd on a Mac). */
const commandLayer = (root: HTMLElement): void => keyEl(root, 'ctrl').click();
const pressed = (root: HTMLElement): string[] =>
  [...root.querySelectorAll<HTMLElement>('.pmd-kbmap-pill[aria-pressed="true"]')].map((b) => b.textContent ?? '');
const key = (type: 'keydown' | 'keyup', init: KeyboardEventInit, target: EventTarget = document.body): void => {
  target.dispatchEvent(new KeyboardEvent(type, { bubbles: true, ...init }));
};

beforeEach(() => {
  settings.set('ribbonKeyOverrides', {});
  settings.set('keyboardMacros', []);
});
afterEach(() => {
  document.body.innerHTML = '';
  settings.set('ribbonKeyOverrides', {});
  settings.set('keyboardMacros', []);
});

describe('parseKeyString', () => {
  it('splits modifiers from the key', () => {
    expect(parseKeyString('Mod-Shift-8', false)).toEqual({ mods: ['Mod', 'Shift'], base: '8' });
    expect(parseKeyString('Mod-Alt-ArrowUp', false)).toEqual({ mods: ['Mod', 'Alt'], base: 'ArrowUp' });
    expect(parseKeyString('F3', false)).toEqual({ mods: [], base: 'F3' });
    expect(parseKeyString('Mod-Alt-F3', false)).toEqual({ mods: ['Mod', 'Alt'], base: 'F3' });
  });
  it('handles symbol keys, the shifted backquote, and case', () => {
    expect(parseKeyString('Mod--', false)).toEqual({ mods: ['Mod'], base: '-' });
    expect(parseKeyString('Mod-=', false)).toEqual({ mods: ['Mod'], base: '=' });
    expect(parseKeyString('~', false)).toEqual({ mods: ['Shift'], base: '`' });
    expect(parseKeyString('Alt-Shift-V', false)).toEqual({ mods: ['Alt', 'Shift'], base: 'v' });
  });
  it('treats Mod+Tab as Control on a Mac', () => {
    expect(parseKeyString('Mod-Tab', true)).toEqual({ mods: ['Ctrl'], base: 'Tab' });
    expect(parseKeyString('Mod-Tab', false)).toEqual({ mods: ['Mod'], base: 'Tab' });
  });
  it('spells combos per platform', () => {
    expect(comboDisplay(['Mod', 'Shift'], '8', true)).toBe('⌘ ⇧ 8');
    expect(comboDisplay(['Mod', 'Shift'], '8', false)).toBe('Ctrl+Shift+8');
  });
});

describe('collectBindings', () => {
  it('includes the defaults and applies overrides', () => {
    const has = (k: string, id: string) => collectBindings(false).some((b) => b.raw === k && b.id === id);
    expect(has('Mod-b', 'toggleBold')).toBe(true);
    settings.set('ribbonKeyOverrides', { toggleBold: 'Mod-Alt-j' });
    expect(has('Mod-b', 'toggleBold')).toBe(false);
    expect(has('Mod-Alt-j', 'toggleBold')).toBe(true);
  });
  it('an explicitly unbound command has no keys', () => {
    settings.set('ribbonKeyOverrides', { toggleBold: [] });
    expect(collectBindings(false).some((b) => b.id === 'toggleBold')).toBe(false);
  });
  it('lists keyboard macros', () => {
    settings.set('keyboardMacros', [{ id: 'm1', key: 'Mod-Shift-q', text: 'Extend the card' }]);
    expect(collectBindings(false).some((b) => b.id === 'macro:m1' && b.label.includes('Extend the card'))).toBe(true);
  });
});

describe('the map', () => {
  it('starts on the plain layer, with no modifier pressed', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    expect(pressed(map.el)).toEqual([]);
    expect(keyEl(map.el, 'B').classList.contains('pmd-kbmap-bound')).toBe(false);
    map.destroy();
  });

  it('shows the command on the key for the active layer', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    commandLayer(map.el);
    expect(keyEl(map.el, 'B').textContent).toContain('Bold');
    map.destroy();
  });

  it('holding a modifier on its own shows its layer, and letting go goes back', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    key('keydown', { key: 'Control', ctrlKey: true });
    expect(pressed(map.el)).toEqual(['ctrl']);
    expect(keyEl(map.el, 'B').textContent).toContain('Bold');
    key('keydown', { key: 'Shift', ctrlKey: true, shiftKey: true });
    expect(pressed(map.el).sort()).toEqual(['ctrl', 'shift']);
    expect(keyEl(map.el, '8').textContent).toContain('Regrow');
    key('keyup', { key: 'Shift', ctrlKey: true });
    key('keyup', { key: 'Control' });
    expect(pressed(map.el)).toEqual([]);
    map.destroy();
  });

  it('a lone modifier still registers when the dialog stops key events', () => {
    // The reference dialog stops keys in the document's capture phase when
    // focus is outside it; the map listens earlier, on the window.
    const swallow = (e: Event): void => e.stopPropagation();
    document.addEventListener('keydown', swallow, true);
    const map = buildKeyboardMap();
    document.body.append(map.el);
    key('keydown', { key: 'Alt', altKey: true });
    expect(pressed(map.el)).toEqual(['alt']);
    document.removeEventListener('keydown', swallow, true);
    map.destroy();
  });

  it('in the search box, modifiers count but typed letters don\u2019t', () => {
    const map = buildKeyboardMap();
    const input = document.createElement('input');
    document.body.append(map.el, input);
    key('keydown', { key: 'A', shiftKey: true }, input);
    expect(pressed(map.el)).toEqual([]);
    key('keydown', { key: 'Shift', shiftKey: true }, input);
    expect(pressed(map.el)).toEqual(['shift']);
    map.destroy();
  });

  it('leaving the window mid-hold lets go of the preview', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    key('keydown', { key: 'Control', ctrlKey: true });
    expect(pressed(map.el)).toEqual(['ctrl']);
    window.dispatchEvent(new Event('blur'));
    expect(pressed(map.el)).toEqual([]);
    map.destroy();
  });

  it('updates when a keybinding changes', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    commandLayer(map.el);
    expect(keyEl(map.el, 'J').classList.contains('pmd-kbmap-bound')).toBe(false);
    settings.set('ribbonKeyOverrides', { toggleBold: 'Mod-j' });
    expect(keyEl(map.el, 'J').textContent).toContain('Bold');
    expect(keyEl(map.el, 'B').classList.contains('pmd-kbmap-bound')).toBe(false);
    map.destroy();
  });

  it('flags two commands on one key', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    commandLayer(map.el);
    settings.set('ribbonKeyOverrides', { toggleItalic: 'Mod-b' });
    expect(keyEl(map.el, 'B').querySelector('.pmd-kbmap-bang')).not.toBeNull();
    keyEl(map.el, 'B').click();
    expect(map.el.querySelector('.pmd-kbmap-warn')?.textContent).toMatch(/Conflict/);
    map.destroy();
  });

  it('clicking a modifier switches the layer', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    commandLayer(map.el);
    keyEl(map.el, 'shift').click(); // adds Shift to the main modifier: Mod+Shift
    expect(keyEl(map.el, '8').textContent).toContain('Regrow');
    map.destroy();
  });

  it('binds a free key, changes what it does, and can clear it, with no Remove button', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    const pick = (value: string): void => {
      const select = map.el.querySelector<HTMLSelectElement>('.pmd-kbmap-select')!;
      select.value = value;
      select.dispatchEvent(new Event('change'));
    };
    commandLayer(map.el);
    keyEl(map.el, 'J').click();
    pick('toggleItalic');
    expect(settings.get('ribbonKeyOverrides')['toggleItalic']).toContain('Mod-j');
    expect(keyEl(map.el, 'J').textContent).toContain('Italic');
    expect([...map.el.querySelectorAll('.pmd-kbmap-btn')].some((b) => b.textContent === 'Remove')).toBe(false);
    // A bound key shows its command and can be switched to another one.
    expect(map.el.querySelector<HTMLSelectElement>('.pmd-kbmap-select')!.value).toBe('toggleItalic');
    pick('toggleBold');
    expect(settings.get('ribbonKeyOverrides')['toggleBold']).toContain('Mod-j');
    expect(settings.get('ribbonKeyOverrides')['toggleItalic'] ?? []).not.toContain('Mod-j');
    expect(keyEl(map.el, 'J').textContent).toContain('Bold');
    // "Nothing" clears it.
    pick('');
    expect(keyEl(map.el, 'J').classList.contains('pmd-kbmap-bound')).toBe(false);
    map.destroy();
  });

  it('refuses a bare single-character binding', () => {
    const map = buildKeyboardMap();
    document.body.append(map.el);
    keyEl(map.el, 'shift').click(); // the layer is just Shift
    keyEl(map.el, 'J').click();
    const select = map.el.querySelector<HTMLSelectElement>('.pmd-kbmap-select')!;
    select.value = 'toggleItalic';
    select.dispatchEvent(new Event('change'));
    expect(map.el.textContent).toMatch(/Single-character keys must include/);
    map.destroy();
  });
});
