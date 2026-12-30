// What differs between systems. The app writes the system's name into the page.

import { send } from './bridge.js';
import { openFind } from './find.js';

const os = document.documentElement.dataset.os;
export const mac = os === 'macos';

/** Whether the key that starts a shortcut on this system is down: Command on a Mac, otherwise Control. */
export const command = (e) => (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey);

/** WebView2 drags by `app-region`, and finds, prints and zooms by itself. WebKit leaves these to us. */
export function fillGaps() {
  if (os === 'windows') return;

  const bar = document.querySelector('.bar');
  bar.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.target.closest('button')) return;
    e.preventDefault();
    send('window', { action: e.detail === 2 ? 'maximize' : 'drag' });
  });

  let zoom = 1;
  const steps = [0.5, 0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
  const zoomTo = (factor) => { zoom = factor ?? zoom; send('zoom', { factor: zoom }); };
  const bigger = () => zoomTo(steps.find((s) => s > zoom));
  const smaller = () => zoomTo(steps.findLast((s) => s < zoom));
  const keys = { f: openFind, p: () => send('print'), '=': bigger, '+': bigger, '-': smaller, 0: () => zoomTo(1) };
  document.addEventListener('keydown', (e) => {
    const run = command(e) && !e.altKey && keys[e.key];
    if (!run) return;
    e.preventDefault();
    run();
  });
  document.addEventListener('wheel', (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    if (e.deltaY) (e.deltaY < 0 ? bigger : smaller)();
  }, { passive: false });
}
