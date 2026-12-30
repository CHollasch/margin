import test from 'node:test';
import assert from 'node:assert/strict';
import { placeNotes, splitReplies, when } from '../../ui/layout.js';
import { lines, shift, shiftPassage, splice, toPlain, toRaw } from '../../ui/source.js';
import { codeParts, runToSource, sourceToRun } from '../../ui/document.js';

test('notes never overlap, keep their order, and the active one stays put', () => {
  let seed = 7;
  const random = (n) => (seed = (seed * 16807) % 2147483647) % n;
  for (let round = 0; round < 300; round++) {
    const items = Array.from({ length: 1 + random(9) }, (_, id) => ({ id, y: random(500), h: 20 + random(120) }));
    const active = random(items.length + 1);
    const tops = placeNotes(items, active, 18);
    const order = [...items].sort((a, b) => a.y - b.y);
    for (let i = 1; i < order.length; i++) {
      assert.ok(tops.get(order[i].id) >= tops.get(order[i - 1].id) + order[i - 1].h + 18);
    }
    if (items[active]) assert.equal(tops.get(active), items[active].y);
  }
  assert.equal(placeNotes([], null, 18).size, 0);
});

test('offsets map between runs and source', () => {
  const run = { s: 100, e: 110, atomic: false }, entity = { s: 100, e: 105, atomic: true };
  assert.deepEqual(runToSource(run, 2, 5), { start: 102, end: 105 });
  assert.deepEqual(runToSource(entity, 0, 1), { start: 100, end: 105 });
  assert.deepEqual(sourceToRun(run, 90, 104), { from: 0, to: 4 });
  assert.deepEqual(sourceToRun(run, 103, 200), { from: 3, to: 10 });
  assert.equal(sourceToRun(run, 110, 120), null);
  assert.equal(sourceToRun(run, 90, 100), null);
  assert.deepEqual(sourceToRun(entity, 102, 103), { from: 0, to: Infinity });
});

test('code highlights leave out indentation', () => {
  const line = { fresh: false };
  const cut = (text) => codeParts(text, line).map((p) => text.slice(p.from, p.to));
  assert.deepEqual(cut(' a b;\n    c\n\n\t'), [' a b;', 'c']);
  assert.deepEqual(cut('  '), [], 'still indentation, in the next run');
  assert.deepEqual(cut('d'), ['d']);
  assert.deepEqual(cut(' '), [' '], 'a space between words');
});

test('replies are separated from the comment', () => {
  assert.deepEqual(splitReplies('Too risky.\nReally.\n\nClaude: Staged it.\nSee step 2.\nMe: Thanks'), [
    { who: null, text: 'Too risky.\nReally.' }, { who: 'Claude', text: 'Staged it.\nSee step 2.' }, { who: 'Me', text: 'Thanks' },
  ]);
  assert.deepEqual(splitReplies('Ask Claude: why?'), [{ who: null, text: 'Ask Claude: why?' }]);
});

test('times are short when recent', () => {
  const now = new Date(2026, 11, 29, 12);
  const at = (...d) => when(new Date(...d).toISOString(), now, 'en-GB');
  assert.equal(at(2026, 11, 29, 9, 14), '9:14');
  assert.equal(at(2026, 11, 27, 9, 14), 'Sun 9:14');
  assert.equal(at(2026, 10, 2, 9, 14), '2 Nov');
  assert.equal(at(2025, 10, 2, 9, 14), '2 Nov 2025');
  assert.equal(when('nonsense'), '');
});

test('splices, and what they do to offsets', () => {
  assert.deepEqual(splice('one two three', 'one 2 three'), { at: 4, from: 7, to: 5 });
  assert.deepEqual(splice('aaa', 'aaaa'), { at: 3, from: 3, to: 4 });
  const change = splice('a bcd e', 'a bXXd e');
  assert.equal(shift(6, change), 7);
  assert.deepEqual(shiftPassage({ start: 2, end: 5 }, change), { start: 2, end: 6 });
  assert.deepEqual(shiftPassage({ start: 2, end: 5 }, splice('a bcd e', 'a ,bcd. e')), { start: 2, end: 7 });
  assert.deepEqual(shiftPassage({ start: 2, end: 5 }, splice('a bcd e', 'a bcd! e')), { start: 2, end: 5 }, 'text after it stays outside');
});

test('offsets convert between line endings', () => {
  const raw = 'ab\r\nc\r\n\r\nd', plain = raw.replaceAll('\r\n', '\n');
  for (let i = 0; i <= plain.length; i++) assert.equal(toPlain(plain, toRaw(plain, i)), i);
  assert.equal(toRaw(plain, plain.indexOf('d')), raw.indexOf('d'));
});

test('styled source has exactly the text it was given', () => {
  const text = '# A `b`\n\n- [ ] do **this** [now](x.md)\n10. ten\n> q\n```js\n# not a heading\n```\n**un`closed\n\t*x*\n';
  const all = lines(text);
  assert.equal(all.map((l) => l.parts.map((p) => p[1]).join('')).join('\n'), text);
  assert.deepEqual(all.map((l) => l.kind), ['head', '', '', '', '', 'code', 'code', 'code', '', '', '']);
  assert.deepEqual(all[2].parts.map((p) => p[0]), ['dim', '', 'b', '', 'f', 'dim']);
});
