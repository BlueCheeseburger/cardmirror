/**
 * Settings → General → CardMirror Native: the way over to the native
 * edition, and removing it again. The work is main's (native-switch.ts);
 * this is the section, its questions, and the small panel that shows the
 * download while the person keeps working.
 */

import type { ElectronHost, NativeProgressIpc, NativeStateIpc } from './host/electron-host.js';
import { collectCarry } from './native-carry.js';
import { enabledPluginIds } from './plugins-store.js';
import { settings } from './settings.js';
import { alertDialog, promptForRouteChoice } from './text-prompt.js';
import { showToast } from './toast.js';
import { openLayout } from './workspace-store.js';

type Available = Extract<NativeStateIpc, { supported: true }>;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, text = ''): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = cls;
  if (text) e.textContent = text;
  return e;
}

/** What goes to Native, as things stand. */
export function nativeLuggage(): { settings: Record<string, unknown>; carry: unknown } {
  return { settings: { ...settings.exportObject(), enabledPlugins: enabledPluginIds() }, carry: collectCarry(openLayout()) };
}

/** The section. Empty, and hidden, until main says Native is made for this
 *  computer. */
export function buildNativeSection(host: ElectronHost, closeSettings: () => void): HTMLElement {
  const wrap = el('section', 'pmd-install-info-section pmd-native-section');
  wrap.dataset['anchor'] = 'cardmirror-native';
  wrap.hidden = true;
  // The heading is there from the start, so a search typed before the
  // answer comes still finds it.
  wrap.appendChild(el('hr', 'pmd-install-info-divider'));
  const heading = el('div', 'pmd-install-info-heading', 'CardMirror Native ');
  heading.appendChild(el('span', 'pmd-native-pill', 'Preview'));
  wrap.appendChild(heading);
  const body = el('div', 'pmd-native-body');
  wrap.appendChild(body);

  const render = async (): Promise<void> => {
    const state = await host.nativeState().catch(() => null);
    wrap.hidden = !state?.supported;
    if (!state?.supported) return;
    body.replaceChildren(
      el(
        'p',
        'pmd-native-text',
        state.installed
          ? 'CardMirror Native is installed. You can switch between the two at any time.'
          : 'The same CardMirror, rebuilt to start faster and use less memory. It installs next to this app, and you can come back at any time.',
      ),
      el('p', 'pmd-native-text pmd-native-muted', 'It’s a preview: newer, and less tested than this app.'),
    );
    const actions = el('div', 'pmd-install-info-actions');
    const go = el('button', 'pmd-install-info-btn', state.installed ? 'Open CardMirror Native…' : 'Switch to CardMirror Native…');
    go.type = 'button';
    go.disabled = panel !== null;
    go.addEventListener('click', () => void askToSwitch(host, state, closeSettings));
    actions.appendChild(go);
    if (state.installed) {
      const remove = el('button', 'pmd-install-info-btn', 'Uninstall CardMirror Native…');
      remove.type = 'button';
      remove.addEventListener('click', async () => {
        remove.disabled = true;
        await askToUninstall(host, state, closeSettings);
        remove.disabled = false;
        void render();
      });
      actions.appendChild(remove);
    }
    body.appendChild(actions);
  };
  void render();
  return wrap;
}

async function askToSwitch(host: ElectronHost, state: Available, closeSettings: () => void): Promise<void> {
  const download = !state.installed || state.needsUpdate;
  // Native has settings of its own once it has been used; an update leaves them.
  const first = !state.installed;
  const list = el('ul', 'pmd-native-list');
  const item = (lead: string, rest: string): void => {
    const li = el('li', '');
    li.append(el('strong', '', lead), ` ${rest}`);
    list.appendChild(li);
  };
  // Opening a copy that has settings of its own leaves them be, unless ticked.
  item(
    'Comes with you:',
    `${first ? 'your settings, ' : ''}open documents and your flow (unsaved flow changes too), recent files, pins, dictionary, flow presets, quick cards, flashcards and plugins.`,
  );
  item('Set up again:', 'API keys, and pairing for shared documents.');
  item('This app stays installed.', 'Go back from Native’s settings.');
  const label = el('label', 'pmd-install-info-launch-toggle pmd-native-copy');
  const copy = el('input', '');
  copy.type = 'checkbox';
  copy.checked = first;
  label.append(copy, el('span', '', first ? 'Copy my settings to Native' : 'Copy my settings to Native again, over its own'));
  const box = el('div', 'pmd-native-dialog');
  box.append(el('p', 'pmd-native-text', 'It’s a preview, so expect some rough edges.'), list, label);

  const choice = await promptForRouteChoice<'go'>({
    message: state.installed ? 'Open CardMirror Native?' : 'Switch to CardMirror Native?',
    body: box,
    choices: [
      {
        value: 'go',
        label: state.installed ? 'Open' : 'Switch',
        description: download ? `Downloads about ${state.downloadMb} MB, then restarts in Native` : 'Closes this app and opens Native',
      },
    ],
  });
  if (choice !== 'go') return;
  closeSettings();
  await runSwitch(host, copy.checked);
}

