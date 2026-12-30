import { on, send } from './bridge.js';
import * as editor from './editor.js';
import * as notes from './notes.js';
import { command, fillGaps } from './system.js';

const $ = (id) => document.getElementById(id);
const scroll = $('scroll'), article = $('article');

/** Remembers which block is at the top of the view, and puts it back there after a reload. */
function keepPlace() {
  const blocks = [...article.children];
  const top = scroll.getBoundingClientRect().top;
  const index = blocks.findIndex((b) => b.getBoundingClientRect().bottom > top);
  if (index < 0 || scroll.scrollTop === 0) return () => {};
  const text = blocks[index].textContent, offset = blocks[index].getBoundingClientRect().top;
  return () => {
    const now = [...article.children];
    const same = now.map((b, i) => [b, Math.abs(i - index)]).filter(([b]) => b.textContent === text).sort((a, b) => a[1] - b[1]);
    const block = same[0]?.[0] ?? now[Math.min(index, now.length - 1)];
    if (block) scroll.scrollTop += block.getBoundingClientRect().top - offset;
  };
}

on('document', (event) => {
  const restore = editor.leave() ?? keepPlace();
  $('name').textContent = event.name;
  $('folder').textContent = event.folder;
  document.title = event.name;
  article.innerHTML = event.html;
  notes.setDocument(event);
  restore();
  if (!article.dataset.shown) {
    article.dataset.shown = 'yes';
    scroll.focus({ preventScroll: true });
  }
  void article.offsetHeight;
  send('painted');
});
on('comments', (event) => notes.setComments(editor.placed(event.comments)));
on('saved', (event) => notes.saved(event.id));
on('theme', (event) => { document.documentElement.dataset.theme = event.theme; });
on('windowState', (event) => document.body.classList.toggle('maximized', event.maximized));
on('missing', (event) => { $('missing').hidden = !event.missing; });
on('error', (event) => notes.toast(event.message));

article.addEventListener('click', (e) => {
  const link = e.target.closest('a[href]');
  if (!link) return;
  e.preventDefault();
  if (!getSelection().isCollapsed) return;
  const href = link.getAttribute('href');
  if (!href.startsWith('#')) return send('openLink', { href });
  let id = href.slice(1);
  try { id = decodeURIComponent(id); } catch { /* use it as written */ }
  const find = (name) => document.getElementById(`doc-${name}`);
  (find(id) ?? find(id.toLowerCase()))?.scrollIntoView({ behavior: 'smooth', block: 'start' });
});
// Middle and Ctrl clicks would otherwise try to open a browser window.
article.addEventListener('auxclick', (e) => { if (e.target.closest('a')) e.preventDefault(); });

$('theme').onclick = () => send('toggleTheme');
document.querySelectorAll('[data-window]').forEach((b) => { b.onclick = () => (b.dataset.window === 'close' ? editor.close() : send('window', { action: b.dataset.window })); });
document.querySelectorAll('[data-edge]').forEach((edge) => {
  edge.onmousedown = (e) => { if (e.button === 0) send('window', { action: `resize-${edge.dataset.edge}` }); };
});
document.addEventListener('keydown', (e) => {
  if (!command(e) || e.altKey || e.shiftKey) return;
  if (e.key === 'o') send('pickFile');
  else if (e.key === 'w') editor.close();
  else if (e.key === 'e') editor.toggleEdit();
  else if (e.key === 's') editor.saveNow();
  else return;
  e.preventDefault();
});

notes.listen();
fillGaps();
// Loading these now means the first document never shows in a stand-in font.
await Promise.all(['400 16px Hanken', '400 16px Newsreader', '450 14px JetBrains'].map((f) => document.fonts.load(f)));
send('ready');
