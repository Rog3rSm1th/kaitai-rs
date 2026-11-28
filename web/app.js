'use strict';
// kaitai-rs Web IDE: a .ksy editor, the parsed structure and a hex view.
// Parsing runs in worker.js (WebAssembly): files are detected and parsed by
// the compiled gallery parsers; an edited spec goes through the interpreter.

const $ = (id) => document.getElementById(id);

// ---------- worker ----------

const worker = new Worker('worker.js');
const pending = new Map();
let nextId = 1;
function call(msg) {
  return new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    worker.postMessage({ ...msg, id });
  });
}
worker.onmessage = ({ data }) => {
  const resolve = pending.get(data.id);
  pending.delete(data.id);
  resolve(JSON.parse(data.json));
};

// ---------- state ----------

const state = {
  file: null, // {name, bytes}
  format: null, // detected gallery format {id, title, path}
  ksy: { path: '', original: null }, // spec in the editor; `original`: gallery text
  tree: null,
  errorAt: null,
  selected: null,
  hover: null,
  rows: new Map(), // node -> row
  parents: new Map(), // node -> parent node
  run: 0, // latest parse request
};

const TEMPLATE = `meta:
  id: my_format
  endian: le
seq:
  - id: magic
    size: 4
  - id: length
    type: u4
  - id: body
    size: length
`;

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

// ---------- theme ----------

function setTheme(t) {
  if (t) document.documentElement.dataset.theme = t;
  else delete document.documentElement.dataset.theme;
  try {
    t ? localStorage.setItem('theme', t) : localStorage.removeItem('theme');
  } catch {}
}
try {
  const t = localStorage.getItem('theme');
  if (t) document.documentElement.dataset.theme = t;
} catch {}
$('theme').addEventListener('click', () => {
  const dark = document.documentElement.dataset.theme
    ? document.documentElement.dataset.theme === 'dark'
    : matchMedia('(prefers-color-scheme: dark)').matches;
  setTheme(dark ? 'light' : 'dark');
});

// ---------- formats ----------

call({ type: 'formats' }).then((formats) => {
  const sel = $('format');
  for (const f of formats.sort((a, b) => a.id.localeCompare(b.id))) {
    const o = el('option', '', f.title ? `${f.id} — ${f.title}` : f.id);
    o.value = f.id;
    sel.appendChild(o);
  }
  setStatus(`${formats.length} formats ready`);
  showEmpty();
});

function setStatus(text, link) {
  const st = $('status');
  st.textContent = text;
  if (link) {
    st.append(' · ');
    const a = el('a', '', link.text);
    a.href = link.href;
    a.target = '_blank';
    a.rel = 'noopener';
    st.append(a);
  }
}

// ---------- files ----------

async function loadFile(name, bytes) {
  state.file = { name, bytes };
  state.cursor = null;
  state.hit = null;
  inspect();
  $('hex-name').textContent = `${name} · ${bytes.length.toLocaleString()} bytes`;
  await call({ type: 'data', data: bytes, name });
  renderHex(true);
  if (state.ksy.original === null && $('ksy').value.trim()) runSpec();
  else detect();
}

/// Parses with the compiled gallery parsers (format from the list, or detected).
async function detect() {
  if (!state.file) return;
  const run = ++state.run;
  setStatus(`Parsing ${state.file.name}…`);
  const t0 = performance.now();
  const r = await call({ type: 'parse', format: $('format').value, instances: $('instances').checked });
  if (run !== state.run) return;
  if (r.crash || r.error) {
    state.format = null;
    showTree(null);
    showFailure(r);
    setStatus(`${state.file.name}: ${r.crash ? 'parser crashed' : 'not recognized'}`);
    return;
  }
  state.format = r.format;
  setStatus(`${r.format.id}${r.format.title ? ' — ' + r.format.title : ''} · ${Math.round(performance.now() - t0)} ms`, {
    text: r.format.path,
    href: 'https://github.com/kaitai-io/kaitai_struct_formats/blob/master/' + r.format.path,
  });
  await loadSpec(r.format.path);
  setSpecStatus('ok', `Parsed with the compiled ${r.format.id} parser. Edit the spec to parse with it instead.`);
  showTree(r.tree, null, null);
}

