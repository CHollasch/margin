// Comments: drawing them, writing them, and keeping them beside their passages.

import { send } from './bridge.js';
import { clearMarks as unmark, paintMarks, selectionToSource } from './document.js';
import { placeNotes, splitReplies, when } from './layout.js';
import { current, editing as editingSource } from './surface.js';
import { command, mac } from './system.js';

const $ = (id) => document.getElementById(id);
const scroll = $('scroll'), sheet = $('sheet'), article = $('article'), aside = $('aside');
const lost = $('lost'), lead = $('lead'), pop = $('pop'), count = $('count');
const narrow = matchMedia('(max-width: 860px)');

const DRAFT = 'draft';
let rev = 0;
let comments = [];
let draft = null; // {start, end, state, quote}
let editing = null; // comment id
let texts = {}; // unfinished text by note id, so redrawing never loses it
let active = null, hovered = null;

const el = (tag, className, text) => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
};
const button = (label, className, onclick) => Object.assign(el('button', className, label), { onclick, type: 'button' });
const marksOf = (id) => current().querySelectorAll(`mark[data-c="${id}"]`);
const all = () => (draft ? [...comments, { ...draft, id: DRAFT, status: 'open' }] : comments);
const busy = () => draft !== null || editing !== null;

// ---- State changes ----

export function setDocument(event) {
  rev = event.rev;
  comments = event.comments;
  if (draft) draft = event.draft ? { ...event.draft } : { ...draft, state: 'lost' };
  if (!comments.some((c) => c.id === editing)) editing = null;
  pop.hidden = true;
  draw();
}

export function setComments(next) {
  comments = next;
  if (editing !== null && !comments.some((c) => c.id === editing)) editing = null;
  if (active !== DRAFT && !comments.some((c) => c.id === active)) active = null;
  draw();
}

/** The app has written the open text box to disk. */
export function saved(id) {
  if (draft) {
    draft = null;
    delete texts[DRAFT];
  } else {
    editing = null;
    delete texts[id];
  }
  active = id;
}

// ---- While the source is edited ----

/** Whether a comment is being written. If so, its box gets the focus. */
export const writing = () => busy() && (focusBox(), true);
export const any = () => comments.length > 0;
export const clearMarks = () => unmark(current());

/** The text has changed. `move` gives a comment with its new offsets. */
export function moved(move) {
  comments = comments.map((c) => (c.state === 'lost' ? c : move(c)));
}

/** Draws the marks again, but the notes only if one lost its passage. */
export function repaint() {
  paintMarks(current(), all());
  if ([...aside.children].some((n) => !marksOf(n.dataset.c).length)) draw();
  else layout();
}

function startDraft() {
  const selection = getSelection();
  if (busy()) return focusBox();
  if (selection.isCollapsed || !article.contains(selection.anchorNode)) return;
  const range = selectionToSource(article, selection.getRangeAt(0));
  if (!range) return;
  send('startDraft', { ...range, rev });
  draft = { ...range, state: 'found', quote: '' };
  active = DRAFT;
  selection.removeAllRanges();
  pop.hidden = true;
  draw();
  focusBox();
}

function save(id) {
  const body = (texts[id] ?? '').trim();
  if (!body) return;
  if (id === DRAFT) send('saveDraft', { body });
  else send('editComment', { id, body });
}

function cancel(id) {
  delete texts[id];
  if (id === DRAFT) {
    draft = null;
    send('cancelDraft');
  } else editing = null;
  active = null;
  draw();
  scroll.focus({ preventScroll: true });
}

function edit(c) {
  if (busy()) return focusBox();
  editing = active = c.id;
  texts[c.id] = c.body;
  draw();
  focusBox();
}

function focusBox() {
  const box = document.querySelector('.note textarea');
  box?.focus({ preventScroll: true });
  box?.setSelectionRange(box.value.length, box.value.length);
  box?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
}

function activate(id, reveal) {
  if (busy()) return;
  active = id;
  layout();
  if (reveal) (marksOf(id)[0] ?? document.querySelector(`.note[data-c="${id}"]`))?.scrollIntoView({ block: 'center', behavior: 'smooth' });
}

function next() {
  const open = comments.filter((c) => c.status === 'open').sort((a, b) => a.start - b.start);
  if (open.length) activate(open[(open.findIndex((c) => c.id === active) + 1) % open.length].id, true);
}

// ---- Drawing ----