/** Shows while a switch runs, one at a time. */
let panel: HTMLElement | null = null;

const mb = (n: number): number => Math.round(n / (1024 * 1024));

async function runSwitch(host: ElectronHost, copySettings: boolean): Promise<void> {
  if (panel) return;
  const shown = el('div', 'pmd-native-panel');
  panel = shown;
  shown.setAttribute('role', 'status');
  const title = el('div', 'pmd-route-header', 'Getting CardMirror Native…');
  const track = el('div', 'pmd-native-track');
  const bar = el('div', 'pmd-native-bar');
  track.appendChild(bar);
  const note = el('div', 'pmd-native-text pmd-native-muted', 'You can keep working; we’ll ask before closing anything.');
  const cancel = el('button', 'pmd-install-info-btn', 'Cancel');
  cancel.type = 'button';
  cancel.addEventListener('click', () => void host.nativeSwitchCancel());
  shown.append(title, track, note, cancel);
  // Shown with the first progress: opening a copy already here has none.
  const off = host.onNativeProgress((p: NativeProgressIpc) => {
    if (!shown.isConnected) document.body.appendChild(shown);
    if ('installing' in p) {
      title.textContent = 'Installing CardMirror Native…';
      bar.style.width = '100%';
      note.textContent = 'Almost there. You’ll be asked about unsaved documents.';
      cancel.hidden = true;
      return;
    }
    bar.style.width = `${p.total > 0 ? Math.min(100, (p.done / p.total) * 100) : 0}%`;
    note.textContent = `${mb(p.done)} of ${mb(p.total)} MB. You can keep working; we’ll ask before closing anything.`;
  });
  let result: Awaited<ReturnType<ElectronHost['nativeSwitch']>>;
  try {
    const { settings: mine, carry } = nativeLuggage();
    result = await host.nativeSwitch(copySettings ? mine : null, carry);
  } catch {
    result = { status: 'error' };
  } finally {
    off();
    shown.remove();
    panel = null;
  }
  if (result.status !== 'error') return;
  const again = await promptForRouteChoice<'again'>({
    message: 'Couldn’t switch to CardMirror Native',
    detail: result.message ?? 'Something went wrong. Nothing was changed, and you’re still in CardMirror.',
    choices: [{ value: 'again', label: 'Try again' }],
    cancelLabel: 'Close',
  });
  if (again === 'again') await runSwitch(host, copySettings);
}

async function askToUninstall(host: ElectronHost, state: Available, closeSettings: () => void): Promise<void> {
  const ok = await promptForRouteChoice<'remove'>({
    message: 'Uninstall CardMirror Native?',
    detail:
      'This removes the CardMirror Native app only. This app, your documents, quick cards, flashcards and plugins aren’t touched. Native’s own settings are kept, in case you come back to it.',
    choices: [{ value: 'remove', label: 'Uninstall' }],
  });
  if (ok !== 'remove') return;
  const result = await host.nativeUninstall().catch(() => ({ status: 'error' as const, message: undefined }));
  if (result.status === 'done') {
    showToast('CardMirror Native was uninstalled.');
    return;
  }
  if (result.status === 'waiting') {
    const open = await promptForRouteChoice<'open'>({
      message: 'Some cards in Native aren’t saved yet',
      detail:
        'You changed quick cards or flashcards in Native while this app was open. Native saves them the next time it runs on its own. Open it once, come back, and uninstall it then.',
      choices: [{ value: 'open', label: 'Open CardMirror Native', description: 'Closes this app and opens Native' }],
    });
    if (open === 'open') {
      closeSettings();
      await runSwitch(host, false);
    }
    return;
  }
  await alertDialog(result.message ?? 'It couldn’t be removed. Nothing was changed.', { title: 'Couldn’t uninstall CardMirror Native' });
}
