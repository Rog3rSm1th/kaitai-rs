'use strict';
// kaitai-rs viewer: tree of a parsed file (from worker.js) and a hex view.

const $ = (id) => document.getElementById(id);
const worker = new Worker('worker.js');
const pending = new Map();
let nextId = 1;

function call(msg, transfer) {
  return new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    worker.postMessage({ ...msg, id }, transfer || []);
  });
}
worker.onmessage = ({ data }) => {
  const resolve = pending.get(data.id);
  pending.delete(data.id);
  resolve(JSON.parse(data.json));
};

const state = {
  file: null, // { name, bytes }
  tree: null,
  selected: null, // node
  hover: null, // [start, end]
  rows: new Map(), // node -> row element
  parents: new Map(), // node -> parent node
};

// ---------- formats ----------

call({ type: 'formats' }).then((formats) => {
  const sel = $('format');
  for (const f of formats.sort((a, b) => a.id.localeCompare(b.id))) {
    const o = document.createElement('option');
    o.value = f.id;
    o.textContent = f.title ? `${f.id} — ${f.title}` : f.id;
    sel.appendChild(o);
  }
  $('status').textContent = `${formats.length} formats ready.`;
});

// ---------- loading a file ----------

async function loadFile(file) {
  state.file = { name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) };
  parse();
}

async function parse() {
  if (!state.file) return;
  $('status').textContent = `Parsing ${state.file.name}…`;
  const t0 = performance.now();
  const r = await call({
    type: 'parse',
    data: state.file.bytes,
    name: state.file.name,
    format: $('format').value,
    instances: $('instances').checked,
  });
  const ms = Math.round(performance.now() - t0);
  state.selected = null;
  state.hover = null;
  state.rows = new Map();
  state.parents = new Map();
  const tree = $('tree');
  tree.textContent = '';
  if (r.error) {
    state.tree = null;
    $('status').textContent = `${state.file.name}: ${r.error}`;
    const box = el('div', 'empty-error');
    box.id = 'empty';
    box.appendChild(el('strong', 'err', r.error));
    for (const t of r.tried) {
      const line = el('div');
      line.append(el('span', 'name', t.id), el('span', 'dim', ': ' + t.error));
      box.appendChild(line);
    }
    if (!r.tried.length) box.appendChild(el('div', '', 'Pick a format in the list to force one.'));
    tree.appendChild(box);
  } else {
    state.tree = r.tree;
    const st = $('status');
    st.textContent = `${state.file.name} (${state.file.bytes.length.toLocaleString()} bytes): ${r.format.id}`
      + (r.format.title ? ` — ${r.format.title}` : '') + ' · ';
    const a = el('a', '', r.format.path);
    a.href = 'https://github.com/kaitai-io/kaitai_struct_formats/blob/master/' + r.format.path;
    a.target = '_blank';
    a.rel = 'noopener';
    st.append(a, ` · ${ms} ms`);
    const root = makeRow({ name: r.format.id, kind: 'root', node: r.tree }, 0);
    tree.appendChild(root);
    expand(root);
    for (const child of root._children.children) if (child._node.k === 'struct') expand(child);
  }
  renderHex(true);
  details();
}

// ---------- tree ----------

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function children(node) {
  if (node.k === 'struct') return node.f.map((f) => ({ name: f.name, kind: f.kind, node: f.node }));
  if (node.k === 'list') return node.v.map((n, i) => ({ name: n.k === 'more' ? '' : `[${i}]`, kind: 'item', node: n }));
  return [];
}

function listLen(node) {
  const last = node.v[node.v.length - 1];
  return last && last.k === 'more' ? node.v.length - 1 + last.v : node.v.length;
}

function hexOf(s) {
  return s.match(/../g)?.join(' ') ?? '';
}

