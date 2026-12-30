// Maps between what is on screen and offsets in the markdown source.
// Each run of text is a <span data-s data-e>; data-a means it can only be taken whole.

/** Source range covered by characters [from, to) of one run. */
export function runToSource(run, from, to) {
  return run.atomic ? { start: run.s, end: run.e } : { start: run.s + from, end: run.s + to };
}

/** Characters [from, to) of a run that fall inside a source range, or null. */
export function sourceToRun(run, start, end) {
  if (end <= run.s || start >= run.e) return null;
  if (run.atomic) return { from: 0, to: Infinity };
  return { from: Math.max(start, run.s) - run.s, to: Math.min(end, run.e) - run.s };
}

const runOf = (span) => ({ s: +span.dataset.s, e: +span.dataset.e, atomic: 'a' in span.dataset });

/** Number of characters in `span` before a DOM position. */
function charsBefore(span, node, offset) {
  const range = document.createRange();
  range.selectNodeContents(span);
  const side = range.comparePoint(node, offset);
  if (side < 0) return 0;
  if (side > 0) return span.textContent.length;
  range.setEnd(node, offset);
  return range.toString().length;
}

export function selectionToSource(article, range) {
  let start = null, end = null;
  for (const span of article.querySelectorAll('span[data-s]')) {
    if (!range.intersectsNode(span)) {
      if (start !== null) break;
      continue;
    }
    const from = charsBefore(span, range.startContainer, range.startOffset);
    const to = charsBefore(span, range.endContainer, range.endOffset);
    if (from >= to || !span.textContent.slice(from, to).trim()) continue;
    const part = runToSource(runOf(span), from, to);
    start ??= part.start;
    end = part.end;
  }
  return start === null ? null : { start, end };
}

export function clearMarks(article) {
  for (const mark of article.querySelectorAll('mark[data-c]')) {
    const parent = mark.parentNode;
    mark.replaceWith(...mark.childNodes);
    parent.normalize();
  }
}

function wrap(span, from, to, id, skipIndent) {
  const walker = document.createTreeWalker(span, NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  const marks = [];
  let at = 0;
  for (let node of nodes) {
    const length = node.length;
    const a = Math.max(from - at, 0), b = Math.min(to - at, length);
    at += length;
    if (a >= b) continue;
    if (skipIndent) {
      // Highlighting the indentation of code would paint a block over empty space.
      const parts = codeParts(node.data.slice(a, b), skipIndent);
      if (parts.length !== 1 || parts[0].from > 0 || parts[0].to < b - a) {
        let rest = node, done = 0;
        for (const p of parts) {
          const text = rest.splitText(a + p.from - done);
          rest = text.splitText(p.to - p.from);
          done = a + p.to;
          marks.push(markNode(text, id));
        }
        continue;
      }
    }
    if (b < length) node.splitText(b);
    if (a > 0) node = node.splitText(a);
    marks.push(markNode(node, id));
  }
  return marks;
}

function markNode(node, id) {
  const mark = document.createElement('mark');
  mark.dataset.c = id;
  node.replaceWith(mark);
  mark.append(node);
  return mark;
}

/**
 * The stretches of some code worth highlighting: each line without its indentation.
 * `line.fresh` carries over whether the text so far ended at the start of a line.
 */
export function codeParts(text, line) {
  const parts = [];
  let from = -1;
  for (let i = 0; i <= text.length; i++) {
    const c = text[i];
    if (c === undefined || c === '\n' || c === '\r') {
      if (from >= 0) parts.push({ from, to: i });
      from = -1;
      if (c !== undefined) line.fresh = true;
    } else if (from < 0 && (!line.fresh || (c !== ' ' && c !== '\t'))) {
      from = i;
      line.fresh = false;
    }
  }
  return parts;
}

/** Highlights the passage of every comment that has one. */
export function paintMarks(article, comments) {
  clearMarks(article);
  const placed = comments.filter((c) => c.state !== 'lost');
  if (!placed.length) return;
  const spans = [...article.querySelectorAll('span[data-s]')].map((span) => ({ span, ...runOf(span) }));
  for (const c of placed) {
    const marks = [], line = { fresh: false };
    for (const run of spans) {
      const part = sourceToRun(run, c.start, c.end);
      if (!part) continue;
      // Each line of source being edited is its own element, with no line ending in it.
      if (run.span.matches('.ink > div > :first-child')) line.fresh = part.from === 0;
      marks.push(...wrap(run.span, part.from, part.to, c.id, run.span.closest('pre, .ink') && line));
    }
    marks[0]?.classList.add('first');
    marks.at(-1)?.classList.add('last');
    if (c.status === 'resolved') marks.forEach((m) => m.classList.add('resolved'));
  }
}
