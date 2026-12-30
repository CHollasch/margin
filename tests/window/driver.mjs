// Drives the real app through WebView2's debugging port, in its own instance and data folder.
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function until(what, check, limit = 4000) {
  const end = Date.now() + limit;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > end) throw new Error(`Timed out waiting for ${what}`);
    await sleep(20);
  }
}

export class App {
  constructor(exe, port) {
    this.exe = exe;
    this.port = port;
    this.data = mkdtempSync(join(tmpdir(), 'margin-test-'));
    this.env = {
      ...process.env,
      MARGIN_INSTANCE: `test-${port}`,
      MARGIN_DATA: this.data,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    };
  }

  run(...args) {
    return spawn(this.exe, args, { env: this.env, stdio: 'ignore' });
  }

  async targets() {
    try {
      const list = await (await fetch(`http://127.0.0.1:${this.port}/json`)).json();
      return list.filter((t) => t.type === 'page' && t.url.startsWith('https://margin.localhost'));
    } catch { return []; }
  }

  /** Opens a file and connects to the page showing it. */
  async open(file) {
    this.run(file);
    const name = file.split(/[\\/]/).pop();
    const target = await until(`a window for ${name}`, async () => (await this.targets()).find((t) => t.title === name));
    return Page.connect(target.webSocketDebuggerUrl);
  }

  quit() {
    return new Promise((done) => this.run('--quit').on('exit', done));
  }
}

export class Page {
  static async connect(url) {
    const page = new Page();
    page.socket = new WebSocket(url);
    page.waiting = new Map();
    page.next = 1;
    page.errors = [];
    await new Promise((ok, fail) => { page.socket.onopen = ok; page.socket.onerror = fail; });
    page.socket.onmessage = ({ data }) => {
      const m = JSON.parse(data);
      if (m.method === 'Runtime.exceptionThrown') page.errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
      if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') page.errors.push(`${m.params.entry.text} ${m.params.entry.url ?? ''}`);
      page.waiting.get(m.id)?.(m);
      page.waiting.delete(m.id);
    };
    await page.call('Runtime.enable');
    await page.call('Log.enable');
    return page;
  }

  call(method, params = {}) {
    const id = this.next++;
    this.socket.send(JSON.stringify({ id, method, params }));
    return new Promise((ok, fail) => this.waiting.set(id, (m) => (m.error ? fail(new Error(`${method}: ${m.error.message}`)) : ok(m.result))));
  }

  async eval(code) {
    const r = await this.call('Runtime.evaluate', { expression: code, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  }

  /** Screen position of a character in the document's text. */
  point(text, atEnd = false, scroll = true) {
    return this.eval(`(() => {
      const walker = document.createTreeWalker(document.getElementById('article'), NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const n = walker.currentNode, i = n.data.indexOf(${JSON.stringify(text)});
        if (i < 0) continue;
        if (${scroll}) n.parentElement.scrollIntoView({ block: 'center' });
        const r = document.createRange();
        r.setStart(n, i); r.setEnd(n, i + ${text.length});
        const rects = r.getClientRects(), b = ${atEnd} ? rects[rects.length - 1] : rects[0];
        return { x: ${atEnd} ? b.right - 1 : b.left + 1, y: b.top + b.height / 2 };
      }
      throw new Error('not on the page: ' + ${JSON.stringify(text)});
    })()`);
  }

  async mouse(type, p, extra = {}) {
    await this.call('Input.dispatchMouseEvent', { type, ...p, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, ...extra });
  }

  async click(selector) {
    const p = await until(selector, () => this.eval(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e || e.hidden) return null; const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`));
    await this.call('Input.dispatchMouseEvent', { type: 'mouseMoved', ...p });
    await this.mouse('mousePressed', p);
    await this.mouse('mouseReleased', p);
  }

  /** Drags from the start of one piece of text to the end of another, like a person would. */
  async select(from, to = from) {
    await this.point(from);
    await this.still();
    const start = await this.point(from, false, false);
    const end = await this.point(to, true, false);
    await this.mouse('mousePressed', start);
    await this.mouse('mouseMoved', end);
    await this.mouse('mouseReleased', end);
    await sleep(40);
  }

  /** Waits for scrolling and slides to finish, as a person would before aiming. */
  async still() {
    let last;
    await until('the page to settle', async () => {
      const now = await this.eval(`document.getElementById('scroll').scrollTop + ',' + document.getElementById('article').getBoundingClientRect().left`);
      const same = now === last;
      last = now;
      if (!same) await sleep(50);
      return same;
    });
  }

  type(text) { return this.call('Input.insertText', { text }); }

  async key(key, code, ctrl = false, windowsVirtualKeyCode = 0) {
    for (const type of ['rawKeyDown', 'keyUp']) await this.call('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode, modifiers: ctrl ? 2 : 0 });
  }

  async comment(text, from, to) {
    await this.select(from, to);
    await this.click('#pop');
    await until('the comment box', () => this.eval(`document.activeElement.tagName === 'TEXTAREA'`));
    await this.type(text);
    await this.key('Enter', 'Enter', true, 13);
    await until('the comment to save', () => this.eval(`!document.querySelector('.note textarea')`));
  }

  /** Text covered by a comment's highlight. */
  marked(id) {
    return this.eval(`[...document.querySelectorAll('mark[data-c="${id}"]')].map((m) => m.textContent).join('')`);
  }

  async shot(path) {
    const { data } = await this.call('Page.captureScreenshot', { format: 'png' });
    writeFileSync(path, Buffer.from(data, 'base64'));
  }
}
