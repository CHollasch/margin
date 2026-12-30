// Editing the markdown source. A text box with invisible text lies over a styled copy of it, so typing
// is the browser's own while headings, code and commented passages are drawn underneath.

import { on, send } from './bridge.js';
import * as notes from './notes.js';
import { lines, shift, shiftPassage, splice, toPlain, toRaw } from './source.js';
import { editing, setSurface } from './surface.js';

const $ = (id) => document.getElementById(id);
const scroll = $('scroll'), article = $('article'), editor = $('editor'), ink = $('ink'), area = $('source');
const toggle = $('edit'), status = $('saved'), clash = $('clash');
const PAUSE = 400; // after typing, before saving

let rev = 0, crlf = false;
let text = ''; // what is drawn
let sent = null; // what the file holds as far as we know; null after a failed save
let waiting = false, clashing = false, timer = 0;
let then = null; // what to do once everything is saved

// ---- Drawing ----

let drawn = [];
function draw() {
  const next = lines(text);
  const same = (a, b) => a && b && a.line === b.line && a.kind === b.kind && a.parts[0]?.[0] === b.parts[0]?.[0];
  let top = 0, end = 0;
  while (top < next.length && same(drawn[top], next[top])) top++;
  while (end < Math.min(next.length, drawn.length) - top && same(drawn.at(-1 - end), next.at(-1 - end))) end++;
  const old = [...ink.children].slice(top, drawn.length - end);
  const fresh = next.slice(top, next.length - end).map(({ kind, parts }) => {
    const row = document.createElement('div');
    row.className = kind;
    for (const [look, part] of parts) {
      const span = document.createElement('span');
      span.className = look;
      span.textContent = part;
      row.append(span);
    }
    if (!parts.length) row.append(document.createElement('br'));
    return row;
  });
  const after = ink.children[drawn.length - end] ?? null;
  old.forEach((row) => row.remove());
  fresh.forEach((row) => ink.insertBefore(row, after));
  drawn = next;
}

/** Comments are found by offsets on the pieces of text, as in the finished page. */
function stamp() {
  let at = 0;
  for (const row of ink.children) {
    for (const span of row.querySelectorAll('span')) {
      span.dataset.s = at;
      span.dataset.e = at += span.textContent.length;
    }
    at++;
  }
}

function redraw() {
  notes.clearMarks();
  draw();
  if (notes.any()) stamp();
}

/** Replaces the text without losing the caret, or the ability to undo. */
function put(next) {
  const change = splice(area.value, next);
  const caret = [shift(area.selectionStart, change), shift(area.selectionEnd, change)];
  const direction = area.selectionDirection;
  if (document.activeElement === area && change.from + change.to > change.at * 2) {
    area.setSelectionRange(change.at, change.from);
    const added = next.slice(change.at, change.to);
    if (added) document.execCommand('insertText', false, added);
    else document.execCommand('delete');
  }
  if (area.value !== next) area.value = next;
  area.setSelectionRange(...caret, direction);
  changed();
}

function changed() {
  if (area.value === text) return;
  const change = splice(text, area.value);
  text = area.value;
  notes.moved((c) => shiftPassage(c, change));
  redraw();
  notes.repaint();
}

// ---- Saving ----

function save(force = false) {
  clearTimeout(timer);
  if (waiting || (clashing && !force)) return;
  if (area.value === sent && !force) return settled();
  waiting = true;
  sent = area.value;
  send('saveEdit', { text: sent, rev, force });
}

function settled() {
  status.textContent = 'Saved';
  const next = then;
  then = null;
  next?.();
}

function failed() {
  waiting = false;
  sent = null;
  status.textContent = 'Not saved';
  if (then) send('stayOpen');
  then = null;
}

on('editSaved', (event) => {
  waiting = false;
  clashing = false;
  clash.hidden = true;
  if (event.text === null) rev = event.rev;
  else if (area.value === sent) {
    sent = event.text;
    rev = event.rev;
    put(event.text);
  }
  if (area.value !== sent) save();
  else settled();
});
on('editFailed', failed);
on('editConflict', () => {
  failed();
  clashing = true;
  clash.hidden = false;
});
on('editText', (event) => {
  crlf = event.crlf;
  if (!editing()) return enter(event);
  // Anything unsaved goes to the app first, which merges the two.
  if (waiting || area.value !== sent) return;
  sent = event.text;
  rev = event.rev;
  put(event.text);
});
on('closing', () => {
  if (clashing) send('stayOpen');
  close();
});

