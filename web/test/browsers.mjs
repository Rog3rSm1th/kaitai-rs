// Drives a browser without dependencies: Chrome (DevTools protocol), Firefox
// (WebDriver BiDi), Safari (safaridriver). Each gives {run, resize, errors,
// screenshot, close}; `run(code)` evaluates the body of an async function in
// the page and gives its JSON-able result.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function retry(f, what) {
  for (let i = 0; ; i++) {
    try {
      return await f();
    } catch (e) {
      if (i === 150) throw new Error(`${what}: ${e.message}`);
      await sleep(200);
    }
  }
}

function program(env, names) {
  const dirs = (process.env.PATH || '').split(':');
  const found = process.env[env] || names.flatMap((n) => dirs.map((d) => join(d, n))).find((p) => existsSync(p));
  if (!found) throw new Error(`no ${names[0]} in the PATH (set ${env})`);
  return found;
}

/// Starts a browser; `onError(text)`, if given, gets what it writes on stderr.
function start(cmd, args, profile, onError) {
  const child = spawn(cmd, args, { stdio: ['ignore', 'ignore', onError ? 'pipe' : 'ignore'] });
  child.on('error', () => {});
  child.stderr?.setEncoding('utf8').on('data', onError);
  return async (kill = true) => {
    if (kill) child.kill();
    if (child.exitCode === null) await Promise.race([new Promise((r) => child.on('exit', r)), sleep(5000)]);
    if (child.exitCode === null) child.kill('SIGKILL');
    // Helper processes may still write in it: not worth failing for.
    try {
      if (profile) rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    } catch {}
  };
}

/// A JSON message socket: `send` resolves with the answer to its message.
async function socket(url, onEvent) {
  const ws = new WebSocket(url);
  await new Promise((ok, ko) => {
    ws.onopen = ok;
    ws.onerror = () => ko(new Error('connection refused'));
  });
  const waiting = new Map();
  let id = 0;
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id === undefined || m.id === null) return onEvent(m);
    const [ok, ko] = waiting.get(m.id);
    waiting.delete(m.id);
    m.error ? ko(new Error(m.error.message || `${m.error}: ${m.message}`)) : ok(m.result);
  };
  const send = (method, params = {}) =>
    new Promise((ok, ko) => {
      waiting.set(++id, [ok, ko]);
      ws.send(JSON.stringify({ id, method, params }));
    });
  return { send, close: () => ws.close() };
}

/// Results travel as JSON strings: `{v}` or `{e}`.
const wrap = (code) =>
  `(async () => { try { return JSON.stringify({ v: await (async () => { ${code} })() }); } catch (e) { return JSON.stringify({ e: String(e) + '\\n' + (e.stack || '') }); } })()`;
function unwrap(json) {
  const r = JSON.parse(json);
  if (r.e) throw new Error(r.e);
  return r.v;
}

async function chrome(url) {
  const profile = mkdtempSync(join(tmpdir(), 'kaitai-chrome-'));
  const port = 20000 + Math.floor(Math.random() * 20000);
  const args = ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, '--no-first-run', '--window-size=1500,950', '--disable-dev-shm-usage'];
  // Containers and CI runners often have no user namespaces for the sandbox.
  if (process.env.CI) args.push('--no-sandbox');
  const stop = start(program('CHROME', ['google-chrome', 'chromium', 'chromium-browser', 'chrome']), [...args, 'about:blank'], profile);
  const errors = [];
  const tab = await retry(async () => {
    const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    return tabs.find((t) => t.type === 'page') || Promise.reject(new Error('no page'));
  }, 'Chrome');
  const s = await socket(tab.webSocketDebuggerUrl, (m) => {
    if (m.method === 'Runtime.exceptionThrown') {
      const d = m.params.exceptionDetails;
      errors.push(d.exception?.description || d.text);
    }
  });
  await s.send('Runtime.enable');
  await s.send('Page.enable');
  return {
    errors,
    goto: (u) => s.send('Page.navigate', { url: u }),
    run: async (code) => {
      const r = await s.send('Runtime.evaluate', { expression: wrap(code), awaitPromise: true, returnByValue: true });
      return unwrap(r.result.value ?? JSON.stringify({ e: JSON.stringify(r) }));
    },
    resize: (width, height) => s.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 600 }),
    dark: (on) => s.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: on ? 'dark' : 'light' }] }),
    screenshot: async (path) => writeFileSync(path, (await s.send('Page.captureScreenshot')).data, 'base64'),
    close: async () => {
      // Lets it end its helper processes.
      await Promise.race([s.send('Browser.close').catch(() => {}), sleep(2000)]);
      s.close();
      await stop(false);
    },
  };
}

