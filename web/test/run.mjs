// Tests of the Web IDE in real browsers (Node 22, no dependencies):
//
//   web/build.sh && node web/test/run.mjs [chrome|firefox|safari]... [--only <name>] [--shots <dir>]
//       [--root <dir served>] [--base <path of the page in it>]
//
// (Node 20: `node --experimental-websocket web/test/run.mjs`.)
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { browsers } from './browsers.mjs';
import { tests } from './tests.mjs';

const args = process.argv.slice(2);
const option = (name) => {
  const i = args.indexOf(name);
  return i < 0 ? null : args.splice(i, 2)[1];
};
const only = option('--only');
const shots = option('--shots');
const root = option('--root') || dirname(dirname(fileURLToPath(import.meta.url)));
const sub = option('--base') || '';
const types = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.wasm': 'application/wasm',
  '.gz': 'application/gzip',
  '.woff2': 'font/woff2',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.webmanifest': 'application/manifest+json',
};
// `/__offline?on` / `/__offline?off` (from the tests): the server then
// drops every other request, as without a network.
let offline = false;
const server = createServer((req, res) => {
  if (req.url.startsWith('/__offline?')) {
    offline = req.url.endsWith('?on');
    return res.writeHead(204, { 'access-control-allow-origin': '*' }).end();
  }
  if (offline) return req.socket.destroy();
  const path = normalize(decodeURIComponent(req.url.split('?')[0]));
  try {
    const body = readFileSync(join(root, path.endsWith('/') ? `${path}index.html` : path));
    res.writeHead(200, { 'content-type': types[extname(path) || '.html'] || 'application/octet-stream' }).end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/${sub}`;

let failed = 0;
let ran = 0;
for (const name of args.length ? args : ['chrome', 'firefox']) {
  if (!browsers[name]) throw new Error(`unknown browser ${name}`);
  const page = await browsers[name]();
  try {
    // (Safari cannot emulate a dark system.)
    for (const t of tests.filter((t) => (!only || t.name.includes(only)) && (!t.dark || page.dark))) {
      ran++;
      const t0 = Date.now();
      page.errors.length = 0;
      try {
        await page.resize(...(t.size || [1500, 950]));
        await page.dark?.(!!t.dark);
        // A new document each time, even when only the `#…` differs.
        await page.goto('about:blank');
        await page.goto(base + (t.path || ''));
        for (let i = 0; ; i++) {
          const ready = await page.run(
            `return location.href !== 'about:blank' && document.readyState === 'complete' && typeof ready === 'function' && ready()`,
          );
          if (ready) break;
          if (i === 300) throw new Error('the page does not get ready');
          await new Promise((r) => setTimeout(r, 100));
        }
        await t.test(helpers(page), page);
        if (page.errors.length) throw new Error(`errors in the page: ${page.errors.join('; ')}`);
        console.log(`${name}: ok ${t.name} (${Date.now() - t0} ms)`);
      } catch (e) {
        failed++;
        console.log(`${name}: FAILED ${t.name}\n${e.message.replace(/^/gm, '    ')}`);
      }
      // Tests share the browser's profile: what one keeps must not open the next one.
      // (A spec typed less than 300 ms ago would be saved when the page goes.)
      await page.run(`if (typeof draft === 'object') draft.clear(); localStorage.clear()`).catch(() => {});
      if (shots) await page.screenshot(join(shots, `${name}-${t.name.replace(/\W+/g, '-')}.png`)).catch(() => {});
    }
  } finally {
    await page.close();
  }
}
server.close();
console.log(`${ran - failed} passed, ${failed} failed`);
process.exit(failed || !ran ? 1 : 0);

function helpers(page) {
  const show = (v) => JSON.stringify(v);
  return {
    run: page.run,
    /// The value of `code` in the page is `expected`, right away or soon.
    async eq(code, expected) {
      let got;
      for (let i = 0; i < 60; i++) {
        got = await page.run(`return (${code})`);
        if (show(got) === show(expected)) return;
        await new Promise((r) => setTimeout(r, 100));
      }
      throw new Error(`${code}\n  is       ${show(got)}\n  expected ${show(expected)}`);
    },
  };
}