async function loadSpec(path) {
  const text = await call({ type: 'source', path });
  state.ksy = { path: '/gallery/' + path, original: text };
  setEditor(text);
  $('spec-name').textContent = path;
  setMode('gallery');
}

function setMode(mode) {
  const chip = $('spec-mode');
  chip.textContent = { gallery: 'gallery', live: 'live', custom: 'custom' }[mode];
  chip.className = 'chip' + (mode === 'gallery' ? '' : ' live');
  $('reset').hidden = mode === 'custom' || !state.format;
}

// ---------- spec editor ----------

const ksy = $('ksy');
let editTimer = 0;

function setEditor(text) {
  ksy.value = text;
  highlight(null);
}

ksy.addEventListener('input', () => {
  highlight(null);
  setMode(state.ksy.original === null ? 'custom' : 'live');
  clearTimeout(editTimer);
  editTimer = setTimeout(runSpec, 250);
});
ksy.addEventListener('keydown', (e) => {
  if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
    e.preventDefault();
    document.execCommand('insertText', false, '  ');
  }
});

$('reset').addEventListener('click', () => {
  if (state.ksy.original === null) return;
  setEditor(state.ksy.original);
  setMode('gallery');
  detect();
});
$('new').addEventListener('click', () => {
  state.ksy = { path: '', original: null };
  $('spec-name').textContent = 'new spec';
  setEditor(TEMPLATE);
  setMode('custom');
  runSpec();
});

/// Parses the file with the spec in the editor (interpreter).
async function runSpec() {
  if (!state.file) {
    setSpecStatus('', 'Open a file to parse it with this spec.');
    return;
  }
  if (state.ksy.original !== null && ksy.value === state.ksy.original) {
    setMode('gallery');
    return detect();
  }
  const run = ++state.run;
  const t0 = performance.now();
  const r = await call({ type: 'interpret', ksy: ksy.value, path: state.ksy.path, instances: $('instances').checked });
  if (run !== state.run) return;
  const ms = Math.round(performance.now() - t0);
  if (r.crash) {
    setSpecStatus('err', `The interpreter crashed (${r.crash}).`);
    return;
  }
  if (r.spec_error) {
    highlight(r.line);
    // Bring the line into view.
    const body = $('spec-body');
    const y = (r.line || 1) * 19;
    if (r.line && (y < body.scrollTop + 40 || y > body.scrollTop + body.clientHeight - 40)) body.scrollTop = y - body.clientHeight / 2;
    setSpecStatus('err', (r.line ? `Line ${r.line}: ` : '') + r.spec_error);
    $('tree').classList.add('stale');
    return;
  }
  highlight(null);
  if (r.error) setSpecStatus('err', `Parsing stopped: ${r.error}`, r.warnings);
  else setSpecStatus(r.warnings.length ? 'warn' : 'ok', `Parsed with the spec in ${ms} ms`, r.warnings);
  setStatus(`${state.file.name} · interpreted in ${ms} ms`);
  showTree(r.tree, r.error, r.error_at);
}

function setSpecStatus(kind, text, warnings = []) {
  const s = $('spec-status');
  s.className = kind;
  s.textContent = text;
  if (warnings.length) {
    const d = el('details');
    d.append(el('summary', '', `${warnings.length} warning${warnings.length > 1 ? 's' : ''}`));
    const ul = el('ul');
    for (const w of warnings) ul.append(el('li', '', w));
    d.append(ul);
    s.append(d);
  }
}

function toast(text) {
  const t = $('toast');
  t.textContent = text;
  t.classList.add('show');
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => t.classList.remove('show'), 1800);
}

