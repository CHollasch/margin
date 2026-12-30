// Pure text work for the editor: no DOM, so it can be tested on its own.

/** The smallest single replacement that turns one text into another: old [at, from) becomes new [at, to). */
export function splice(old, text) {
  const most = Math.min(old.length, text.length);
  let at = 0, end = 0;
  while (at < most && old[at] === text[at]) at++;
  while (end < most - at && old[old.length - 1 - end] === text[text.length - 1 - end]) end++;
  return { at, from: old.length - end, to: text.length - end };
}

/** Where an offset is after a splice. */
export const shift = (offset, { at, from, to }) => (offset >= from ? offset - from + to : Math.min(offset, at));

/** Where a passage is after a splice. Text added at either end of it stays outside, as in edit.rs. */
export const shiftPassage = (c, { at, from, to }) => ({
  ...c,
  start: c.start >= from ? c.start - from + to : c.start <= at ? c.start : to,
  end: c.end <= at ? c.end : c.end >= from ? c.end - from + to : at,
});

/** Converts an offset in a document with two-character line endings to one in plain text, and back. */
export function toPlain(text, raw) {
  let extra = 0;
  for (let i = text.indexOf('\n'); i >= 0 && i + extra + 1 <= raw; i = text.indexOf('\n', i + 1)) extra++;
  return raw - extra;
}
export function toRaw(text, plain) {
  let extra = 0;
  for (let i = text.indexOf('\n'); i >= 0 && i < plain; i = text.indexOf('\n', i + 1)) extra++;
  return plain + extra;
}

const INLINE = /(`+)(?!`).*?[^`]\1(?!`)|\*\*[^*]+\*\*|!?\[[^\]]*\]\([^)]*\)/g;

/** Splits a line of prose into [class, text] pieces that together are the whole line. */
function prose(line) {
  const parts = [];
  const add = (kind, text) => { if (text) parts.push([kind, text]); };
  let rest = line;
  const lead = /^(\s*)((?:#{1,6}|>|[-*+]|\d+[.)])(?=\s|$)(?:\s\[[ xX]\](?=\s))?)/.exec(line);
  if (lead) {
    add('', lead[1]);
    add('dim', lead[2]);
    rest = line.slice(lead[0].length);
  }
  let done = 0;
  for (const m of rest.matchAll(INLINE)) {
    add('', rest.slice(done, m.index));
    if (m[1]) add('s', m[0]);
    else if (m[0].startsWith('**')) add('b', m[0]);
    else {
      const split = m[0].indexOf('](') + 1;
      add('f', m[0].slice(0, split));
      add('dim', m[0].slice(split));
    }
    done = m.index + m[0].length;
  }
  add('', rest.slice(done));
  return parts;
}

/** How each line of some markdown should look: `kind` for the line, and its pieces. */
export function lines(text) {
  let fence = null;
  return text.split('\n').map((line) => {
    const mark = /^\s{0,3}(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) {
      const ends = mark && mark[0] === fence[0] && mark.length >= fence.length && !line.trim().slice(mark.length);
      if (ends) fence = null;
      return { line, kind: 'code', parts: [[ends ? 'dim' : '', line]] };
    }
    if (mark) {
      fence = mark;
      return { line, kind: 'code', parts: [['dim', line]] };
    }
    return { line, kind: /^#{1,6}\s/.test(line) ? 'head' : '', parts: prose(line) };
  });
}