function box(id) {
  const area = el('textarea');
  area.placeholder = 'What should change?';
  area.value = texts[id] ?? '';
  area.setAttribute('aria-label', 'Comment');
  // Older versions of WebKit can't size a text box to its contents.
  const grow = () => {
    if (CSS.supports('field-sizing', 'content')) return;
    area.style.height = 'auto';
    area.style.height = `${area.scrollHeight + 2}px`;
  };
  const go = button(id === DRAFT ? 'Comment' : 'Save', 'go', () => save(id));
  go.disabled = !area.value.trim();
  area.oninput = () => {
    texts[id] = area.value;
    go.disabled = !area.value.trim();
    grow();
    layout();
  };
  queueMicrotask(grow);
  area.onkeydown = (e) => {
    if (e.key === 'Enter' && command(e)) save(id);
    if (e.key === 'Escape') cancel(id);
    e.stopPropagation();
  };
  const act = el('div', 'act');
  act.append(go, button('Cancel', 'no', () => cancel(id)), el('span', '', mac ? '⌘ Return' : 'Ctrl+Enter'));
  return [area, act];
}

function note(c) {
  const node = el('div', `note ${c.status}`);
  node.dataset.c = c.id;
  const writing = c.id === DRAFT || c.id === editing;
  if (c.state === 'lost' && c.quote) node.append(el('p', 'quote', c.quote));
  if (writing) {
    node.append(...box(c.id));
    return node;
  }
  const resolved = c.status === 'resolved';
  const label = [resolved ? 'Resolved' : when(c.created), c.state === 'changed' && 'Passage edited'].filter(Boolean).join(', ');
  const meta = el('div', 'meta');
  meta.append(el('span', '', label), el('span', 'gap'));
  if (!resolved) meta.append(button('Edit', '', () => edit(c)));
  meta.append(
    button(resolved ? 'Reopen' : 'Resolve', '', () => send('setStatus', { id: c.id, status: resolved ? 'open' : 'resolved' })),
    button('Delete', '', () => {
      send('deleteComment', { id: c.id });
      toast('Comment deleted', 'Undo', () => send('undoDelete'));
    }),
  );
  node.append(meta);
  for (const part of splitReplies(c.body)) {
    if (!part.who) node.append(el('div', 'text', part.text));
    else {
      const reply = el('div', 'reply');
      reply.append(el('b', '', `${part.who} `), part.text);
      node.append(reply);
    }
  }
  return node;
}

export function draw() {
  const focused = document.activeElement?.closest?.('.note textarea') && [document.activeElement.selectionStart, document.activeElement.selectionEnd];
  const items = all();
  paintMarks(current(), items);
  // A passage can vanish from view even though its text is in the file, e.g. inside a link target.
  const homeless = (c) => c.state === 'lost' || !marksOf(c.id).length;
  const beside = items.filter((c) => !homeless(c)), below = items.filter(homeless);

  const before = current().getBoundingClientRect().left;
  const had = document.body.classList.contains('has-notes');
  document.body.classList.toggle('has-notes', beside.length > 0);

  article.querySelectorAll('.slot').forEach((s) => s.remove());
  aside.replaceChildren();
  if (narrow.matches && editingSource()) {
    // Boxes between the lines would pull the source apart from the text box over it.
  } else if (narrow.matches) {
    for (const c of [...beside].sort((a, b) => a.start - b.start)) {
      if (c.status === 'resolved' && c.id !== active) continue;
      let block = [...marksOf(c.id)].at(-1);
      while (block.parentElement !== article) block = block.parentElement;
      let slot = block.nextElementSibling;
      if (!slot?.classList.contains('slot')) block.after((slot = el('div', 'slot')));
      slot.append(note(c));
    }
  } else aside.append(...beside.map(note));

  lost.hidden = !below.length;
  lost.replaceChildren(el('h2', '', 'Passage no longer in the document'), ...below.map(note));

  const open = comments.filter((c) => c.status === 'open').length;
  count.hidden = !open;
  count.textContent = open === 1 ? '1 comment' : `${open} comments`;

  aside.classList.remove('settled');
  layout();
  if (had !== beside.length > 0 && !narrow.matches && !matchMedia('(prefers-reduced-motion: reduce)').matches && article.dataset.shown) {
    const shift = before - current().getBoundingClientRect().left;
    sheet.animate([{ transform: `translateX(${shift}px)` }, { transform: 'none' }], { duration: 240, easing: 'cubic-bezier(.2,.8,.2,1)' });
  }
  void aside.offsetHeight;
  aside.classList.add('settled');
  if (focused) {
    const area = document.querySelector('.note textarea');
    area?.focus({ preventScroll: true });
    area?.setSelectionRange(...focused);
  }
}