function download(name, text, type) {
  const a = el('a');
  a.href = URL.createObjectURL(new Blob([text], { type }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

// ---------- save, share, export ----------

const specId = () => /^\s*id:\s*([A-Za-z0-9_]+)/m.exec(ksy.value)?.[1] || 'spec';

$('save').addEventListener('click', () => download(`${specId()}.ksy`, ksy.value, 'text/yaml'));

$('export').addEventListener('click', () => {
  if (state.tree) download(`${state.file?.name || 'tree'}.json`, JSON.stringify(state.tree, null, 1), 'application/json');
});

/// The spec, deflated and base64url-encoded, for `#ksy=` links.
async function packSpec(text) {
  const stream = new Blob([text]).stream().pipeThrough(new CompressionStream('deflate-raw'));
  const bytes = new Uint8Array(await new Response(stream).arrayBuffer());
  let bin = '';
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

async function unpackSpec(packed) {
  const bin = atob(packed.replace(/-/g, '+').replace(/_/g, '/'));
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
  return new Response(stream).text();
}

$('share').addEventListener('click', async () => {
  const url = `${location.origin}${location.pathname}#ksy=${await packSpec(ksy.value)}`;
  history.replaceState(null, '', url);
  try {
    await navigator.clipboard.writeText(url);
    toast('Link copied: it contains the spec, not the file');
  } catch {
    toast('Link in the address bar: it contains the spec, not the file');
  }
});

// YAML highlighting, line by line.
const TOKEN =
  /(#.*$)|("(?:[^"\\]|\\.)*"|'(?:[^']|'')*')|(\b(?:0x[0-9a-fA-F_]+|0b[01_]+|\d[\d_]*(?:\.\d+)?)\b)|(\b(?:true|false|null|u[1248](?:le|be)?|s[1248](?:le|be)?|f[48](?:le|be)?|b\d+|strz?|bytes)\b)/g;
const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');

function highlightLine(line) {
  let html = '';
  let rest = line;
  const key = /^(\s*(?:-\s+)?)([A-Za-z0-9_\-]+)(\s*:)(?=\s|$)/.exec(line);
  if (key) {
    html = esc(key[1]) + `<span class="tk-key">${esc(key[2])}</span>` + esc(key[3]);
    rest = line.slice(key[0].length);
  }
  let last = 0;
  for (const m of rest.matchAll(TOKEN)) {
    html += esc(rest.slice(last, m.index));
    const cls = m[1] ? 'tk-com' : m[2] ? 'tk-str' : m[3] ? 'tk-num' : 'tk-kw';
    html += `<span class="${cls}">${esc(m[0])}</span>`;
    last = m.index + m[0].length;
  }
  return html + esc(rest.slice(last));
}

function highlight(errLine) {
  const lines = ksy.value.split('\n');
  $('hl').innerHTML = lines
    .map((l, i) => {
      const h = highlightLine(l) || ' ';
      return i + 1 === errLine ? `<span class="ln-err">${h}</span>` : h;
    })
    .join('\n') + '\n';
  $('gutter').innerHTML = lines.map((_, i) => (i + 1 === errLine ? `<span class="err">${i + 1}</span>` : i + 1)).join('\n');
}

// ---------- tree ----------

function children(node) {
  if (node.k === 'struct') return node.f.map((f) => ({ name: f.name, kind: f.kind, node: f.node }));
  if (node.k === 'list') return node.v.map((n, i) => ({ name: n.k === 'more' ? '' : `[${i}]`, kind: 'item', node: n }));
  return [];
}

function listLen(node) {
  const last = node.v[node.v.length - 1];
  return last && last.k === 'more' ? node.v.length - 1 + last.v : node.v.length;
}

function summary(node) {
  const out = [];
  const add = (cls, text) => out.push(el('span', cls, text));
  switch (node.k) {
    case 'int': {
      add('val', node.v);
      const n = BigInt(node.v);
      if (n > 9n) add('dim', ` 0x${n.toString(16)}`);
      break;
    }
    case 'float':
    case 'bool':
      add('val', String(node.v));
      break;
    case 'str':
      add('str', JSON.stringify(node.v.length > 160 ? node.v.slice(0, 160) + '…' : node.v));
      break;
    case 'bytes':
      add('val', (node.v.slice(0, 32).match(/../g) || []).join(' ') + (node.len > 16 ? ' …' : ''));
      add('dim', ` ${node.len} B`);
      break;
    case 'enum':
      add(node.v ? 'val' : 'err', node.v ?? 'unknown');
      add('dim', ` = ${node.n}`);
      break;
    case 'struct':
      add('type', node.t);
      break;
    case 'list': {
      const first = node.v[0];
      add('type', `${first && first.k === 'struct' ? first.t : ''}[${listLen(node)}]`);
      break;
    }
    case 'null':
      add('dim', 'null');
      break;
    case 'error':
      add('err', '⚠ ' + node.v);
      break;
    case 'truncated':
      add('dim', '… maximum depth');
      break;
    case 'context':
      add('dim', 'needs _parent/_root values');
      break;
    case 'more':
      add('dim', `… ${node.v} more`);
      break;
  }
  return out;
}

function showEmpty() {
  const t = $('tree');
  t.textContent = '';
  const box = el('div', 'empty');
  box.append(el('strong', '', 'Drop a file anywhere'));
  box.append('It is parsed in your browser with the Kaitai Struct gallery, compiled to WebAssembly by kaitai-rs. Nothing is uploaded.');
  const actions = el('div', 'actions');
  const open = el('button', 'primary', 'Open file…');
  open.onclick = () => $('file').click();
  const sample = el('button', '', 'Try a sample PNG');
  sample.onclick = () => loadFile('sample.png', samplePng());
  actions.append(open, sample);
  box.append(actions);
  t.append(box);
}

function showFailure(r) {
  const t = $('tree');
  t.textContent = '';
  const box = el('div', 'empty');
  box.append(el('strong', '', r.crash ? 'The parser crashed' : r.error));
  if (r.crash) box.append(r.crash);
  else box.append('Pick a format in the list, or write a spec on the left.');
  if (r.tried && r.tried.length) {
    const list = el('div', 'list');
    for (const x of r.tried) {
      const line = el('div');
      line.append(el('span', 'name', x.id), el('span', 'dim', ': ' + x.error));
      list.append(line);
    }
    box.append(el('br'), list);
  }
  t.append(box);
}

function showTree(tree, error, errorAt) {
  state.tree = tree;
  $('export').disabled = !tree;
  state.errorAt = errorAt ?? null;
  state.selected = null;
  state.rows = new Map();
  state.parents = new Map();
  const t = $('tree');
  t.classList.remove('stale');
  t.textContent = '';
  const chip = $('tree-chip');
  chip.hidden = !error;
  if (error) {
    chip.className = 'chip err';
    chip.textContent = 'partial';
    const b = el('div', 'banner', `Parsing stopped${errorAt != null ? ` at 0x${errorAt.toString(16)}` : ''}: ${error}`);
    if (errorAt != null) b.onclick = () => revealByte(errorAt);
    t.append(b);
  }
  $('tree-name').textContent = tree && tree.k === 'struct' ? tree.t : '';
  if (tree) {
    const root = makeRow({ name: '', kind: 'root', node: tree }, 0);
    t.append(root);
    expand(root);
    for (const c of root._kids?.children || []) if (c._node.k === 'struct') expand(c);
  }
  renderHex(false);
  details();
}

function makeRow(entry, depth) {
  const { node } = entry;
  const row = el('div');
  const line = el('div', 'row');
  line.style.paddingLeft = `${6 + depth * 15}px`;
  const kids = children(node);
  const twist = el('span', 'twist', kids.length ? '▸' : '');
  line.append(twist);
  if (entry.name) {
    line.append(el('span', 'name', entry.name));
    if (['instance', 'param', 'processed'].includes(entry.kind)) line.append(el('span', 'kind', entry.kind));
    line.append(el('span', 'dim', ': '));
  }
  line.append(...summary(node));
  row.append(line);
  Object.assign(row, { _node: node, _entry: entry, _depth: depth, _line: line, _twist: twist, _kids: null });
  state.rows.set(node, row);
  twist.onclick = (e) => {
    e.stopPropagation();
    toggle(row);
  };
  line.onclick = () => select(node, false);
  line.ondblclick = () => toggle(row);
  line.onmouseenter = () => setHover(node.s);
  line.onmouseleave = () => setHover(null);
  return row;
}

function toggle(row) {
  row._kids && !row._kids.hidden ? collapse(row) : expand(row);
}

function expand(row) {
  const kids = children(row._node);
  if (!kids.length) return;
  if (!row._kids) {
    row._kids = el('div');
    for (const k of kids) {
      state.parents.set(k.node, row._node);
      row._kids.append(makeRow(k, row._depth + 1));
    }
    row.append(row._kids);
  }
  row._kids.hidden = false;
  row._twist.classList.add('open');
}

function collapse(row) {
  if (row._kids) row._kids.hidden = true;
  row._twist.classList.remove('open');
}

function pathOf(node) {
  const parts = [];
  for (let n = node; state.parents.get(n); n = state.parents.get(n)) {
    const name = state.rows.get(n)._entry.name;
    parts.unshift(name.startsWith('[') ? name : '.' + name);
  }
  return parts.join('').replace(/^\./, '') || (state.tree?.t ?? '(root)');
}

function select(node, scrollTree) {
  if (node.s) {
    state.cursor = node.s[0];
    inspect();
  }
  if (state.selected) state.rows.get(state.selected)?._line.classList.remove('selected');
  state.selected = node;
  const row = state.rows.get(node);
  row?._line.classList.add('selected');
  if (scrollTree && row) row._line.scrollIntoView({ block: 'nearest' });
  if (node.s) scrollHexTo(node.s[0]);
  renderHex(false);
  details();
}

function details() {
  const d = $('details');
  const n = state.selected;
  if (!n) {
    d.textContent = 'Select a field to see its bytes; click a byte to find its field.';
    return;
  }
  d.textContent = '';
  d.append(el('b', '', pathOf(n)));
  if (n.s) {
    const [a, b] = n.s;
    d.append(`  ·  0x${a.toString(16)}–0x${b.toString(16)}  ·  ${(b - a).toLocaleString()} byte${b - a === 1 ? '' : 's'}`);
  } else {
    d.append('  ·  no position in the file (computed, parameter or processed data)');
  }
}

/// Path to the node with the smallest span containing `off`.
function findPath(root, off) {
  let best = [root];
  let bestLen = Infinity;
  const walk = (node, path) => {
    path.push(node);
    if (node.s && node.s[0] <= off && off < node.s[1]) {
      const len = node.s[1] - node.s[0];
      if (len < bestLen || (len === bestLen && path.length > best.length)) {
        best = path.slice();
        bestLen = len;
      }
    }
    for (const k of children(node)) walk(k.node, path);
    path.pop();
  };
  walk(root, []);
  return best;
}

function revealByte(off) {
  if (!state.tree) return;
  const path = findPath(state.tree, off);
  for (const n of path.slice(0, -1)) {
    const row = state.rows.get(n);
    if (row) expand(row);
  }
  select(path[path.length - 1], true);
  scrollHexTo(off);
}

// ---------- hex ----------

const ROW_H = 20;
const PER_ROW = 16;
const hex = $('hex');
const spacer = $('spacer');
const HEX = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, '0'));

function scrollHexTo(off) {
  const top = Math.floor(off / PER_ROW) * ROW_H;
  if (top < hex.scrollTop || top > hex.scrollTop + hex.clientHeight - 3 * ROW_H) {
    hex.scrollTop = Math.max(0, top - hex.clientHeight / 3);
  }
}

function setHover(span) {
  state.hover = span;
  renderHex(false);
}

/// Colored bands: the fields of the selected struct.
function bands() {
  const n = state.selected;
  if (!n || (n.k !== 'struct' && n.k !== 'list')) return [];
  return children(n)
    .map((c) => c.node.s)
    .filter((s) => s && s[1] > s[0]);
}

function renderHex(reset) {
  const bytes = state.file?.bytes;
  if (!bytes) {
    spacer.innerHTML = '<div class="empty">No file yet.</div>';
    spacer.style.height = '';
    $('hexhead').hidden = true;
    return;
  }
  $('hexhead').hidden = false;
  const offW = Math.max(6, bytes.length.toString(16).length);
  let head = ' '.repeat(offW) + '  ';
  for (let j = 0; j < PER_ROW; j++) head += (j === 8 ? '  ' : '') + ' ' + j.toString(16).padStart(2, '0') + ' ';
  $('hexhead').textContent = head.replace(/ $/, '');
  const nrows = Math.ceil(bytes.length / PER_ROW);
  spacer.style.height = `${nrows * ROW_H + 24}px`;
  if (reset) hex.scrollTop = 0;
  const first = Math.max(0, Math.floor(hex.scrollTop / ROW_H) - 4);
  const last = Math.min(nrows, Math.ceil((hex.scrollTop + hex.clientHeight) / ROW_H) + 4);
  const sel = state.selected?.s;
  const hov = state.hover;
  const bs = bands();
  const hit = state.hit;
  const cls = (i) => {
    if (i === state.cursor) return state.errorAt === i ? ' bad cur' : ' cur';
    if (i === state.errorAt) return ' bad';
    if (hit && hit[0] <= i && i < hit[1]) return ' hit';
    if (sel && sel[0] <= i && i < sel[1] && !bs.length) return ' sel';
    if (hov && hov[0] <= i && i < hov[1]) return ' hov';
    for (let k = 0; k < bs.length; k++) if (bs[k][0] <= i && i < bs[k][1]) return ` bd${(k % 6) + 1}`;
    if (sel && sel[0] <= i && i < sel[1]) return ' sel';
    return '';
  };
  const html = [];
  for (let r = first; r < last; r++) {
    const base = r * PER_ROW;
    let h = `<div class="hrow" style="top:${r * ROW_H + 4}px"><span class="off">${base.toString(16).padStart(offW, '0')}</span>`;
    let a = '';
    for (let j = 0; j < PER_ROW; j++) {
      const i = base + j;
      if (j === 8) h += '<span class="gap"></span>';
      if (i >= bytes.length) {
        h += '<span class="b">  </span>';
        continue;
      }
      const c = cls(i);
      const b = bytes[i];
      h += `<span class="b${c}" data-o="${i}">${HEX[b]}</span>`;
      const ch = b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '·';
      a += `<span class="c${c}" data-o="${i}">${ch === '<' ? '&lt;' : ch === '&' ? '&amp;' : ch}</span>`;
    }
    html.push(h + `<span class="asc">${a}</span></div>`);
  }
  spacer.innerHTML = html.join('');
}

hex.addEventListener('scroll', () => renderHex(false));
window.addEventListener('resize', () => renderHex(false));
hex.addEventListener('click', (e) => {
  const o = e.target.dataset?.o;
  if (o === undefined) return;
  state.cursor = Number(o);
  revealByte(state.cursor);
  inspect();
});

// ---------- data inspector ----------

/// The bytes at the cursor read in every common way, little- and big-endian.
function inspect() {
  const box = $('inspector');
  const bytes = state.file?.bytes;
  const at = state.cursor;
  if (!bytes || at == null || at >= bytes.length) {
    box.innerHTML = '<span class="none">Click a byte to see it as integers, floats, time and text.</span>';
    return;
  }
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const left = bytes.length - at;
  const num = (size, f) => (left >= size ? [f(true), f(false)] : ['—', '—']);
  const fmt = (v) => (typeof v === 'number' && !Number.isInteger(v) ? v.toPrecision(9).replace(/\.?0+$/, '') : String(v));
  const time = (s) => {
    const d = new Date(Number(s) * 1000);
    return Number.isNaN(d.getTime()) ? '—' : d.toISOString().replace('.000Z', 'Z');
  };
  const rows = [
    ['u8 / s8', [bytes[at], (bytes[at] << 24) >> 24]],
    ['u16', num(2, (le) => dv.getUint16(at, le))],
    ['s16', num(2, (le) => dv.getInt16(at, le))],
    ['u32', num(4, (le) => dv.getUint32(at, le))],
    ['s32', num(4, (le) => dv.getInt32(at, le))],
    ['u64', num(8, (le) => dv.getBigUint64(at, le))],
    ['s64', num(8, (le) => dv.getBigInt64(at, le))],
    ['f32', num(4, (le) => dv.getFloat32(at, le))],
    ['f64', num(8, (le) => dv.getFloat64(at, le))],
    ['unix time (u32)', num(4, (le) => time(dv.getUint32(at, le)))],
  ];
  const text = new TextDecoder('utf-8', { fatal: false }).decode(bytes.subarray(at, at + 24)).replace(/[\x00-\x1f]/g, '·');
  const bits = bytes[at].toString(2).padStart(8, '0');
  const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;');
  let h = `<table><tr class="head"><th>@ 0x${at.toString(16)} (${at})</th><th>little-endian</th><th>big-endian</th></tr>`;
  for (const [name, [le, be]] of rows) h += `<tr><th>${name}</th><td>${esc(fmt(le))}</td><td>${esc(fmt(be))}</td></tr>`;
  h += `<tr><th>bits</th><td colspan="2">${bits}</td></tr><tr><th>UTF-8</th><td colspan="2">${esc(text)}</td></tr></table>`;
  box.innerHTML = h;
}

// ---------- search ----------

/// Hex bytes when written as spaced pairs (`89 50 4e`, or one pair), else text
/// (`cafe` is text, `ca fe` bytes).
function searchPattern(q) {
  const t = q.trim();
  if (/^[0-9a-fA-F]{2}(\s+[0-9a-fA-F]{2})*$/.test(t)) {
    return Uint8Array.from(t.split(/\s+/), (b) => parseInt(b, 16));
  }
  return new TextEncoder().encode(q);
}

function findNext(backwards) {
  const input = $('search');
  const bytes = state.file?.bytes;
  const q = input.value;
  if (!bytes || !q) return;
  const p = searchPattern(q);
  const n = bytes.length;
  const from = state.hit ? state.hit[0] + (backwards ? -1 : 1) : (state.cursor ?? 0);
  for (let k = 0; k < n; k++) {
    const i = (((backwards ? from - k : from + k) % n) + n) % n;
    if (i + p.length > n) continue;
    let ok = true;
    for (let j = 0; j < p.length && ok; j++) ok = bytes[i + j] === p[j];
    if (ok) {
      state.hit = [i, i + p.length];
      state.cursor = i;
      input.classList.remove('miss');
      scrollHexTo(i);
      renderHex(false);
      inspect();
      return;
    }
  }
  state.hit = null;
  input.classList.add('miss');
  toast('Not found');
  renderHex(false);
}

$('search').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') findNext(e.shiftKey);
});
$('search').addEventListener('input', () => {
  state.hit = null;
  $('search').classList.remove('miss');
});

// ---------- splitters ----------

for (const s of document.querySelectorAll('.split')) {
  s.addEventListener('pointerdown', (e) => {
    const main = document.querySelector('main');
    const panels = [...main.querySelectorAll('.panel')];
    const widths = panels.map((p) => p.getBoundingClientRect().width);
    const i = Number(s.dataset.split) - 1;
    const x0 = e.clientX;
    s.setPointerCapture(e.pointerId);
    s.classList.add('dragging');
    const move = (ev) => {
      const d = ev.clientX - x0;
      const w = widths.slice();
      w[i] = Math.max(180, widths[i] + d);
      w[i + 1] = Math.max(180, widths[i + 1] - (w[i] - widths[i]));
      main.style.setProperty('--c1', w[0] + 'px');
      main.style.setProperty('--c2', w[1] + 'px');
      main.style.setProperty('--c3', w[2] + 'px');
      renderHex(false);
    };
    const up = () => {
      s.classList.remove('dragging');
      s.removeEventListener('pointermove', move);
      s.removeEventListener('pointerup', up);
    };
    s.addEventListener('pointermove', move);
    s.addEventListener('pointerup', up);
  });
}

// ---------- inputs ----------

$('open').addEventListener('click', () => $('file').click());
$('file').addEventListener('change', async (e) => {
  const f = e.target.files[0];
  if (f) loadFile(f.name, new Uint8Array(await f.arrayBuffer()));
});
$('format').addEventListener('change', detect);
$('instances').addEventListener('change', () => (state.ksy.original !== null && ksy.value === state.ksy.original ? detect() : runSpec()));
document.addEventListener('dragover', (e) => {
  e.preventDefault();
  document.body.classList.add('dragging');
});
document.addEventListener('dragleave', (e) => {
  if (!e.relatedTarget) document.body.classList.remove('dragging');
});
document.addEventListener('drop', async (e) => {
  e.preventDefault();
  document.body.classList.remove('dragging');
  const f = e.dataTransfer.files[0];
  if (f) loadFile(f.name, new Uint8Array(await f.arrayBuffer()));
});

// ---------- sample ----------

/// A small valid PNG (16x16 gradient, with a text chunk), built here.
function samplePng() {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes) => {
    let c = 0xffffffff;
    for (const b of bytes) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const u32 = (v) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255];
  const chunk = (type, body) => {
    const t = [...type].map((c) => c.charCodeAt(0));
    return [...u32(body.length), ...t, ...body, ...u32(crc([...t, ...body]))];
  };
  const w = 16;
  const raw = [];
  for (let y = 0; y < w; y++) {
    raw.push(0);
    for (let x = 0; x < w; x++) raw.push(x * 16, y * 16, 200, 255);
  }
  // zlib, one stored block, Adler-32.
  let a = 1;
  let b = 0;
  for (const v of raw) {
    a = (a + v) % 65521;
    b = (b + a) % 65521;
  }
  const n = raw.length;
  const z = [0x78, 0x01, 1, n & 255, n >> 8, ~n & 255, (~n >> 8) & 255, ...raw, ...u32(((b << 16) | a) >>> 0)];
  const text = [...'Software\0kaitai-rs'].map((c) => c.charCodeAt(0));
  return new Uint8Array([
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
    ...chunk('IHDR', [...u32(w), ...u32(w), 8, 6, 0, 0, 0]),
    ...chunk('tEXt', text),
    ...chunk('IDAT', z),
    ...chunk('IEND', []),
  ]);
}

// `?url=<file>` opens a file at startup; `?sample` opens the sample.
const params = new URLSearchParams(location.search);
if (params.has('sample')) loadFile('sample.png', samplePng());
const startUrl = params.get('url');
if (startUrl) {
  fetch(startUrl)
    .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`${r.status} ${r.statusText}`))))
    .then((buf) => loadFile(startUrl.split('/').pop(), new Uint8Array(buf)))
    .catch((e) => setStatus(`Cannot open ${startUrl}: ${e.message}`));
}
highlight(null);
setMode('custom');
renderHex(false);
inspect();

// `#ksy=…`: a shared spec.
if (location.hash.startsWith('#ksy=')) {
  unpackSpec(location.hash.slice(5))
    .then((text) => {
      state.ksy = { path: '', original: null };
      setEditor(text);
      $('spec-name').textContent = 'shared spec';
      setSpecStatus('', 'Shared spec: open a file to parse it.');
    })
    .catch(() => toast('This link does not contain a valid spec'));
}
