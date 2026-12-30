// Find in the document, for systems whose web engine doesn't have it.

import { current } from './surface.js';

const $ = (id) => document.getElementById(id);
const bar = $('find'), [input, status] = bar.children;
let found = [], at = -1, last = '';

/** Every place the text appears, including across formatting, but not across paragraphs. */
function search(text) {
  const wanted = text.toLowerCase(), ranges = [];
  if (!wanted) return ranges;
  const walker = document.createTreeWalker(current(), NodeFilter.SHOW_TEXT);
  let block = null, nodes = [], joined = '';
  const finish = () => {
    const lower = joined.toLowerCase();
    // Lowercasing can change the length of rare letters, which would shift every position.
    const hay = lower.length === joined.length ? lower : joined;
    const place = (i, end) => {
      const n = nodes.findLast(({ start }) => (end ? start < i : start <= i));
      return [n.node, i - n.start];
    };
    for (let i = hay.indexOf(wanted); i >= 0; i = hay.indexOf(wanted, i + wanted.length)) {
      const range = document.createRange();
      range.setStart(...place(i, false));
      range.setEnd(...place(i + wanted.length, true));
      ranges.push(range);
    }
    nodes = [];
    joined = '';
  };
  while (walker.nextNode()) {
    const node = walker.currentNode;
    if (!node.data || node.parentElement.closest('.slot')) continue;
    const own = node.parentElement.closest('p,li,h1,h2,h3,h4,h5,h6,td,th,pre,summary,dt,dd,div');
    if (own !== block) finish();
    block = own;
    nodes.push({ node, start: joined.length });
    joined += node.data;
  }
  finish();
  return ranges;
}

function paint() {
  if (window.CSS?.highlights) {
    CSS.highlights.set('found', new Highlight(...found));
    CSS.highlights.set('found-now', new Highlight(...found.slice(at, at + 1)));
  }
  status.textContent = !input.value ? '' : found.length ? `${at + 1} of ${found.length}` : 'Not found';
}

function go(step) {
  // Searched each time, because the document may have changed.
  found = search(input.value);
  if (!found.length) at = -1;
  else if (input.value !== last) {
    const top = $('scroll').getBoundingClientRect().top;
    at = Math.max(0, found.findIndex((r) => r.getBoundingClientRect().bottom > top));
  } else at = (at + step + found.length) % found.length;
  last = input.value;
  paint();
  const range = found[at];
  if (!range) return;
  const view = $('scroll').getBoundingClientRect(), place = range.getBoundingClientRect();
  if (place.top < view.top + 60 || place.bottom > view.bottom - 40) $('scroll').scrollTop += place.top - view.top - view.height / 3;
}

function close() {
  bar.hidden = true;
  found = [];
  at = -1;
  input.value = last = '';
  paint();
  $('scroll').focus({ preventScroll: true });
}

export function openFind() {
  bar.hidden = false;
  input.focus();
  input.select();
}

input.oninput = () => go(0);
input.onkeydown = (e) => {
  if (e.key === 'Enter') go(e.shiftKey ? -1 : 1);
  else if (e.key === 'Escape') close();
  else return;
  e.preventDefault();
  e.stopPropagation();
};
