// What the Web IDE must do. Each test starts on a fresh page, loaded and idle.
const bytes = (b) => `Uint8Array.from(atob('${Buffer.from(b).toString('base64')}'), (c) => c.charCodeAt(0))`;
const setSpec = (text) => `ksy.value = ${JSON.stringify(text)}; ksy.dispatchEvent(new Event('input'));`;
const type = (id, value) => `$('${id}').value = ${JSON.stringify(value)}; $('${id}').dispatchEvent(new Event('input'));`;
const keys = (list) => list.map((k) => `hex.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true }));`).join('');
const setValue = (v) => `const f = document.querySelector('#details form'); f.querySelector('input').value = ${JSON.stringify(v)}; f.requestSubmit();`;
const at = (off) => `findPath(state.tree, ${off}).at(-1)`;
const PARTIAL = 'meta: {id: partial, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n  - {id: kind, type: str, size: 4, encoding: ASCII}\n';

export const tests = [
  {
    name: 'opens on the sample',
    async test({ eq }) {
      await eq(`state.file.name`, 'sample.png');
      await eq(`state.format.id`, 'png');
      await eq(`pathOf(state.selected)`, 'ihdr');
      await eq(`state.found.map((f) => [f.id, f.offset, f.len])`, [['gif', 1171, 43]]);
      await eq(`$('ov-cov').textContent.startsWith('93.7% described')`, true);
      await eq(`$('tabs').hidden`, true);
    },
  },
  {
    name: 'a shared spec or a url replace the sample',
    path: '#ksy=' + Buffer.from((await import('node:zlib')).deflateRawSync('meta: {id: shared}')).toString('base64url'),
    async test({ eq }) {
      await eq(`ksy.value`, 'meta: {id: shared}');
      await eq(`state.file`, null);
    },
  },
  {
    name: 'opens the file of the url',
    path: '?url=worker.js',
    async test({ eq }) {
      await eq(`state.file.name`, 'worker.js');
    },
  },
  {
    name: 'tree and hex are linked',
    async test({ run, eq }) {
      await run(`revealByte(0x10)`);
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`document.querySelectorAll('.b.sel, .b.cur').length`, 4);
      await run(`hex.querySelector('.b[data-o="20"]').click()`);
      await eq(`pathOf(state.selected)`, 'ihdr.height');
      await eq(`/u32<\\/th><td>268435456<\\/td><td>16</.test($('inspector').innerHTML)`, true);
    },
  },
  {
    name: 'live spec, errors, reset',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`state.tree.t`, 'partial');
      await eq(`$('spec-mode').textContent`, 'live');
      await run(setSpec('meta: {id: t}\nseq:\n  - {id: n, type: nope}\n'));
      await eq(`$('spec-status').className`, 'err');
      await eq(`$('tree').classList.contains('stale')`, true);
      await run(`$('reset').click()`);
      await eq(`state.tree.t`, 'png');
      await eq(`$('spec-mode').textContent`, 'gallery');
    },
  },
  {
    name: 'coverage and gaps',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`gaps`, [[16, 1214]]);
      await run(`$('ov-next').click()`);
      await eq(`state.cursor`, 16);
      await eq(`$('details').textContent.startsWith('undescribed')`, true);
      await run(`revealByte(0)`);
      await eq(`document.querySelectorAll('.gapb').length`, 0);
    },
  },
  {
    name: 'edits a value, undoes it',
    async test({ run, eq }) {
      await run(`revealByte(0x10); ${setValue('300')}`);
      await eq(`${at(0x10)}.v`, '300');
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`[...state.file.bytes.slice(0x10, 0x14)]`, [0, 0, 1, 44]);
      await eq(`$('save-file').hidden`, false);
      await run(`revealByte(0x10); ${setValue('-1')}`);
      await eq(`$('toast').textContent`, 'u4be holds 0 to 4294967295');
      await run(`$('undo').click()`);
      await eq(`${at(0x10)}.v`, '16');
      await eq(`[$('undo').hidden, $('save-file').hidden]`, [true, true]);
    },
  },
  {
    name: 'edits text within its encoding',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`[...document.querySelectorAll('.row .ty')].map((e) => e.textContent)`, ['u4be', 'str ASCII']);
      await run(`revealByte(12); ${setValue('IHé')}`);
      await eq(`$('toast').textContent`, '"é" cannot be encoded');
      await run(`revealByte(12); ${setValue('TOOLONG')}`);
      await eq(`$('toast').textContent`, 'the new text must take 4 bytes, as before (7)');
      await run(`revealByte(12); ${setValue('IHDX')}`);
      await eq(`${at(12)}.v`, 'IHDX');
    },
  },
  {
    name: 'types bytes in the hex view',
    async test({ run, eq }) {
      await run(`state.cursor = 0; ${keys(['f', 'f', 'A', 'b', 'ArrowRight', '1'])}`);
      await eq(`[[...state.file.bytes.slice(0, 4)], state.nibble, state.cursor]`, [[255, 171, 78, 71], 1, 3]);
    },
  },
  {
    name: 'embedded files: list, open, back, edits',
    async test({ run, eq }) {
      await run(`document.querySelector('#found .item button').click()`);
      await eq(`[state.file.name, state.format?.id]`, ['sample.png@0x493.gif', 'gif']);
      await run(`$('back').click()`);
      await eq(`[state.file.name, state.format?.id, $('back').hidden]`, ['sample.png', 'png', true]);
      await eq(`state.found.length`, 1);
      // Breaking the signature: not a GIF any more.
      await run(`applyEdit(1171, Uint8Array.of(0))`);
      await eq(`state.found.length`, 0);
      await run(`undo()`);
      await eq(`state.found.length`, 1);
    },
  },
  {
    name: 'inflates embedded streams',
    async test({ run, eq }) {
      const { deflateSync, gzipSync } = await import('node:zlib');
      const text = 'embedded text, embedded text. '.repeat(50);
      const data = Buffer.concat([Buffer.alloc(40, 1), deflateSync(text), Buffer.alloc(9, 1), gzipSync(text)]);
      await run(`await loadFile('blob.bin', ${bytes(data)})`);
      await eq(`state.found.map((f) => [f.id, f.inflated])`, [['zlib', 1500], ['gzip', 1500]]);
      for (const i of [0, 1]) {
        await run(`document.querySelectorAll('#found .item button')[${i}].click()`);
        await eq(`new TextDecoder().decode(state.file.bytes)`, text);
        await run(`$('back').click()`);
        await eq(`state.found.length`, 2);
      }
    },
  },
  {
    name: 'search',
    async test({ run, eq }) {
      await run(`${type('search', 'IHDR')} $('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))`);
      await eq(`state.hit`, [12, 16]);
      await run(type('search', '49 44 41 54'));
      await run(`$('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))`);
      await eq(`state.hit !== null && [...state.file.bytes.slice(...state.hit)]`, [0x49, 0x44, 0x41, 0x54]);
    },
  },
  {
    name: 'generated Rust',
    async test({ run, eq }) {
      await run(`$('rust-on').click()`);
      await eq(`rust.code.includes('pub struct Png<')`, true);
      await run(setSpec('meta: {id: t}\nseq:\n  - {id: n, type: nope}\n'));
      await eq(`$('rust-error').textContent`, 't: seq[0] `n`: type `nope` not found');
      await eq(`$('rust-copy').disabled`, true);
      await run(setSpec(PARTIAL));
      await eq(`[rust.code.includes('pub len: u32'), $('rust-copy').disabled]`, [true, false]);
      await run(`$('rust-on').click()`);
      await eq(`[$('tabs').hidden, $('spec-body').hidden]`, [true, false]);
    },
  },
  {
    name: 'sharing round trip',
    async test({ run }) {
      const text = await run(`return unpackSpec(await packSpec('meta: {id: été}'))`);
      if (text !== 'meta: {id: été}') throw new Error(text);
    },
  },
  {
    name: 'both themes are readable',
    async test({ run }) {
      for (const theme of ['light', 'dark']) {
        const bad = await run(`document.documentElement.dataset.theme = '${theme}'; return (${contrast})()`);
        if (bad.length) throw new Error(`${theme}: ${bad.join(', ')}`);
      }
    },
  },
  ...[
    [390, 844],
    [320, 640],
    [820, 1180],
  ].map(([w, h]) => ({
    name: `fits a ${w}x${h} screen`,
    size: [w, h],
    async test({ run, eq }) {
      await eq(`state.found.length`, 1);
      const r = await run(`return (${layout})()`);
      if (r.length) throw new Error(r.join('\n'));
    },
  })),
];