$('mine').onclick = () => { waiting = false; save(true); };
$('theirs').onclick = () => {
  clashing = false;
  clash.hidden = true;
  sent = area.value;
  send('startEdit');
};

function finish(next) {
  if (clashing) return void clash.animate([{ transform: 'translate(-50%,0)' }, { transform: 'translate(-50%,-6px)' }, { transform: 'translate(-50%,0)' }], 220);
  then = next;
  save();
}

// ---- Coming and going ----

/** Keeps the same part of the document at the same height when one view replaces the other. */
const top = () => scroll.getBoundingClientRect().top;
const firstVisible = (items) => items.find((i) => i.getBoundingClientRect().bottom > top() + 8);
function moveTo(element, height) {
  if (element) scroll.scrollTop += element.getBoundingClientRect().top - height;
}

function enter(event) {
  const span = scroll.scrollTop > 0 && firstVisible([...article.querySelectorAll('span[data-s]')]);
  const height = span ? span.getBoundingClientRect().top : 0;
  const offset = span ? (crlf ? toPlain(event.text, +span.dataset.s) : +span.dataset.s) : 0;
  rev = event.rev;
  sent = text = area.value = event.text;
  waiting = clashing = false;
  then = null;
  status.textContent = '';
  setSurface(ink);
  article.hidden = true;
  editor.hidden = false;
  document.body.classList.add('editing');
  toggle.textContent = 'Done';
  redraw();
  if (crlf) notes.moved((c) => ({ ...c, start: toPlain(event.text, c.start), end: toPlain(event.text, c.end) }));
  notes.draw();
  if (span) moveTo(ink.children[text.slice(0, offset).split('\n').length - 1], height);
  const caret = text.lastIndexOf('\n', offset - 1) + 1;
  area.setSelectionRange(caret, caret);
  area.focus({ preventScroll: true });
}

/** Called when the finished page is back. Returns what puts it at the right place. */
export function leave() {
  if (!editing()) return null;
  const row = scroll.scrollTop > 0 && firstVisible([...ink.children]);
  const height = row ? row.getBoundingClientRect().top : 0;
  let offset = 0;
  for (const r of ink.children) {
    if (r === row) break;
    offset += r.textContent.length + 1;
  }
  if (crlf) offset = toRaw(text, offset);
  setSurface(null);
  editor.hidden = true;
  article.hidden = false;
  document.body.classList.remove('editing');
  toggle.textContent = 'Edit';
  status.textContent = '';
  drawn = [];
  ink.replaceChildren();
  return () => {
    if (row) moveTo([...article.querySelectorAll('span[data-s]')].find((s) => +s.dataset.e > offset), height);
    scroll.focus({ preventScroll: true });
  };
}

export function toggleEdit() {
  if (editing()) finish(() => send('stopEdit'));
  else if (!notes.writing()) send('startEdit');
}

/** Closes the window, once what was typed is safe. */
export const close = () => (editing() ? finish(() => send('window', { action: 'close' })) : send('window', { action: 'close' }));
export const saveNow = () => { if (editing()) save(); };

/** The app places comments in the text it last saved. This places them in what has been typed since. */
export function placed(comments) {
  if (!editing() || sent === null || sent === text) return comments;
  const change = splice(sent, text);
  return comments.map((c) => (c.state === 'lost' ? c : shiftPassage(c, change)));
}

toggle.onclick = toggleEdit;
area.oninput = () => {
  changed();
  status.textContent = '';
  clearTimeout(timer);
  timer = setTimeout(save, PAUSE);
};
area.onkeydown = (e) => {
  if (e.key === 'Escape') toggleEdit();
  else if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.altKey) document.execCommand('insertText', false, '  ');
  else return;
  e.preventDefault();
  e.stopPropagation();
};
