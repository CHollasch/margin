// Usage: npm run test:window   (after building; set MARGIN_EXE and SHOTS to override)
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { cpSync, existsSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { App, sleep, until } from './driver.mjs';

const app = new App(process.env.MARGIN_EXE ?? 'target/quick/margin.exe', +(process.env.PORT ?? 9333));
const dir = join(app.data, 'docs');
const md = join(dir, 'plan.md'), side = `${md}.comments`;
const shots = process.env.SHOTS;
const shot = (name) => (shots ? page.shot(join(shots, `${name}.png`)) : null);
const file = () => readFileSync(side, 'utf8');
let page;

before(async () => {
  cpSync('tests/window/fixtures', dir, { recursive: true });
  page = await app.open(md);
});
after(() => app.quit());

test('the document is shown, with its picture', async () => {
  assert.equal(await page.eval(`document.querySelector('h1').textContent`), 'Session store rollout');
  await until('the image', () => page.eval(`document.querySelector('article img').naturalWidth === 680`));
  assert.equal(await page.eval(`document.body.classList.contains('has-notes')`), false);
  await shot('1-plain');
});

test('comments cover exactly what was selected', async () => {
  await page.comment('Is that true for the admin tool? I think it reaches into the map directly.', 'no calling code changes');
  await page.comment('Too risky. Do 5%, then 50%, then everyone, with a day between each.', "we'll migrate all users at once");
  await page.comment('Can we keep the old map around for a week, just in case?', 'No');
  assert.equal(await page.marked(2), "we'll migrate all users at once");
  assert.match(file(), /^## c2 · open · line \d+ · "Rollout"\n> we'll migrate all users at once\nToo risky\./m);
  assert.match(file(), /^> No\n/m);
  await shot('2-comments');
});

test('selections across formatting, lines, list items and code', async () => {
  await page.comment('Across bold and a wrapped line.', 'Reads check the ', 'has been quiet');
  assert.match(file(), /> Reads check the \*\*new store first\*\* and fall back[^\n]*fallback\n> has been quiet\n/);
  assert.equal((await page.marked(4)).replace(/\s+/g, ' '), 'Reads check the new store first and fall back to the old map. Writes go to both. Once the fallback has been quiet');
  await page.comment('After an emoji.', 'Emoji before this phrase');
  assert.match(file(), /^> Emoji before this phrase$/m);
  await page.comment('Two list items.', 'Load test', 'Agree who');
  assert.equal((await page.marked(6)).trim(), 'Load test at twice the peak rateAgree who');
  await page.comment('Several lines of code.', 'metrics', 'legacy');
  assert.match(file(), /> metrics::incr\("session\.fallback"\);\n> {13}self\.legacy\n/);
  assert.equal(await page.marked(7), 'metrics::incr("session.fallback");self.legacy', 'without the indentation');
  await shot('3-many');
});

test('notes do not overlap', async () => {
  const boxes = await page.eval(`[...document.querySelectorAll('aside .note')].map((n) => ({ y: parseFloat(n.style.top), h: n.offsetHeight })).sort((a, b) => a.y - b.y)`);
  assert.equal(boxes.length, 7);
  for (let i = 1; i < boxes.length; i++) assert.ok(boxes[i].y >= boxes[i - 1].y + boxes[i - 1].h);
});

test('edit, resolve, delete and undo', async () => {
  const act = (id, label) => page.eval(`[...document.querySelectorAll('.note[data-c="${id}"] button')].find((b) => b.textContent === '${label}').click()`);
  await act(1, 'Edit');
  await page.key('End', 'End', true, 35);
  await page.type(' Check first.');
  await page.key('Enter', 'Enter', true, 13);
  await until('the edit', () => file().includes('directly. Check first.'));
  await act(5, 'Resolve');
  await until('the status', () => file().includes('## c5 · resolved'));
  const before = file();
  await act(4, 'Delete');
  await until('the deletion', () => !file().includes('## c4'));
  await page.click('#toast button');
  await until('the undo', () => file() === before);
});

test('replies and edits made on disk appear, and a draft survives them', async () => {
  await page.select('Rolling back means');
  await page.click('#pop');
  await until('the box', () => page.eval(`document.activeElement.tagName === 'TEXTAREA'`));
  await page.type('Half a thou');

  writeFileSync(side, file().replace(/^## c2 · open/m, '## c2 · resolved').replace(/(Too risky[^\n]*\n)/, '$1Claude: Agreed. The rollout is now in three stages.\n'));
  await until('the reply', () => page.eval(`document.querySelector('.note[data-c="2"] .reply')?.textContent.includes('three stages')`));

  // Save the way many editors do: write another file, then swap it in.
  const next = readFileSync(md, 'utf8').replace('## Approach', 'A new paragraph near the top.\n\n## Approach').replace("we'll migrate all users at once", "we'll migrate in three stages");
  writeFileSync(`${md}.tmp`, next);
  rmSync(md);
  await sleep(300);
  assert.equal(await page.eval(`document.getElementById('missing').hidden`), false);
  renameSync(`${md}.tmp`, md);
  await until('the new text', () => page.eval(`document.getElementById('article').textContent.includes('A new paragraph near the top')`));
  assert.equal(await page.eval(`document.getElementById('missing').hidden`), true);
  assert.equal(await page.eval(`document.activeElement.value`), 'Half a thou');
  assert.equal(await page.marked('draft'), 'Rolling back means');
  assert.equal(await page.marked(2), "we'll migrate in three stages");
  await shot('4-draft');
  await page.type('ght, finished.');
  await page.key('Enter', 'Enter', true, 13);
  await until('the draft to save', () => existsSync(side) && file().includes('> Rolling back means\nHalf a thought, finished.'));
  assert.ok(file().includes('## c2 · resolved') && file().includes('Claude: Agreed.'));
  await page.click('.note[data-c="2"] .text');
  await sleep(400);
  await shot('4b-reply');
});

test('a comment whose passage is deleted is kept and listed', async () => {
  writeFileSync(md, readFileSync(md, 'utf8').replace(' The new store sits behind the existing `SessionStore` trait, so no calling code changes.', ''));
  await until('the lost comment', () => page.eval(`document.querySelector('#lost .quote')?.textContent === 'no calling code changes'`));
  assert.ok(file().includes('> no calling code changes'));
});

test('a failed save keeps the text on screen', async () => {
  const good = file();
  writeFileSync(side, Buffer.from([0xff, 0xfe, 0x00, 0x62]));
  await sleep(300);
  await page.select('Include the dashboard link');
  await page.click('#pop');
  await sleep(100);
  await page.type('Do not lose me');
  await page.key('Enter', 'Enter', true, 13);
  await until('the explanation', () => page.eval(`!document.getElementById('toast').hidden && document.getElementById('toast').textContent.includes('left untouched')`));
  assert.equal(await page.eval(`document.querySelector('.note textarea').value`), 'Do not lose me');
  writeFileSync(side, good);
  await sleep(300);
  await page.eval(`document.querySelector('.note textarea').focus()`);
  await page.key('Escape', 'Escape', false, 27);
  assert.equal(await page.eval(`document.querySelector('.note textarea')`), null);
});

test('themes and a narrow window', async () => {
  const was = await page.eval(`document.documentElement.dataset.theme`);
  await page.eval(`document.getElementById('scroll').scrollTo(0, 500)`);
  await sleep(150);
  await shot('5-scrolled');
  await page.click('#theme');
  await until('the theme', async () => (await page.eval(`document.documentElement.dataset.theme`)) !== was);
  await sleep(250);
  await shot('6-other-theme');
  await page.call('Emulation.setDeviceMetricsOverride', { width: 700, height: 900, deviceScaleFactor: 1, mobile: false });
  await sleep(300);
  assert.ok(await page.eval(`document.querySelectorAll('.slot .note').length > 0`));
  await shot('7-narrow');
  await page.call('Emulation.clearDeviceMetricsOverride');
  await sleep(300);
});

test('links to other markdown files open here, and opening twice reuses the window', async () => {
  await page.eval(`[...document.querySelectorAll('article a')].find((a) => a.textContent === 'storage notes').click()`);
  await until('the second window', async () => (await app.targets()).some((t) => t.title === 'notes.md'));
  await sleep(1200);
  const count = (await app.targets()).length;
  app.run(md);
  await sleep(700);
  assert.equal((await app.targets()).length, count);
});

test('the page reported no errors', () => assert.deepEqual(page.errors, []));