/// Pairs of theme colors under WCAG AA (4.5:1) for text.
function contrast() {
  const css = getComputedStyle(document.documentElement);
  const lum = (v) => {
    const c = css.getPropertyValue(v).trim().match(/\w\w/g).map((h) => parseInt(h, 16) / 255);
    const [r, g, b] = c.map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const ratio = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
  const pairs = ['text', 'muted', 'name', 'type', 'value', 'string', 'number', 'comment', 'error', 'warn', 'ok', 'accent'].map((c) => [c, 'panel']);
  pairs.push(['text', 'bg'], ['muted', 'panel-2'], ['accent-text', 'accent-soft'], ['on-accent', 'accent'], ['error', 'error-soft']);
  for (let k = 1; k <= 6; k++) pairs.push(['text', `band-${k}`]);
  return pairs.filter(([a, b]) => ratio(`--${a}`, `--${b}`) < 4.5).map(([a, b]) => `${a} on ${b}: ${ratio(`--${a}`, `--${b}`).toFixed(1)}`);
}

/// What does not fit the screen, or cannot be used there.
function layout() {
  const out = [];
  const w = document.documentElement.clientWidth;
  if (document.documentElement.scrollWidth > w) out.push(`the page scrolls sideways: ${document.documentElement.scrollWidth} > ${w}`);
  for (const e of document.querySelectorAll('header *, .panel > h2, .panel > h2 > *, #overview, .ov-info > *, footer, #star')) {
    const r = e.getBoundingClientRect();
    if (r.width && !e.closest('#status') && (r.right > w + 1 || r.left < -1)) out.push(`${e.id || e.className || e.tagName} is outside the screen: ${Math.round(r.left)}..${Math.round(r.right)} of ${w}`);
  }
  for (const id of ['spec-body', 'tree', 'hex']) {
    const r = document.getElementById(id).getBoundingClientRect();
    if (r.height < 120) out.push(`#${id} is ${Math.round(r.height)} px high`);
  }
  return out;
}