function summary(node) {
  const out = [];
  const add = (cls, text) => out.push(el('span', cls, text));
  switch (node.k) {
    case 'int': {
      add('val', node.v);
      const n = BigInt(node.v);
      if (n > 9n) add('dim', ` (0x${n.toString(16)})`);
      break;
    }
    case 'float': add('val', node.v); break;
    case 'bool': add('val', String(node.v)); break;
    case 'str': add('val', JSON.stringify(node.v.length > 200 ? node.v.slice(0, 200) + '…' : node.v)); break;
    case 'bytes': {
      const shown = node.v.slice(0, 32);
      add('val', hexOf(shown) + (node.len > 16 ? ' …' : ''));
      add('dim', ` (${node.len} byte${node.len === 1 ? '' : 's'})`);
      break;
    }
    case 'enum':
      add(node.v ? 'val' : 'err', node.v ?? 'unknown');
      add('dim', ` (${node.n})`);
      break;
    case 'struct': add('type', node.t); break;
    case 'list': {
      const first = node.v[0];
      add('type', `[${listLen(node)}${first && first.k === 'struct' ? ' × ' + first.t : ''}]`);
      break;
    }
    case 'null': add('dim', 'null'); break;
    case 'error': add('err', 'error: ' + node.v); break;
    case 'truncated': add('dim', '… (maximum depth)'); break;
    case 'context': add('dim', 'needs values from _root/_parent: not evaluated'); break;
    case 'more': add('dim', `… ${node.v} more`); break;
  }
  return out;
}

function makeRow(entry, depth) {
  const { node } = entry;
  const row = el('div');
  const line = el('div', 'row');
  line.style.paddingLeft = `${8 + depth * 16}px`;
  const kids = children(node);
  const toggle = el('span', 'toggle', kids.length ? '▸' : '');
  line.appendChild(toggle);
  if (entry.name) {
    line.appendChild(el('span', 'name', entry.name));
    if (entry.kind === 'instance' || entry.kind === 'param' || entry.kind === 'processed') {
      line.appendChild(el('span', 'kind', ` ${entry.kind}`));
    }
    line.appendChild(el('span', 'dim', ': '));
  }
  line.append(...summary(node));
  row.appendChild(line);
  row._node = node;
  row._entry = entry;
  row._depth = depth;
  row._line = line;
  row._toggle = toggle;
  row._children = null;
  state.rows.set(node, row);
  toggle.addEventListener('click', (e) => {
    e.stopPropagation();
    row._children && !row._children.hidden ? collapse(row) : expand(row);
  });
  line.addEventListener('click', () => select(node, false));
  line.addEventListener('dblclick', () => (row._children && !row._children.hidden ? collapse(row) : expand(row)));
  line.addEventListener('mouseenter', () => setHover(node.s));
  line.addEventListener('mouseleave', () => setHover(null));
  return row;
}

function expand(row) {
  const kids = children(row._node);
  if (!kids.length) return;
  if (!row._children) {
    row._children = el('div');
    for (const k of kids) {
      state.parents.set(k.node, row._node);
      row._children.appendChild(makeRow(k, row._depth + 1));
    }
    row.appendChild(row._children);
  }
  row._children.hidden = false;
  row._toggle.textContent = '▾';
}

function collapse(row) {
  if (row._children) row._children.hidden = true;
  row._toggle.textContent = '▸';
}

function pathOf(node) {
  const parts = [];
  for (let n = node; n; n = state.parents.get(n)) {
    const row = state.rows.get(n);
    const name = row?._entry.name;
    if (!state.parents.get(n)) break;
    parts.unshift(name.startsWith('[') ? name : '.' + name);
  }
  return parts.join('').replace(/^\./, '') || '(root)';
}

function select(node, scrollTree) {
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
    d.textContent = 'Select a field to see where it is in the file; click a byte to find its field.';
    return;
  }
  d.textContent = '';
  d.append(el('b', '', pathOf(n)));
  if (n.s) {
    const [a, b] = n.s;
    d.append(`  ·  0x${a.toString(16)}–0x${b.toString(16)}  (${(b - a).toLocaleString()} byte${b - a === 1 ? '' : 's'}, offset ${a.toLocaleString()})`);
  } else {
    d.append('  ·  no position in the file (computed value, parameter or processed data)');
  }
  if (n.k === 'str' && n.v.length > 200) d.append(`  ·  ${n.v.length.toLocaleString()} characters`);
}

