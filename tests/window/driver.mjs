// Drives the real app, in its own instance and data folder. On Windows this goes through WebView2's
// debugging port, with real mouse and key events. WebKit has no such port, so on other systems the
// app is built with `--features drive` and events are made inside the page (see drive.rs). So it is
// on Windows with `DRIVEN=1`, for CI, where the port doesn't open.
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const windows = process.platform === 'win32', mac = process.platform === 'darwin';
const debuggable = windows && !process.env.DRIVEN;
// A socket's path must be short, and the Mac's own temporary folder is not.
const temp = windows ? tmpdir() : realpathSync('/tmp');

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

function screenshot(path) {
  if (mac) execFileSync('screencapture', ['-x', path]);
  else if (!windows) execFileSync('import', ['-window', 'root', path]);
  else {
    execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
      $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height
      [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save('${path.replaceAll("'", "''")}')`]);
  }
}

export class App {
  constructor(exe, port) {
    this.exe = exe;
    this.port = port;
    this.data = mkdtempSync(join(temp, 'margin-test-'));
    this.env = {
      ...process.env,
      MARGIN_INSTANCE: `test-${port}`,
      MARGIN_DATA: this.data,
      ...(debuggable ? { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` } : { MARGIN_DRIVE: `${port}` }),
    };
  }

  run(...args) {
    return spawn(this.exe, args, { env: this.env, stdio: 'ignore' });
  }

  async targets() {
    if (!debuggable) {
      try { return await (await fetch(`http://127.0.0.1:${this.port}/`)).json(); } catch { return []; }
    }
    try {
      const list = await (await fetch(`http://127.0.0.1:${this.port}/json`)).json();
      return list.filter((t) => t.type === 'page' && t.url.startsWith('https://margin.localhost'));
    } catch { return []; }
  }

  /** Opens a file and connects to the page showing it. */
  async open(file) {
    this.run(file);
    // The very first start on a new computer can take many seconds, while the web engine sets itself up.
    const name = file.split(/[\\/]/).pop();
    const target = await until(`a window for ${name}`, async () => (await this.targets()).find((t) => t.title === name && (debuggable || t.shown)), this.opened ? 6000 : 45000)
      .catch((e) => { if (process.env.SHOTS) screenshot(join(process.env.SHOTS, 'no-window.png')); throw e; });
    this.opened = true;
    return debuggable ? Page.connect(target.webSocketDebuggerUrl) : DrivenPage.connect(`http://127.0.0.1:${this.port}/${target.id}`);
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
    return this.eval(`[...document.querySelectorAll('mark[data-c="${id}"]')].filter((m) => m.offsetParent).map((m) => m.textContent).join('')`);
  }

  /** Null for the window's own width. */
  async width(width) {
    if (width) await this.call('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: false });
    else await this.call('Emulation.clearDeviceMetricsOverride');
  }

  async shot(path) {
    const { data } = await this.call('Page.captureScreenshot', { format: 'png' });
    writeFileSync(path, Buffer.from(data, 'base64'));
  }
}

class DrivenPage extends Page {
  static async connect(url) {
    const page = new DrivenPage();
    page.url = url;
    page.errors = [];
    await page.eval(`(window.testErrors = [], addEventListener('error', (e) => testErrors.push(e.message)), addEventListener('unhandledrejection', (e) => testErrors.push(String(e.reason))), addEventListener('securitypolicyviolation', (e) => testErrors.push(e.violatedDirective + ' ' + e.blockedURI)), 1)`);
    return page;
  }

  async eval(code) {
    const body = `(() => { try { return JSON.stringify({ value: (${code}) ?? null }); } catch (e) { return JSON.stringify({ error: String(e) }); } })()`;
    let result = await (await fetch(this.url, { method: 'POST', body })).text();
    // Some systems encode the text again on the way out.
    while (typeof result === 'string') {
      if (!result) throw new Error(`No answer from the page to: ${code}`);
      result = JSON.parse(result);
    }
    if (result.error) throw new Error(result.error);
    if (!code.includes('testErrors')) this.errors = await this.eval('testErrors');
    return result.value;
  }

  async click(selector) {
    await until(selector, () => this.eval(`(() => {
      const e = document.querySelector(${JSON.stringify(selector)});
      if (!e || e.hidden) return false;
      for (const type of ['mouseover', 'mousedown', 'mouseup']) e.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true }));
      e.click();
      return true;
    })()`));
  }

  async select(from, to = from) {
    await this.eval(`(() => {
      const find = (text) => {
        const walker = document.createTreeWalker(document.getElementById('article'), NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
          const i = walker.currentNode.data.indexOf(text);
          if (i >= 0) return [walker.currentNode, i];
        }
        throw new Error('not on the page: ' + text);
      };
      const [a, i] = find(${JSON.stringify(from)}), [b, j] = find(${JSON.stringify(to)});
      a.parentElement.scrollIntoView({ block: 'center' });
      getSelection().setBaseAndExtent(a, i, b, j + ${to.length});
      document.getElementById('article').dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
    })()`);
    await sleep(60);
  }

  type(text) { return this.eval(`document.execCommand('insertText', false, ${JSON.stringify(text)})`); }

  key(key, code, ctrl = false) {
    return this.eval(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', ${JSON.stringify({ key, code, [mac ? 'metaKey' : 'ctrlKey']: ctrl, bubbles: true, cancelable: true })}))`);
  }

  async width(width) {
    if (width) this.before = await this.eval('innerWidth');
    await fetch(`${this.url}/width`, { method: 'POST', body: String(width ?? this.before) });
  }

  /** The whole screen, because WebKit can't take a picture of its page. */
  async shot(path) {
    await sleep(300);
    screenshot(path);
  }
}