export function layout() {
  const on = busy() ? active : hovered ?? active;
  document.querySelectorAll('.note').forEach((n) => n.classList.toggle('on', n.dataset.c === String(on)));
  current().querySelectorAll('mark').forEach((m) => m.classList.toggle('on', m.dataset.c === String(on)));
  lead.classList.remove('show');
  if (narrow.matches || !aside.children.length) return;

  const top = aside.getBoundingClientRect().top;
  const items = [...aside.children].map((n) => {
    const line = marksOf(n.dataset.c)[0].getClientRects()[0];
    // Line up the first line of the comment with the first line of its passage.
    const offset = n.querySelector('textarea') ? 10 : 26;
    return { id: n.dataset.c, y: line.top - top - offset, h: n.offsetHeight, n, line, offset };
  });
  const tops = placeNotes(items, String(active), 18);
  for (const item of items) item.n.style.top = `${tops.get(item.id)}px`;
  aside.style.minHeight = `${Math.max(0, ...items.map((i) => tops.get(i.id) + i.h))}px`;

  const item = items.find((i) => i.id === String(on));
  if (!item) return;
  const s = sheet.getBoundingClientRect(), a = current().getBoundingClientRect();
  const y1 = item.line.bottom - s.top + 1, y2 = top - s.top + tops.get(item.id) + item.offset + 11;
  const x2 = aside.getBoundingClientRect().left - s.left - 14, bend = Math.min(a.right - s.left + 18, x2 - 20);
  lead.firstElementChild.setAttribute('d', `M${item.line.left - s.left} ${y1}H${bend}L${x2 - 6} ${y2}H${x2}`);
  lead.lastElementChild.setAttribute('cx', x2);
  lead.lastElementChild.setAttribute('cy', y2);
  lead.classList.add('show');
}

let toastTimer;
export function toast(message, action, run) {
  const node = $('toast'), [text, act] = node.children;
  text.textContent = message;
  act.hidden = !action;
  act.textContent = action ?? '';
  act.onclick = () => { node.hidden = true; run(); };
  node.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { node.hidden = true; }, 7000);
}

// ---- Input ----

function offerComment() {
  const selection = getSelection();
  const usable = !busy() && !selection.isCollapsed && article.contains(selection.anchorNode) && article.contains(selection.focusNode)
    && selectionToSource(article, selection.getRangeAt(0));
  pop.hidden = !usable;
  if (!usable) return;
  const rects = [...selection.getRangeAt(0).getClientRects()].filter((r) => r.width > 1);
  if (!rects.length) return void (pop.hidden = true);
  const s = sheet.getBoundingClientRect(), view = scroll.getBoundingClientRect();
  const first = rects[0], last = rects.at(-1);
  const above = first.top - 44 > view.top;
  const near = above ? first : last;
  pop.style.left = `${Math.min(Math.max(near.left + near.width / 2 - s.left, 60), s.width - 60)}px`;
  pop.style.top = `${above ? first.top - s.top - 42 : last.bottom - s.top + 8}px`;
}

export function listen() {
  document.addEventListener('mouseup', (e) => { if (e.target !== pop) setTimeout(offerComment); });
  document.addEventListener('keyup', (e) => { if (e.shiftKey || e.key === 'Shift') offerComment(); });
  document.addEventListener('selectionchange', () => { if (getSelection().isCollapsed) pop.hidden = true; });
  pop.onmousedown = (e) => e.preventDefault();
  pop.onclick = startDraft;
  count.onclick = next;

  document.addEventListener('keydown', (e) => {
    if (command(e) && e.altKey && e.code === 'KeyM') {
      e.preventDefault();
      startDraft();
    } else if (e.key === 'Escape') {
      getSelection().removeAllRanges();
      if (!busy()) activate(null);
    }
  });

  document.addEventListener('mouseover', (e) => {
    const id = e.target.closest?.('mark[data-c], .note')?.dataset.c ?? null;
    if (id !== hovered) {
      hovered = id;
      layout();
    }
  });
  sheet.addEventListener('click', (e) => {
    if (e.target.closest('button, textarea, a') || !getSelection().isCollapsed) return;
    const id = e.target.closest('mark[data-c], .note')?.dataset.c;
    const c = comments.find((c) => String(c.id) === id);
    if (busy()) return;
    activate(c?.id ?? null);
    if (narrow.matches && c?.status === 'resolved') draw();
  });

  narrow.addEventListener('change', draw);
  // Images, fonts and resizing all move passages.
  const resized = new ResizeObserver(() => {
    aside.classList.remove('settled');
    layout();
    void aside.offsetHeight;
    aside.classList.add('settled');
  });
  resized.observe(article);
  resized.observe($('ink'));
  article.addEventListener('toggle', layout, true);
}