async function firefox() {
  const profile = mkdtempSync(join(tmpdir(), 'kaitai-firefox-'));
  // Port 0: Firefox takes a free one, and says which (a port drawn at random
  // may be taken).
  let said = '';
  let saidPort;
  const portSaid = new Promise((resolve) => (saidPort = resolve));
  const stop = start(
    program('FIREFOX', ['firefox']),
    ['--headless', '--no-remote', '--profile', profile, '--remote-debugging-port', '0', '--width=1500', '--height=950', 'about:blank'],
    profile,
    (text) => {
      said = (said + text).slice(-4096);
      const m = /WebDriver BiDi listening on ws:\/\/[^:]+:(\d+)/.exec(said);
      if (m) saidPort(m[1]);
    },
  );
  const port = await Promise.race([portSaid, sleep(90000)]);
  if (!port) {
    await stop();
    throw new Error(`Firefox did not start: ${said.trim().split('\n').slice(-5).join(' / ')}`);
  }
  const errors = [];
  const s = await retry(
    () =>
      socket(`ws://127.0.0.1:${port}/session`, (m) => {
        if (m.method === 'log.entryAdded' && m.params.type === 'javascript' && m.params.level === 'error') errors.push(m.params.text);
      }),
    'Firefox',
  );
  await s.send('session.new', { capabilities: {} });
  await s.send('session.subscribe', { events: ['log.entryAdded'] });
  const { contexts } = await s.send('browsingContext.getTree');
  const context = contexts[0].context;
  return {
    errors,
    goto: (url) => s.send('browsingContext.navigate', { context, url, wait: 'complete' }),
    run: async (code) => {
      const r = await s.send('script.evaluate', { expression: wrap(code), target: { context }, awaitPromise: true });
      if (r.type !== 'success') throw new Error(r.exceptionDetails.text);
      return unwrap(r.result.value);
    },
    resize: (width, height) => s.send('browsingContext.setViewport', { context, viewport: { width, height } }),
    screenshot: async (path) => writeFileSync(path, (await s.send('browsingContext.captureScreenshot', { context })).data, 'base64'),
    close: async () => {
      await s.send('browser.close').catch(() => {});
      s.close();
      await stop();
    },
  };
}

async function safari() {
  const port = 20000 + Math.floor(Math.random() * 20000);
  const stop = start(program('SAFARIDRIVER', ['safaridriver']), ['-p', String(port)]);
  const call = async (method, path, body) => {
    const r = await fetch(`http://127.0.0.1:${port}${path}`, { method, body: body && JSON.stringify(body) });
    const { value } = await r.json();
    if (value?.error) throw new Error(`${value.error}: ${value.message}`);
    return value;
  };
  const { sessionId } = await retry(() => call('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'safari' } } }), 'Safari');
  const at = `/session/${sessionId}`;
  return {
    errors: [], // not available
    goto: (url) => call('POST', `${at}/url`, { url }),
    run: async (code) => unwrap(await call('POST', `${at}/execute/async`, { script: `${wrap(code)}.then(arguments[0])`, args: [] })),
    resize: (width, height) => call('POST', `${at}/window/rect`, { width, height }),
    screenshot: async (path) => writeFileSync(path, await call('GET', `${at}/screenshot`), 'base64'),
    close: async () => {
      await call('DELETE', at).catch(() => {});
      await stop();
    },
  };
}

export const browsers = { chrome, firefox, safari };