// Path to the node with the smallest span containing `off` (deepest on
// ties). The whole tree is searched: instances can point anywhere.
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
  for (let i = 0; i < path.length - 1; i++) {
    const row = state.rows.get(path[i]);
    if (row) expand(row);
  }
  select(path[path.length - 1], true);
}

// ---------- hex view ----------

const ROW_H = 20;
const PER_ROW = 16;
const hex = $('hex');
const spacer = hex.querySelector('.spacer');
const HEXCH = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, '0'));

function scrollHexTo(off) {
  const row = Math.floor(off / PER_ROW);
  const top = row * ROW_H;
  if (top < hex.scrollTop || top > hex.scrollTop + hex.clientHeight - 2 * ROW_H) {
    hex.scrollTop = Math.max(0, top - hex.clientHeight / 3);
  }
}

function setHover(span) {
  state.hover = span;
  renderHex(false);
}

function inSpan(span, i) {
  return span && span[0] <= i && i < span[1];
}

function renderHex(reset) {
  const bytes = state.file?.bytes;
  if (!bytes) return;
  const nrows = Math.ceil(bytes.length / PER_ROW);
  spacer.style.height = `${nrows * ROW_H + 16}px`;
  if (reset) hex.scrollTop = 0;
  const first = Math.max(0, Math.floor(hex.scrollTop / ROW_H) - 4);
  const last = Math.min(nrows, Math.ceil((hex.scrollTop + hex.clientHeight) / ROW_H) + 4);
  const sel = state.selected?.s;
  const hov = state.hover;
  const offW = Math.max(8, bytes.length.toString(16).length);
  const html = [];
  for (let r = first; r < last; r++) {
    const base = r * PER_ROW;
    let h = `<div class="hrow" style="top:${r * ROW_H + 8}px"><span class="off">${base.toString(16).padStart(offW, '0')}</span>`;
    let a = '';
    for (let j = 0; j < PER_ROW; j++) {
      const i = base + j;
      if (j === 8) h += '<span class="gap"></span>';
      if (i >= bytes.length) {
        h += '<span class="b">  </span>';
        continue;
      }
      const cls = inSpan(sel, i) ? ' sel' : inSpan(hov, i) ? ' hov' : '';
      const b = bytes[i];
      h += `<span class="b${cls}" data-o="${i}">${HEXCH[b]}</span>`;
      const c = b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.';
      a += `<span class="c${cls}" data-o="${i}">${c === '<' ? '&lt;' : c === '&' ? '&amp;' : c}</span>`;
    }
    html.push(h + `<span class="asc">${a}</span></div>`);
  }
  spacer.innerHTML = html.join('');
}

hex.addEventListener('scroll', () => renderHex(false));
window.addEventListener('resize', () => renderHex(false));
hex.addEventListener('click', (e) => {
  const o = e.target.dataset?.o;
  if (o !== undefined) revealByte(Number(o));
});

// ---------- inputs ----------

$('open').addEventListener('click', () => $('file').click());
$('file').addEventListener('change', (e) => e.target.files[0] && loadFile(e.target.files[0]));
$('format').addEventListener('change', parse);
$('instances').addEventListener('change', parse);
document.addEventListener('dragover', (e) => {
  e.preventDefault();
  document.body.classList.add('dragging');
});
document.addEventListener('dragleave', (e) => {
  if (!e.relatedTarget) document.body.classList.remove('dragging');
});
document.addEventListener('drop', (e) => {
  e.preventDefault();
  document.body.classList.remove('dragging');
  const f = e.dataTransfer.files[0];
  if (f) loadFile(f);
});

// `?url=<file>` opens a file at startup (e.g. a sample next to the page).
const startUrl = new URLSearchParams(location.search).get('url');
if (startUrl) {
  fetch(startUrl)
    .then((r) => (r.ok ? r.blob() : Promise.reject(new Error(`${r.status} ${r.statusText}`))))
    .then((b) => loadFile(new File([b], startUrl.split('/').pop())))
    .catch((e) => ($('status').textContent = `Cannot open ${startUrl}: ${e.message}`));
}
