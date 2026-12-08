'use strict';
// kaitai-rs Web IDE: a .ksy editor, the parsed structure and a hex view.
// Parsing runs in worker.js (WebAssembly): files are detected and parsed by
// the compiled gallery parsers; an edited spec goes through the interpreter.

const $ = (id) => document.getElementById(id);

// ---------- worker ----------

const worker = new Worker('worker.js');

/// The module, downloaded gzipped (4x smaller) when the browser can inflate it.
async function fetchModule() {
  try {
    const res = await fetch('kaitai_wasm.wasm.gz');
    if (res.ok && typeof DecompressionStream !== 'undefined') {
      return await new Response(res.body.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
    }
  } catch {
    // Not there, or already inflated by the server: use the plain file.
  }
  const res = await fetch('kaitai_wasm.wasm');
  if (!res.ok) throw new Error(`kaitai_wasm.wasm: ${res.status} ${res.statusText}`);
  return res.arrayBuffer();
}
// Fetched here, not in the worker: see worker.js.
fetchModule().then(
  (bytes) => worker.postMessage({ type: 'module', bytes }, [bytes]),
  (e) => worker.postMessage({ type: 'module', error: `cannot load the parsers: ${e.message}` }),
);

// Offline, once seen online; installable as an app (see sw.js).
if ('serviceWorker' in navigator && window.isSecureContext) navigator.serviceWorker.register('sw.js').catch(() => {});
const pending = new Map();
let nextId = 1;
function call(msg) {
  return new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    worker.postMessage({ ...msg, id });
  });
}
/// Whether nothing is being loaded or computed (for tests).
const ready = () => pending.size === 0 && $('format').options.length > 1;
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
  /// Where parsing stopped: { type, id, error, sym } (`sym`: the declaration
  /// of the field in the spec, from its outline, when found).
  stop: null,
  /// Named byte ranges of the file: [{ a, b, name }], sorted by `a`, kept by
  /// the browser under `fileKey` (see bookmarks).
  marks: [],
  fileKey: null,
  /// The user's own .ksy files, importable by their id: [{ text }]; the one
  /// in the editor (-1: the spec itself), and the spec meanwhile (see
  /// spec files).
  extra: [],
  active: -1,
  mainText: '',
  /// Bytes typed in the hex view are inserted (see setInsert).
  insert: false,
  markSel: null,
  /// Nodes selected before following offsets (see offsetLinks).
  jumps: [],
  /// Fields matching the tree's search box: { paths, set, within, i } (see
/// findFields).
  treeHits: null,
  selected: null,
  hover: null,
  rows: new Map(), // node -> row
  parents: new Map(), // node -> parent node
  run: 0, // latest parse request
  undo: [], // edits: [offset, previous bytes]
  edited: null, // Uint8Array: 1 where a byte was changed
  range: null, // selected bytes [start, end)
  anchor: null, // where the selection started
  fixes: [], // checksums to update
  nibble: null, // first hex digit typed over the cursor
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

// Light, unless the inverted theme was chosen here: not the system's, nor what
// was chosen before this theme (`theme`).
const THEME = 'ink-theme';

function setTheme(t) {
  if (t) document.documentElement.dataset.theme = t;
  else delete document.documentElement.dataset.theme;
  try {
    t ? localStorage.setItem(THEME, t) : localStorage.removeItem(THEME);
  } catch {}
}
try {
  if (localStorage.getItem(THEME) === 'dark') document.documentElement.dataset.theme = 'dark';
} catch {}
$('theme').addEventListener('click', () => {
  const dark = document.documentElement.dataset.theme === 'dark';
  setTheme(dark ? null : 'dark');
  drawOverview();
  drawMap();
});
// Widths measured before the font was there are wrong.
document.fonts?.ready.then(() => {
  help.char = 0;
  renderHex(false);
});

// ---------- about ----------

$('about-open').addEventListener('click', () => $('about').showModal());
// Outside of it: the dialog itself is the target only on its backdrop and edges.
$('about').addEventListener('click', (e) => {
  const r = $('about').getBoundingClientRect();
  const inside = r.left <= e.clientX && e.clientX <= r.right && r.top <= e.clientY && e.clientY <= r.bottom;
  // (Enter on a button clicks at 0, 0.)
  if (e.target === $('about') && !inside) $('about').close();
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

async function loadFile(name, bytes, format, parent) {
  // Files opened from a scan result keep the way back.
  state.stack = parent ? [...(state.stack || []), parent] : [];
  $('back').hidden = !state.stack.length;
  state.file = { name, bytes };
  state.found = [];
  state.foundSel = null;
  showFound();
  state.hints = null;
  state.hintSel = null;
  $('hints').hidden = true;
  showHints();
  loadMarks();
  state.undo = [];
  state.edited = new Uint8Array(bytes.length);
  state.nibble = null;
  $('undo').hidden = $('save-file').hidden = $('fix').hidden = true;
  setRange(null);
  entropy = null;
  state.cursor = null;
  state.hit = null;
  inspect();
  $('hex-name').textContent = `${name} · ${bytes.length.toLocaleString()} bytes`;
  await call({ type: 'data', data: bytes, name });
  renderHex(true);
  // A spec written or edited here parses the file; else its format is detected.
  const mine = state.ksy.original === null ? mainSpec().trim() : mainSpec() !== state.ksy.original;
  if (!format && mine) await runSpec();
  else await detect(format);
  await scanFile();
}

/// Parses with the compiled gallery parsers (format from the list, or detected).
async function detect(format) {
  if (!state.file) return;
  const run = ++state.run;
  setStatus(`Parsing ${state.file.name}…`);
  const t0 = performance.now();
  const r = await call({ type: 'parse', format: format ?? $('format').value, instances: $('instances').checked });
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
  // The spec, not one of the files it imports.
  if (state.active >= 0) {
    state.extra[state.active].text = ksy.value;
    saveFiles();
    state.active = -1;
    ksy.value = state.mainText;
  }
  // The same spec again (the file was edited): stay where the reader is.
  if (ksy.value !== text) {
    state.def = null;
    ksy.value = text;
    ksy.setSelectionRange(0, 0);
    $('spec-body').scrollTop = 0;
  }
  highlight(null);
  rustChanged();
  showFiles();
}

ksy.addEventListener('input', () => {
  state.def = null;
  highlight(null);
  rustChanged();
  hideHover();
  if (document.activeElement === ksy) suggest();
  if (state.active >= 0) state.extra[state.active].text = ksy.value;
  showFiles();
  if (state.active >= 0) {
    // A file the spec imports: the spec parses again with it.
    clearTimeout(editTimer);
    editTimer = setTimeout(async () => {
      saveFiles();
      await syncFiles();
      runSpec();
    }, 250);
    return;
  }
  setMode(state.ksy.original === null ? 'custom' : 'live');
  clearTimeout(editTimer);
  editTimer = setTimeout(runSpec, 250);
  clearTimeout(draft.timer);
  draft.timer = setTimeout(draft.save, 300);
});

// The last spec typed here is kept in the browser and comes back when the page
// is opened again (instead of the sample). What was not typed here (a gallery
// spec, a shared spec) is not kept: it can be got again.
const draft = {
  KEY: 'kaitai-rs-spec',
  timer: 0,
  save() {
    clearTimeout(draft.timer);
    draft.timer = 0;
    const path = state.ksy.original === null ? '' : state.ksy.path;
    const value = JSON.stringify({ text: mainSpec(), path, name: $('spec-name').textContent });
    try {
      localStorage.setItem(draft.KEY, value);
    } catch {}
  },
  clear() {
    clearTimeout(draft.timer);
    draft.timer = 0;
    try {
      localStorage.removeItem(draft.KEY);
    } catch {}
  },
  /// `{text, path, name}`, or null.
  load() {
    try {
      const d = JSON.parse(localStorage.getItem(draft.KEY));
      return typeof d?.text === 'string' && typeof d.path === 'string' ? d : null;
    } catch {
      return null;
    }
  },
};
// Typed less than 300 ms before leaving.
addEventListener('pagehide', () => draft.timer && draft.save());
ksy.addEventListener('keydown', (e) => {
  if (suggestKey(e)) return;
  if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
    e.preventDefault();
    document.execCommand('insertText', false, '  ');
  }
});

$('reset').addEventListener('click', () => {
  if (state.ksy.original === null) return;
  draft.clear();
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

// ---------- spec files: imports of one's own ----------

const FILES = 'kaitai-rs-files';
/// What a file is imported by, and named after: its `meta/id` (block or flow
/// style).
const fileId = (text) =>
  (/^meta:\s*\{[^}]*?\bid:\s*([A-Za-z0-9_]+)/m.exec(text) || /^meta:[ \t]*(?:#.*)?\n(?:(?:[ \t]+.*|[ \t]*)\n)*?[ \t]+id:\s*([A-Za-z0-9_]+)/m.exec(text))?.[1] ||
  'unnamed';
/// The spec that parses the file, whichever file the editor shows.
const mainSpec = () => (state.active < 0 ? ksy.value : state.mainText);

/// Gives the files to the parsers, as `/user/<id>.ksy`.
function syncFiles() {
  const files = {};
  for (const f of state.extra) files[`${fileId(f.text)}.ksy`] = f.text;
  return call({ type: 'files', files });
}

/// Kept by the browser, like the spec typed.
function saveFiles() {
  try {
    state.extra.length ? localStorage.setItem(FILES, JSON.stringify(state.extra.map((f) => f.text))) : localStorage.removeItem(FILES);
  } catch {}
}

function loadFiles() {
  try {
    const saved = JSON.parse(localStorage.getItem(FILES));
    state.extra = Array.isArray(saved) ? saved.filter((t) => typeof t === 'string').map((text) => ({ text })) : [];
  } catch {
    state.extra = [];
  }
  showFiles();
  return syncFiles();
}

function showFiles() {
  const bar = $('files');
  bar.hidden = !state.extra.length;
  if (bar.hidden) return;
  bar.textContent = '';
  const tab = (label, i) => {
    const b = el('button', '', label);
    b.setAttribute('role', 'tab');
    b.setAttribute('aria-selected', String(state.active === i));
    b.onclick = () => selectFile(i);
    bar.append(b);
    return b;
  };
  tab(`${fileId(mainSpec())}.ksy`, -1).title = 'The spec that parses the file';
  state.extra.forEach((f, i) => {
    const b = tab(`${fileId(f.text)}.ksy`, i);
    b.title = `Imported by its id: meta/imports: [${fileId(f.text)}]`;
    const x = el('span', 'close', '✕');
    x.title = 'Remove this file';
    x.onclick = (e) => {
      e.stopPropagation();
      removeFile(i);
    };
    b.append(x);
  });
}

/// Shows file `i` in the editor (-1: the spec itself).
function selectFile(i) {
  if (i === state.active) return;
  if (state.active < 0) state.mainText = ksy.value;
  else state.extra[state.active].text = ksy.value;
  state.active = i;
  state.def = null;
  ksy.value = i < 0 ? state.mainText : state.extra[i].text;
  ksy.setSelectionRange(0, 0);
  $('spec-body').scrollTop = 0;
  highlight(null);
  showFiles();
}

async function addFile() {
  const ids = new Set([fileId(mainSpec()), ...state.extra.map((f) => fileId(f.text))]);
  let id = 'common';
  for (let k = 2; ids.has(id); k++) id = `common${k}`;
  state.extra.push({ text: `meta:\n  id: ${id}\n  endian: le\nseq:\n  - id: value\n    type: u4\n` });
  saveFiles();
  await syncFiles();
  selectFile(state.extra.length - 1);
  runSpec();
  toast(`The spec imports it with meta/imports: [${id}]; its id is its name`);
}

async function removeFile(i) {
  if (!confirm(`Remove ${fileId(state.extra[i].text)}.ksy?`)) return;
  if (state.active === i) selectFile(-1);
  if (state.active > i) state.active--;
  state.extra.splice(i, 1);
  saveFiles();
  showFiles();
  await syncFiles();
  runSpec();
}

$('add-file').addEventListener('click', addFile);

/// Parses the file with the spec in the editor (interpreter).
async function runSpec() {
  if (!state.file) {
    setSpecStatus('', 'Open a file to parse it with this spec.');
    return;
  }
  if (state.ksy.original !== null && mainSpec() === state.ksy.original) {
    setMode('gallery');
    return detect();
  }
  const run = ++state.run;
  const t0 = performance.now();
  const r = await call({ type: 'interpret', ksy: mainSpec(), path: state.ksy.path, instances: $('instances').checked });
  if (run !== state.run) return;
  const ms = Math.round(performance.now() - t0);
  state.stop = null;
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
  const [type, id] = r.error_field || [];
  state.stop = r.error ? { type, id, error: r.error, sym: null } : null;
  highlight(null);
  if (r.error) setSpecStatus('err', `Parsing stopped${id ? ` in ${type}.${id}` : ''}: ${r.error}`, r.warnings);
  else setSpecStatus(r.warnings.length ? 'warn' : 'ok', `Parsed with the spec in ${ms} ms`, r.warnings);
  setStatus(`${state.file.name} · interpreted in ${ms} ms`);
  showTree(r.tree, r.error, r.error_at);
  if (id) markStop(state.stop);
}

/// Marks in the spec the declaration of the field where parsing stopped (a
/// field of `seq` of that type), if the spec declares it (not an import).
async function markStop(stop) {
  const o = await outline();
  if (!o || state.stop !== stop) return;
  stop.sym = o.symbols.find((s) => s.kind === 'seq' && s.name === stop.id && typeOf(o, s.path) === stop.type) || null;
  highlight(null);
  if (stop.sym) $('spec-status').onclick = () => showStop();
}

/// Brings the declaration where parsing stopped into view.
function showStop() {
  const sym = state.stop?.sym;
  if (!sym) return;
  const body = $('spec-body');
  const [top, bottom] = [sym.line * 19, (sym.end + 1) * 19 + 20];
  if (top < body.scrollTop || bottom > body.scrollTop + body.clientHeight) body.scrollTop = Math.max(0, top - body.clientHeight / 3);
}

function setSpecStatus(kind, text, warnings = []) {
  const s = $('spec-status');
  s.onclick = null;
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
  const url = `${location.origin}${location.pathname}#ksy=${await packSpec(mainSpec())}`;
  history.replaceState(null, '', url);
  const what = state.extra.length ? 'the spec, not the file nor the files it imports' : 'the spec, not the file';
  try {
    await navigator.clipboard.writeText(url);
    toast(`Link copied: it contains ${what}`);
  } catch {
    toast(`Link in the address bar: it contains ${what}`);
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
  const def = state.def;
  // The field where parsing stopped, while the spec is the one parsed.
  const stop = outlines.text === ksy.value ? state.stop?.sym : null;
  const bad = (i) => i + 1 === errLine || (stop && stop.line <= i && i <= stop.end);
  $('hl').innerHTML = lines
    .map((l, i) => {
      const h = highlightLine(l) || ' ';
      if (bad(i)) return `<span class="ln-err">${h}</span>`;
      return def && def.line <= i && i <= def.end ? `<span class="ln-def">${h}</span>` : h;
    })
    .join('\n') + '\n';
  const mark = (i) => i + 1 === errLine || stop?.line === i;
  $('gutter').innerHTML = lines.map((_, i) => (mark(i) ? `<span class="err">${i + 1}</span>` : i + 1)).join('\n');
}

// ---------- editor help: completion, documentation ----------

const help = { items: [], at: 0, start: 0, line: 0, run: 0, timer: 0, char: 0 };

/// Line and column (in characters) of an offset of the editor.
function lineCol(at) {
  const before = ksy.value.slice(0, at).split('\n');
  return [before.length - 1, [...before[before.length - 1]].length];
}

/// Width of a character of the editor.
function charWidth() {
  if (!help.char) {
    const probe = el('span', '', 'x'.repeat(100));
    probe.style.cssText = `position:absolute;visibility:hidden;font:${getComputedStyle(ksy).font}`;
    document.body.append(probe);
    help.char = probe.getBoundingClientRect().width / 100;
    probe.remove();
  }
  return help.char;
}

/// Places a box under a character of the editor, inside the window.
function placeAt(box, line, col) {
  const r = ksy.getBoundingClientRect();
  const x = r.left + 14 + col * charWidth();
  const y = r.top + 10 + line * 19;
  box.hidden = false;
  const b = box.getBoundingClientRect();
  box.style.left = `${Math.max(4, Math.min(x, innerWidth - b.width - 4))}px`;
  box.style.top = `${y + 21 + b.height > innerHeight ? Math.max(4, y - b.height - 2) : y + 21}px`;
}

/// Shows what can be typed at the caret. `force`: even with nothing typed.
async function suggest(force) {
  const run = ++help.run;
  const at = ksy.selectionStart;
  const text = ksy.value;
  const [line, col] = lineCol(at);
  const r = await call({ type: 'complete', ksy: text, line, col });
  if (run !== help.run || r.crash || ksy.value !== text || ksy.selectionStart !== at) return;
  const typed = col - r.start;
  // After a key (`type: `), or once something is typed.
  const asked = force || typed > 0 || /\w: $/.test(text.slice(0, at));
  if (!asked || !r.items.length) return hideSuggest();
  Object.assign(help, { items: r.items, at: 0, start: r.start, line });
  showSuggest();
}

function showSuggest() {
  const box = $('suggest');
  box.textContent = '';
  help.items.forEach((it, i) => {
    const row = el('div', i === help.at ? 'on' : '', it.label);
    row.setAttribute('role', 'option');
    row.setAttribute('aria-selected', i === help.at);
    row.append(el('span', '', it.detail.replace(/`/g, '')));
    // Not `click`: the editor must keep the focus.
    row.onmousedown = (e) => {
      e.preventDefault();
      help.at = i;
      accept();
    };
    box.append(row);
  });
  placeAt(box, help.line, help.start);
  box.children[help.at].scrollIntoView({ block: 'nearest' });
}

function hideSuggest() {
  help.run++;
  $('suggest').hidden = true;
}

/// Types the rest of the selected suggestion.
function accept() {
  const { label } = help.items[help.at];
  const [, col] = lineCol(ksy.selectionStart);
  const rest = [...label].slice(col - help.start).join('');
  hideSuggest();
  ksy.focus();
  // Undoable; the `input` event it sends parses the spec.
  if (!document.execCommand('insertText', false, rest)) {
    ksy.setRangeText(rest, ksy.selectionStart, ksy.selectionEnd, 'end');
    ksy.dispatchEvent(new Event('input'));
  }
  hideSuggest();
}

/// Whether a key was for the suggestions.
function suggestKey(e) {
  if (e.key === ' ' && e.ctrlKey) {
    e.preventDefault();
    suggest(true);
    return true;
  }
  if ($('suggest').hidden) return false;
  const n = help.items.length;
  if (e.key === 'ArrowDown') help.at = (help.at + 1) % n;
  else if (e.key === 'ArrowUp') help.at = (help.at + n - 1) % n;
  else if (e.key === 'Enter' || e.key === 'Tab') {
    e.preventDefault();
    accept();
    return true;
  } else {
    if (['Escape', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) hideSuggest();
    return e.key === 'Escape';
  }
  e.preventDefault();
  showSuggest();
  return true;
}
ksy.addEventListener('blur', hideSuggest);
ksy.addEventListener('mousedown', hideSuggest);
$('spec-body').addEventListener('scroll', () => {
  // Typing scrolls: they follow.
  if (!$('suggest').hidden) placeAt($('suggest'), help.line, help.start);
  hideHover();
});

function hideHover() {
  clearTimeout(help.timer);
  help.timer = 0;
  $('hover').hidden = true;
}

async function showHover(line, col) {
  const timer = help.timer;
  const doc = await call({ type: 'hover', ksy: ksy.value, line, col });
  if (typeof doc !== 'string' || timer !== help.timer) return;
  $('hover').innerHTML = esc(doc).replace(/\*\*(.+?)\*\*/g, '<b>$1</b>').replace(/`([^`]+)`/g, '<code>$1</code>');
  placeAt($('hover'), line, col);
}

ksy.addEventListener('mousemove', (e) => {
  hideHover();
  const r = ksy.getBoundingClientRect();
  const line = Math.floor((e.clientY - r.top - 10) / 19);
  const col = Math.floor((e.clientX - r.left - 14) / charWidth());
  if (line >= 0 && col >= 0) help.timer = setTimeout(() => showHover(line, col), 350);
});
ksy.addEventListener('mouseleave', hideHover);

// ---------- tree <-> spec ----------

// A field selected in the tree (or the hex view) has its declaration marked in
// the spec; a click on a declaration in the spec selects it in the tree.
// Declarations come from `kaitai_lsp::outline`; structs are known by the name
// of their type (`t`), the top-level one by `meta/id`.

const outlines = { text: null, value: null };

async function outline() {
  const text = ksy.value;
  if (outlines.text !== text) {
    const value = await call({ type: 'outline', ksy: text });
    if (ksy.value !== text) return null;
    Object.assign(outlines, { text, value: value.crash ? { id: null, symbols: [] } : value });
  }
  return outlines.value;
}

/// The name of the type of declarations at `path` (`[]`: the top-level type).
const typeOf = (o, path) => (path.length ? path[path.length - 1] : o.id);

/// The struct that declares a node and the entry of the node in it (list
/// elements: the list's).
function owner(node) {
  for (let n = node; ; ) {
    const parent = state.parents.get(n);
    if (!parent) return null;
    if (parent.k === 'struct') return { struct: parent, entry: state.rows.get(n)._entry };
    n = parent;
  }
}

async function showDefinition(node, scroll) {
  const o = await outline();
  if (!o || state.selected !== node) return;
  const own = owner(node);
  let def = null;
  if (own) {
    const kinds = { seq: 'seq', instance: 'instance', param: 'param' };
    const fits = (s) => s.name === own.entry.name && s.kind !== 'type' && typeOf(o, s.path) === own.struct.t;
    def = o.symbols.find((s) => fits(s) && s.kind === kinds[own.entry.kind]) || o.symbols.find(fits) || null;
  }
  if (def?.line === state.def?.line && def?.end === state.def?.end) return;
  state.def = def;
  highlight(null);
  if (!def || !scroll) return;
  // Into view, unless it is already.
  const body = $('spec-body');
  const [top, bottom] = [def.line * 19, (def.end + 1) * 19 + 20];
  if (top < body.scrollTop || bottom > body.scrollTop + body.clientHeight) body.scrollTop = Math.max(0, top - body.clientHeight / 3);
}

/// Nodes of the tree, depth first.
function* walk(node) {
  yield node;
  for (const k of children(node)) yield* walk(k.node);
}

/// The node declared on a line of the spec: in the struct around the selection
/// if it is of the right type, else in the first one.
async function nodeAt(line) {
  const o = await outline();
  const sym = o && o.symbols.filter((s) => s.line <= line && line <= s.end).sort((a, b) => a.end - a.line - (b.end - b.line))[0];
  if (!sym || !state.tree) return null;
  const type = sym.kind === 'type' ? sym.name : typeOf(o, sym.path);
  const inStruct = (st) => (sym.kind === 'type' ? st : st.f.find((f) => f.name === sym.name)?.node);
  for (let n = state.selected; n; n = state.parents.get(n)) {
    if (n.k === 'struct' && n.t === type && inStruct(n)) return inStruct(n);
  }
  for (const n of walk(state.tree)) {
    if (n.k === 'struct' && n.t === type && inStruct(n)) return inStruct(n);
  }
  return null;
}

ksy.addEventListener('click', async () => {
  if (ksy.selectionStart !== ksy.selectionEnd || $('tree').classList.contains('stale')) return;
  const text = ksy.value;
  const [line] = lineCol(ksy.selectionStart);
  const node = await nodeAt(line);
  if (node && ksy.value === text && node !== state.selected) revealNode(node);
});

// ---------- generated Rust (optional tab) ----------

const RUST_TOKEN =
  /(\/\/.*$)|("(?:[^"\\]|\\.)*"|b?'(?:[^'\\]|\\.)')|('[a-z_]\w*\b(?!'))|(\b\d[\w]*(?:\.\d\w*)?)|(\b(?:as|break|const|continue|crate|else|enum|fn|for|if|impl|in|let|loop|match|mod|move|mut|pub|ref|return|self|Self|static|struct|super|trait|type|use|where|while|true|false)\b)/g;
const rust = { shown: false, code: '', key: null, run: 0, timer: 0 };

function highlightRust(line) {
  let html = '';
  let last = 0;
  for (const m of line.matchAll(RUST_TOKEN)) {
    const cls = m[1] ? 'tk-com' : m[2] ? 'tk-str' : m[3] || m[4] ? 'tk-num' : 'tk-kw';
    html += esc(line.slice(last, m.index)) + `<span class="${cls}">${esc(m[0])}</span>`;
    last = m.index + m[0].length;
  }
  return html + esc(line.slice(last));
}

/// Enables or disables the tab; nothing is compiled unless it is shown.
function enableRust(on) {
  $('rust-on').checked = on;
  $('tabs').hidden = !on;
  if (!on) showTab(false);
}

function showTab(showRust) {
  rust.shown = showRust;
  for (const [id, active] of [['spec', !showRust], ['rust', showRust]]) {
    $(`${id}-body`).hidden = !active;
    $(`tab-${id}`).setAttribute('aria-selected', active);
    $(`tab-${id}`).tabIndex = active ? 0 : -1;
  }
  $('rust-copy').hidden = $('rust-save').hidden = $('rust-info').hidden = !showRust;
  if (showRust) compileRust();
  else clearTimeout(rust.timer);
}

/// The spec changed: what is shown no longer matches it.
function rustChanged() {
  if (!rust.shown) return;
  clearTimeout(rust.timer);
  rust.timer = setTimeout(compileRust, 250);
}

async function compileRust() {
  const key = JSON.stringify([state.ksy.path, mainSpec(), state.extra.map((f) => f.text)]);
  if (key === rust.key) return;
  const run = ++rust.run;
  if (!mainSpec().trim()) {
    rust.key = key;
    return showRust('', 'No spec yet');
  }
  // A compilation is under way: what is shown matches no spec.
  rust.key = null;
  $('rust-info').textContent = 'Compiling…';
  const t0 = performance.now();
  const r = await call({ type: 'compile', ksy: mainSpec(), path: state.ksy.path });
  if (run !== rust.run) return;
  rust.key = key;
  const error = r.crash ? `The compiler crashed (${r.crash}).` : r.spec_error;
  if (error) return showRust(null, 'Does not compile', error);
  const lines = r.code.split('\n').length - 1;
  const n = r.warnings.length;
  showRust(r.code, `${lines.toLocaleString()} lines · ${Math.round(performance.now() - t0)} ms${n ? ` · ${n} warning${n > 1 ? 's' : ''}` : ''}`);
  $('rust-info').title = r.warnings.join('\n');
}

/// `code`: null keeps the previous code, dimmed, under the error.
function showRust(code, info, error) {
  $('rust-info').textContent = info;
  $('rust-info').title = '';
  $('rust-error').hidden = !error;
  $('rust-error').textContent = error || '';
  $('rust-view').classList.toggle('stale', !!error);
  if (code !== null) {
    rust.code = code;
    const lines = code ? code.replace(/\n$/, '').split('\n') : [];
    $('rust-code').innerHTML = lines.map(highlightRust).join('\n');
    $('rust-gutter').textContent = lines.map((_, i) => i + 1).join('\n');
  }
  // Never hand out code that is not the one of the spec.
  $('rust-copy').disabled = $('rust-save').disabled = !!error || !rust.code;
}

$('rust-on').addEventListener('change', (e) => {
  enableRust(e.target.checked);
  if (e.target.checked) showTab(true);
});
$('tab-spec').addEventListener('click', () => showTab(false));
$('tab-rust').addEventListener('click', () => showTab(true));
$('tabs').addEventListener('keydown', (e) => {
  if (e.target.getAttribute('role') !== 'tab' || !['ArrowLeft', 'ArrowRight'].includes(e.key)) return;
  showTab(!rust.shown);
  $(rust.shown ? 'tab-rust' : 'tab-spec').focus();
});
$('rust-copy').addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(rust.code);
    toast('Rust code copied');
  } catch {
    toast('Cannot access the clipboard');
  }
});
$('rust-save').addEventListener('click', () => download(`${specId()}.rs`, rust.code, 'text/x-rust'));

// ---------- tree ----------

function children(node) {
  if (node.k === 'struct') return node.f.map((f) => ({ name: f.name, kind: f.kind, ty: f.ty, node: f.node }));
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
  else {
    box.append('Pick a format in the list, or write a spec on the left (');
    const leads = el('button', 'link', 'hints');
    leads.id = 'hints-open';
    leads.onclick = openHints;
    box.append(leads, ': strings, sizes, offsets to start one).');
  }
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
  if (!error) state.stop = null;
  // Nodes of the previous tree.
  state.jumps = [];
  state.tree = tree;
  $('export').disabled = $('compare').disabled = !tree;
  // It was about the tree before.
  $('diff').hidden = true;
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
    const where = state.stop?.id ? ` in ${state.stop.type}.${state.stop.id}` : '';
    const b = el('div', 'banner', `Parsing stopped${where}${errorAt != null ? ` at 0x${errorAt.toString(16)}` : ''}: ${error}`);
    b.onclick = () => {
      if (errorAt != null) revealByte(errorAt);
      showStop();
    };
    t.append(b);
  }
  $('tree-name').textContent = tree && tree.k === 'struct' ? tree.t : '';
  if (tree) {
    const root = makeRow({ name: '', kind: 'root', node: tree }, 0);
    t.append(root);
    expand(root);
    for (const c of root._kids?.children || []) if (c._node.k === 'struct') expand(c);
  }
  findFields();
  computeCoverage();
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
  if (entry.ty) line.append(el('span', 'ty', entry.ty.replace(/^str:/, 'str ')));
  if (state.treeHits?.set.has(node)) line.classList.add('match');
  if (state.treeHits?.within.has(node)) markWithin(line, state.treeHits.within.get(node));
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

/// `scrollSpec`: bring the declaration of the node into view in the spec.
function select(node, scrollTree, scrollSpec = true) {
  state.gap = null;
  state.foundRange = null;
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
  showDefinition(node, scrollSpec);
  mapSelected(node);
}

function details() {
  showEvalContext();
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
  // Scalar `seq` fields can be edited in place.
  const entry = state.rows.get(n)?._entry;
  const encodable = /^([us][1248](le|be)?|f[48](le|be)|str:.+)$/.test(entry?.ty ?? '');
  if (encodable && n.s && entry.kind === 'seq' && ['int', 'float', 'enum', 'str'].includes(n.k)) {
    const form = el('form');
    const input = el('input');
    input.value = n.k === 'enum' ? n.n : n.v;
    input.setAttribute('aria-label', 'New value');
    input.title = n.k === 'enum' ? 'The numeric value of the enum' : n.k === 'str' ? 'Same length in bytes' : entry.ty;
    form.append(input, el('button', '', 'Set'));
    form.onsubmit = (e) => {
      e.preventDefault();
      try {
        applyEdit(n.s[0], encodeValue(entry.ty, input.value, n));
      } catch (err) {
        toast(err.message);
      }
    };
    d.append(form);
  }
  offsetLinks(n, d);
}

/// An integer may be an offset: links to where it points, from the start of
/// the file and from the start of the struct holding it, when that is in the
/// file. And back from a jump.
function offsetLinks(n, d) {
  const size = state.file?.bytes.length ?? 0;
  const links = [];
  if (n.k === 'int' && BigInt(n.v) > 0n) {
    const v = Number(BigInt.asUintN(53, BigInt(n.v)));
    const holder = owner(n)?.struct;
    const base = holder?.s && holder !== state.tree ? holder.s[0] : 0;
    const hex = `0x${v.toString(16)}`;
    const targets = [[v, `go to ${hex}`]];
    if (base) targets.push([base + v, `go to struct start + ${hex}`]);
    for (const [at, text] of targets) if (at < size && at !== n.s?.[0]) links.push([text, () => jumpTo(at)]);
  }
  if (state.jumps.length) links.push(['‹ back', jumpBack]);
  for (const [text, go] of links) {
    const b = el('button', 'link', text);
    b.onclick = go;
    d.append(' ', b);
  }
}

/// Goes to offset `at` (the field there), remembering where from.
function jumpTo(at) {
  state.jumps.push(state.selected);
  revealByte(at);
}

function jumpBack() {
  const node = state.jumps.pop();
  if (node) revealNode(node);
  else details();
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
  revealPath(findPath(state.tree, off));
  scrollHexTo(off);
}

/// Expands the rows down to the last node of `path` (root first), and
/// selects it.
function revealPath(path) {
  for (const n of path.slice(0, -1)) {
    const row = state.rows.get(n);
    if (row) expand(row);
  }
  select(path[path.length - 1], true);
}

// ---------- expressions ----------

/// The struct an expression is evaluated in: the selected one, or the one
/// holding the selection.
function evalContext() {
  for (let n = state.selected; n; n = state.parents.get(n)) if (n.k === 'struct') return n;
  return state.tree?.k === 'struct' ? state.tree : null;
}

/// Names from the root down to `node` (fields, `[i]`).
function namePath(node) {
  const names = [];
  for (let n = node; n && state.parents.get(n); n = state.parents.get(n)) names.unshift(state.rows.get(n)._entry.name);
  return names;
}

function showEvalContext() {
  const c = evalContext();
  $('console').hidden = !c;
  if (c) $('console-ctx').textContent = `in ${c.t}${c === state.tree ? '' : ` · ${pathOf(c)}`}`;
}

const evalHistory = { items: [], at: 0 };

/// Evaluates the expression typed in the struct of the selection: the file
/// is parsed again with it as an instance of that type.
async function evaluate() {
  const expr = $('expr').value.trim();
  const c = evalContext();
  if (!expr || !c || !state.file) return;
  if (evalHistory.items[evalHistory.items.length - 1] !== expr) evalHistory.items.push(expr);
  evalHistory.at = evalHistory.items.length;
  const names = namePath(c);
  const r = await call({ type: 'eval', ksy: mainSpec(), path: state.ksy.path, ty: c.t, expr, instances: $('instances').checked });
  const line = el('div');
  line.append(el('span', 'q', `${expr} = `));
  const error = r.crash || r.spec_error;
  let v = null;
  if (!error) {
    let n = r.tree;
    for (const name of names) n = n && children(n).find((k) => k.name === name)?.node;
    v = n?.k === 'struct' ? n.f.find((f) => f.name === 'kaitai_rs_eval')?.node : null;
  }
  // The instance the expression is put in is not news.
  if (error) line.append(el('span', 'err', error.replace(/^.*?`?kaitai_rs_eval`?:\s*/s, '').replace(/kaitai_rs_eval/g, 'the expression')));
  else if (!v) line.append(el('span', 'err', 'not evaluated here (the file was not parsed this far)'));
  else line.append(...summary(v));
  const out = $('console-out');
  out.append(line);
  while (out.children.length > 20) out.firstChild.remove();
  out.scrollTop = out.scrollHeight;
}

$('console').addEventListener('submit', (e) => {
  e.preventDefault();
  evaluate();
});
$('expr').addEventListener('keydown', (e) => {
  const h = evalHistory;
  if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && h.items.length) {
    e.preventDefault();
    h.at = Math.max(0, Math.min(h.items.length, h.at + (e.key === 'ArrowUp' ? -1 : 1)));
    $('expr').value = h.items[h.at] ?? '';
  }
});

// ---------- finding fields ----------

/// What a field is found by: its name, its value as shown (numbers in
/// decimal and hex, enums by name and number, bytes as hex) and its type.
function fieldText(name, node, ty) {
  const v = node.v;
  let s;
  switch (node.k) {
    case 'int':
      s = `${v} 0x${BigInt(v).toString(16)}`;
      break;
    case 'enum':
      s = `${v ?? ''} ${node.n}`;
      break;
    case 'bytes':
      s = `${v} ${(v.match(/../g) || []).join(' ')}`;
      break;
    case 'struct':
      s = node.t;
      break;
    case 'float':
    case 'bool':
    case 'str':
      s = String(v);
      break;
    default:
      s = '';
  }
  return `${name}\n${s}\n${ty ?? ''}`.toLowerCase();
}

const MAX_HITS = 10000;

/// Finds the fields matching the search box in the tree (paths from the
/// root, in tree order), and marks their rows.
function findFields() {
  const q = $('tree-search').value.trim().toLowerCase();
  const old = state.treeHits;
  state.treeHits = null;
  if (old) for (const n of [...old.set, ...old.within.keys()]) state.rows.get(n)?._line.classList.remove('match', 'within');
  $('tree-search').classList.remove('miss');
  $('tree-hits').hidden = !q || !state.tree;
  if (!q || !state.tree) return;
  const paths = [];
  const walk = (name, node, ty, path) => {
    path.push(node);
    if (name && fieldText(name, node, ty).includes(q)) paths.push(path.slice());
    for (const k of children(node)) {
      if (paths.length >= MAX_HITS) break;
      walk(k.name, k.node, k.ty, path);
    }
    path.pop();
  };
  walk('', state.tree, '', []);
  const set = new Set(paths.map((p) => p[p.length - 1]));
  // The structs and lists holding matches, and how many: said while folded.
  const within = new Map();
  for (const p of paths) for (const n of p.slice(1, -1)) within.set(n, (within.get(n) ?? 0) + 1);
  state.treeHits = { paths, set, within, i: -1 };
  for (const n of set) state.rows.get(n)?._line.classList.add('match');
  for (const [n, k] of within) if (state.rows.has(n)) markWithin(state.rows.get(n)._line, k);
  $('tree-search').classList.toggle('miss', !paths.length);
  showHitCount();
}

function markWithin(line, n) {
  line.classList.add('within');
  line.dataset.hits = n >= MAX_HITS ? `${MAX_HITS}+` : n;
}

function showHitCount() {
  const h = state.treeHits;
  const n = h.paths.length >= MAX_HITS ? `${MAX_HITS}+` : h.paths.length;
  $('tree-hits').textContent = h.i < 0 ? `${n}` : `${h.i + 1}/${n}`;
}

function nextField(backwards) {
  if (!state.treeHits) findFields();
  const h = state.treeHits;
  if (!h) return;
  if (!h.paths.length) {
    toast('No field matches');
    return;
  }
  const n = h.paths.length;
  h.i = h.i < 0 ? (backwards ? n - 1 : 0) : (h.i + (backwards ? n - 1 : 1)) % n;
  revealPath(h.paths[h.i]);
  showHitCount();
}

$('tree-search').addEventListener('input', findFields);
$('tree-search').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') nextField(e.shiftKey);
  if (e.key === 'Escape') {
    $('tree-search').value = '';
    findFields();
  }
});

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
  drawMap();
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
  const range = state.range;
  const hit = state.hit;
  const gap = state.gap;
  const fr = state.foundRange;
  // Those that can be on the rows shown.
  const marks = state.marks.filter((m) => m.b > first * PER_ROW && m.a < last * PER_ROW);
  const cls = (i) => {
    if (range && range[0] <= i && i < range[1]) return ' rng';
    if (i === state.cursor) return state.errorAt === i ? ' bad cur' : ' cur';
    if (state.edited?.[i]) return ' edited';
    if (i === state.errorAt) return ' bad';
    if (hit && hit[0] <= i && i < hit[1]) return ' hit';
    if (gap && gap[0] <= i && i < gap[1]) return ' gapb';
    if (fr && fr[0] <= i && i < fr[1]) return ' foundb';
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
      const mark = marks.find((m) => m.a <= i && i < m.b);
      const c = cls(i) + (mark ? ' mk' : '');
      const title = mark ? ` title="${esc(mark.name).replace(/"/g, '&quot;')}"` : '';
      const b = bytes[i];
      const shown = i === state.cursor && state.nibble !== null ? state.nibble.toString(16) + '_' : HEX[b];
      h += `<span class="b${c}" data-o="${i}"${title}>${shown}</span>`;
      const ch = b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '·';
      a += `<span class="c${c}" data-o="${i}"${title}>${ch === '<' ? '&lt;' : ch === '&' ? '&amp;' : ch}</span>`;
    }
    html.push(h + `<span class="asc">${a}</span></div>`);
  }
  spacer.innerHTML = html.join('');
  viewMarker();
}

hex.addEventListener('scroll', () => renderHex(false));
window.addEventListener('resize', () => {
  renderHex(false);
  drawOverview();
});
hex.addEventListener('click', (e) => {
  const o = e.target.dataset?.o;
  if (o === undefined || state.range) return;
  state.cursor = Number(o);
  state.nibble = null;
  revealByte(state.cursor);
  inspect();
});

// Typing hex digits overwrites the byte at the cursor; arrows move it.
hex.addEventListener('keydown', (e) => {
  const bytes = state.file?.bytes;
  if (!bytes || state.cursor == null || e.ctrlKey || e.metaKey || e.altKey) return;
  const moves = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -PER_ROW, ArrowDown: PER_ROW };
  if (e.key in moves) {
    e.preventDefault();
    state.nibble = null;
    if (e.shiftKey) state.anchor ??= state.cursor;
    state.cursor = Math.min(bytes.length - 1, Math.max(0, state.cursor + moves[e.key]));
    setRange(e.shiftKey ? [state.anchor, state.cursor] : null);
    scrollHexTo(state.cursor);
    inspect();
    renderHex(false);
  } else if (/^[0-9a-fA-F]$/.test(e.key)) {
    e.preventDefault();
    const d = parseInt(e.key, 16);
    if (state.nibble === null) {
      state.nibble = d;
      renderHex(false);
    } else {
      const at = state.cursor;
      const b = state.nibble * 16 + d;
      state.nibble = null;
      const insert = state.insert;
      // On to the next byte now: the next one typed goes there, even before
      // this edit is made.
      state.cursor = insert ? at + 1 : Math.min(bytes.length - 1, at + 1);
      queueEdit(() => {
        if (insert) resize(at, 0, Uint8Array.of(b));
        else applyEdit(at, Uint8Array.of(b));
        state.cursor = Math.min(state.cursor, state.file.bytes.length - 1);
        inspect();
        renderHex(false);
      });
    }
  } else if (e.key === 'Delete') {
    e.preventDefault();
    deleteBytes();
  } else if (e.key === 'Insert') {
    e.preventDefault();
    setInsert(!state.insert);
  } else if (e.key === 'Escape') {
    state.nibble = null;
    setRange(null);
  }
});

/// Deletes the selected bytes, or the byte at the cursor.
function deleteBytes() {
  const [a, b] = state.range ?? (state.cursor != null ? [state.cursor, state.cursor + 1] : []);
  if (a === undefined) return;
  state.nibble = null;
  return queueEdit(() => {
    resize(a, b - a, new Uint8Array(0));
    state.cursor = Math.min(a, state.file.bytes.length - 1);
    inspect();
  });
}

/// Insert mode: bytes typed in the hex view are inserted before the cursor
/// instead of overwriting it.
function setInsert(on) {
  state.insert = on;
  state.nibble = null;
  $('ins').setAttribute('aria-pressed', String(on));
  hex.classList.toggle('ins', on);
  renderHex(false);
}
$('ins').addEventListener('click', () => {
  setInsert(!state.insert);
  hex.focus();
});

// ---------- a field from selected bytes ----------

/// Selects the bytes between two offsets, both included (in any order).
function setRange(ends) {
  if (!ends) state.anchor = null;
  state.range = ends && [Math.min(...ends), Math.max(...ends) + 1];
  $('new-field').hidden = !state.range;
  if (state.range) {
    const [a, b] = state.range;
    $('nf-range').textContent = `0x${a.toString(16)}–0x${b.toString(16)} · ${b - a} byte${b - a > 1 ? 's' : ''}`;
    $('nf-name').value = `field_${a.toString(16)}`;
    $('nf-type').textContent = '';
    for (const [label, yaml] of fieldTypes(state.file.bytes.subarray(a, b))) {
      const o = el('option', '', label);
      o.value = JSON.stringify(yaml);
      $('nf-type').append(o);
    }
  }
  renderHex(false);
}

/// Types the bytes can have, the most likely first: [label, keys].
function fieldTypes(bytes) {
  const n = bytes.length;
  const raw = ['bytes', [`size: ${n}`]];
  const out = [];
  if ([1, 2, 4, 8].includes(n)) {
    const spec = /^\s*endian:\s*(le|be)\b/m.exec(mainSpec())?.[1];
    const dv = new DataView(bytes.buffer, bytes.byteOffset, n);
    const read = (t, le) => dv[`get${n === 8 && t !== 'f' ? 'Big' : ''}${{ u: 'Uint', s: 'Int', f: 'Float' }[t]}${n * 8}`](0, le);
    // Without a default order, the one that gives the smallest number.
    const first = spec || (read('u', true) <= read('u', false) ? 'le' : 'be');
    for (const order of n === 1 ? [''] : [first, first === 'le' ? 'be' : 'le']) {
      for (const t of n >= 4 ? 'usf' : 'us') out.push([`${t}${n}${order} = ${read(t, order === 'le')}`, [`type: ${t}${n}${order}`]]);
    }
  }
  let end = n;
  while (end > 0 && bytes[end - 1] === 0) end--;
  const text = bytes.subarray(0, end);
  if (end && text.every((b) => b >= 0x20 && b < 0x7f)) {
    const str = [`text = ${JSON.stringify(String.fromCharCode(...text.subarray(0, 24)))}`, ['type: str', `size: ${n}`, 'encoding: ASCII', ...(end < n ? ['terminator: 0'] : [])]];
    // Text is the best guess from 3 letters on.
    end >= 3 && end >= n - 1 ? out.unshift(str) : out.push(str);
  }
  out.push(raw);
  if (n <= 16) out.push(['signature', [`contents: [${Array.from(bytes, (b) => '0x' + HEX[b]).join(', ')}]`]]);
  return out;
}

/// The spec with an item at the end of its top-level `seq` or `instances`
/// (block style only: null otherwise).
function insertField(text, section, lines) {
  const all = text.replace(/\n*$/, '').split('\n');
  const at = all.findIndex((l) => new RegExp(`^${section}\\s*:`).test(l));
  const body = (pad) => lines.map((l) => pad + l);
  if (at < 0) return [...all, `${section}:`, ...body('  ')].join('\n') + '\n';
  if (!new RegExp(`^${section}\\s*:\\s*(#.*)?$`).test(all[at])) return null;
  let end = at + 1;
  let pad = null;
  for (let i = at + 1; i < all.length; i++) {
    const l = all[i];
    if (!l.trim() || l.trim().startsWith('#')) continue;
    if (!/^\s/.test(l) && !(section === 'seq' && l.startsWith('-'))) break;
    pad ??= /^\s*/.exec(l)[0];
    end = i + 1;
  }
  all.splice(end, 0, ...body(pad ?? '  '));
  return all.join('\n') + '\n';
}

/// Adds the selected bytes to the spec: in `seq` when they follow what it
/// reads (after a field for the bytes between, if any), else as an instance.
async function addField(name, keys) {
  if (!/^[a-z][a-z0-9_]*$/.test(name)) throw new Error('a name has lowercase letters, digits and _, and starts with a letter');
  const [a, b] = state.range;
  const item = (id, k) => [`- id: ${id}`, ...k.map((l) => `  ${l}`)];
  const candidates = [];
  const seq = state.tree?.k === 'struct' ? state.tree.f.filter((f) => f.kind === 'seq' && f.node.s) : [];
  const end = state.tree ? Math.max(0, ...seq.map((f) => f.node.s[1])) : 0;
  if (state.errorAt === null && a >= end) {
    const gap = a > end ? item(`unknown_${end.toString(16)}`, [`size: ${a - end}`]) : [];
    candidates.push(['seq', [...gap, ...item(name, keys)]]);
  }
  candidates.push(['instances', [`${name}:`, `  pos: 0x${a.toString(16)}`, ...keys.map((l) => `  ${l}`)]]);
  let why = 'this spec cannot be extended here (its sections must be in block style)';
  selectFile(-1);
  for (const [section, lines] of candidates) {
    const text = insertField(ksy.value, section, lines);
    if (!text) continue;
    // Kept only if the field is there, and reads these bytes.
    const r = await call({ type: 'interpret', ksy: text, path: state.ksy.path, instances: true });
    const f = r.tree?.f?.find((f) => f.name === name);
    if (f?.node.s && f.node.s[0] === a && f.node.s[1] === b && !r.error) {
      ksy.value = text;
      ksy.dispatchEvent(new Event('input'));
      clearTimeout(editTimer);
      setRange(null);
      if (section === 'instances') $('instances').checked = true;
      await runSpec();
      revealByte(a);
      const line = text.slice(0, text.indexOf(`${section === 'seq' ? 'id: ' : ''}${name}`)).split('\n').length;
      $('spec-body').scrollTop = line * 19 - $('spec-body').clientHeight / 2;
      return;
    }
    why = r.spec_error || r.error || (f?.node.k === 'error' ? f.node.v : why);
  }
  throw new Error(why);
}

$('new-field').addEventListener('submit', async (e) => {
  e.preventDefault();
  try {
    await addField($('nf-name').value.trim(), JSON.parse($('nf-type').value));
  } catch (err) {
    toast(err.message);
  }
});
$('nf-cancel').addEventListener('click', () => setRange(null));
$('nf-delete').addEventListener('click', deleteBytes);

// Dragging, or Shift and a click, selects.
hex.addEventListener('pointerdown', (e) => {
  const o = e.target.dataset?.o;
  if (o === undefined || e.button) return;
  if (e.shiftKey && state.cursor != null) {
    e.preventDefault();
    state.anchor ??= state.cursor;
    setRange([state.anchor, Number(o)]);
    return;
  }
  if (state.range) setRange(null);
  // Scrolling, with a finger.
  if (e.pointerType === 'touch') return;
  const from = Number(o);
  const move = (ev) => {
    const to = document.elementFromPoint(ev.clientX, ev.clientY)?.dataset?.o;
    if (to !== undefined && (Number(to) !== from || state.range)) {
      getSelection().removeAllRanges();
      setRange([from, Number(to)]);
    }
  };
  const up = () => {
    document.removeEventListener('pointermove', move);
    document.removeEventListener('pointerup', up);
  };
  document.addEventListener('pointermove', move);
  document.addEventListener('pointerup', up);
});

// ---------- checksums ----------

/// Offers to update what the edits made wrong.
async function checkSums() {
  const file = state.file;
  const edits = state.undo.length;
  const fixes = state.format && edits ? await call({ type: 'checksums', format: state.format.id }) : [];
  if (state.file !== file || state.undo.length !== edits || fixes.crash) return;
  state.fixes = fixes;
  $('fix').hidden = !fixes.length;
  $('fix').textContent = `Fix ${fixes.length === 1 ? fixes[0].what : `${fixes.length} checksums`}`;
  $('fix').title = `Update what the edits made wrong: ${fixes.map((f) => f.what).join(', ')}`;
}
$('fix').addEventListener('click', () => {
  for (const f of state.fixes || []) applyEdit(f.offset, Uint8Array.from(f.bytes));
});

// ---------- comparing two files ----------

/// Differences between two trees: [{path, node, a, b}], `node` in the first
/// (or the nearest there is).
function diffTrees(a, b, bytes, path = '', out = [], near = a) {
  const text = (n) => summary(n).map((e) => e.textContent).join('');
  const add = (x, y) => out.push({ path: path || state.tree.t, node: near, a: x, b: y });
  if (!a || !b) add(a ? text(a) : 'absent', b ? text(b) : 'absent');
  else if (a.k !== b.k) add(text(a), text(b));
  else if (a.k === 'struct') {
    if (a.t !== b.t) add(text(a), text(b));
    else {
      const key = (f, i, l) => `${f.name} ${l.slice(0, i).filter((g) => g.name === f.name).length}`;
      const other = new Map(b.f.map((f, i, l) => [key(f, i, l), f]));
      a.f.forEach((f, i, l) => {
        const g = other.get(key(f, i, l));
        diffTrees(f.node, g?.node, bytes, `${path}${path && '.'}${f.name}`, out, f.node);
      });
    }
  } else if (a.k === 'list') {
    const [n, m] = [listLen(a), listLen(b)];
    if (n !== m) add(`${n} elements`, `${m} elements`);
    for (let i = 0; i < Math.min(a.v.length, b.v.length); i++) {
      if (a.v[i].k !== 'more' && b.v[i].k !== 'more') diffTrees(a.v[i], b.v[i], bytes, `${path}[${i}]`, out, a.v[i]);
    }
  } else if (a.k === 'bytes' && a.len === b.len && a.s && b.s) {
    // The tree only has the first bytes.
    const [x, y] = [bytes[0].subarray(...a.s), bytes[1].subarray(...b.s)];
    const n = x.length === y.length ? x.reduce((n, v, i) => n + (v !== y[i]), 0) : 0;
    if (n || a.v !== b.v) add(text(a), `${text(b)}${n ? ` (${n} differ)` : ''}`);
  } else if (a.v !== b.v || a.n !== b.n) add(text(a), text(b));
  return out;
}

const partial = (n) => n.k === 'truncated' || n.k === 'more' || children(n).some((k) => partial(k.node));

async function compareWith(name, data) {
  const inst = $('instances').checked;
  const file = state.file;
  const gallery = state.ksy.original !== null && mainSpec() === state.ksy.original;
  const message = gallery
    ? { type: 'parse', format: state.format.id, instances: inst }
    : { type: 'interpret', ksy: mainSpec(), path: state.ksy.path, instances: inst };
  const r = await call({ type: 'other', data, name, message });
  if (state.file !== file || !state.tree) return;
  if (!r.tree) return toast(`${name} cannot be parsed: ${r.crash || r.spec_error || r.tried?.[0]?.error || r.error}`);
  const diffs = diffTrees(state.tree, r.tree, [file.bytes, data]);
  const box = $('diff');
  box.textContent = '';
  box.hidden = false;
  const top = el('div', 'top');
  const same = file.bytes.length === data.length && file.bytes.every((v, i) => v === data[i]);
  let text = `${name}: ${same ? 'the same bytes' : diffs.length ? `${diffs.length} difference${diffs.length > 1 ? 's' : ''}` : 'the same fields, but other bytes differ'}`;
  if (r.error) text += ' · partly parsed';
  if (partial(state.tree) || partial(r.tree)) text += ' · only the part of the tree shown is compared';
  top.append(el('span', '', text));
  const close = el('button', 'ghost', '✕');
  close.title = 'Close the comparison';
  close.onclick = () => (box.hidden = true);
  top.append(close);
  box.append(top);
  for (const d of diffs.slice(0, 500)) {
    const row = el('div', 'item');
    row.append(el('span', 'name', d.path), ': ', el('span', 'old', d.a), ' → ', el('span', 'new', d.b));
    row.onclick = () => revealNode(d.node);
    box.append(row);
  }
  if (diffs.length > 500) box.append(el('div', 'dim', `… ${diffs.length - 500} more`));
}

/// Selects a node, expanding what contains it.
function revealNode(target) {
  const path = [];
  const find = (n) => {
    path.push(n);
    if (n === target || children(n).some((k) => find(k.node))) return true;
    path.pop();
    return false;
  };
  if (!state.tree || !find(state.tree)) return;
  for (const n of path.slice(0, -1)) expand(state.rows.get(n));
  select(target, true);
}

$('compare').addEventListener('click', () => $('compare-file').click());
$('compare-file').addEventListener('change', async (e) => {
  const f = e.target.files[0];
  if (f) await compareWith(f.name, new Uint8Array(await f.arrayBuffer()));
  e.target.value = '';
});

// ---------- editing ----------

// Edits are groups of splices, undone together: `state.undo` holds { ops,
// marks, sized } (`marks`: the bookmarks before, when they moved; `sized`:
// the size of the file changed).

/// Replaces `remove` bytes at `off` with `insert`, marking these as edited;
/// returns what undoes it (see unsplice).
function splice(off, remove, insert) {
  const file = state.file.bytes;
  const op = { off, removed: file.slice(off, off + remove), len: insert.length, editedBefore: state.edited.slice(off, off + remove) };
  if (remove === insert.length) {
    file.set(insert, off);
    state.edited.fill(1, off, off + remove);
  } else {
    const n = file.length - remove + insert.length;
    const bytes = new Uint8Array(n);
    const ed = new Uint8Array(n);
    bytes.set(file.subarray(0, off));
    bytes.set(insert, off);
    bytes.set(file.subarray(off + remove), off + insert.length);
    ed.set(state.edited.subarray(0, off));
    ed.fill(1, off, off + insert.length);
    ed.set(state.edited.subarray(off + remove), off + insert.length);
    state.file.bytes = bytes;
    state.edited = ed;
  }
  return op;
}

function unsplice(op) {
  splice(op.off, op.len, op.removed);
  state.edited.set(op.editedBefore, op.off);
}

/// Writes `bytes` at `off` in the file, then parses it again.
function applyEdit(off, bytes) {
  const file = state.file.bytes;
  if (off + bytes.length > file.length) throw new Error('past the end of the file');
  if (file.subarray(off, off + bytes.length).every((b, i) => b === bytes[i])) return;
  state.undo.push({ ops: [splice(off, bytes.length, bytes)] });
  edited();
}

/// Lengths the tree shows: an integer of `seq` holding the length of a field
/// after it in its struct (the nearest one), or of everything from that field
/// to the end of the struct. [{ path, node, ty, at, value, target }]
function lengthLinks(tree) {
  const out = [];
  const walk = (node, path) => {
    if (node.k === 'struct') {
      const ints = [];
      for (const f of node.f) {
        const p = `${path}${path && '.'}${f.name}`;
        const s = f.node.s;
        if (f.kind === 'seq' && s && f.node.k === 'int' && /^[us][1248](le|be)?$/.test(f.ty ?? '')) {
          ints.push({ path: p, node: f.node, ty: f.ty, at: s[0], end: s[1], value: BigInt(f.node.v) });
        } else if (f.kind === 'seq' && s) {
          const len = BigInt(s[1] - s[0]);
          const blob = f.node.k === 'bytes' || f.node.k === 'str';
          const own = [...ints].reverse().find((i) => i.end <= s[0] && i.value === len && (len > 0n || blob));
          if (own) out.push({ ...own, target: s });
          if (node.s && node.s[1] > s[1]) {
            const rest = BigInt(node.s[1] - s[0]);
            const all = [...ints].reverse().find((i) => i.end <= s[0] && i.value === rest && rest > 0n);
            if (all) out.push({ ...all, target: [s[0], node.s[1]] });
          }
        }
        walk(f.node, p);
      }
    } else if (node.k === 'list') node.v.forEach((n, i) => walk(n, `${path}[${i}]`));
  };
  walk(tree, '');
  return out;
}

/// Inserts or deletes bytes: replaces `remove` bytes at `off` with `insert`.
/// The lengths that measure the field changed (see lengthLinks) follow, and
/// bookmarks move with the bytes after. One edit, for Undo.
function resize(off, remove, insert) {
  const file = state.file.bytes;
  const n = file.length - remove + insert.length;
  if (n < 1) throw new Error('a file keeps at least one byte');
  const delta = insert.length - remove;
  // The field holding the edit: that of the byte inserted before, or all
  // the bytes deleted.
  const inside = (t) => t[0] <= off && off + Math.max(remove, 1) <= t[1];
  const updates = [];
  for (const l of state.tree ? lengthLinks(state.tree) : []) {
    if (!inside(l.target) || (l.end > off && l.at < off + remove)) continue;
    const value = l.value + BigInt(delta);
    try {
      const bytes = encodeValue(l.ty, String(value), l.node);
      updates.push({ at: l.at >= off + remove ? l.at + delta : l.at, bytes, text: `${l.path} ${l.value} → ${value}` });
    } catch {
      // Out of range for its type: left as it is.
    }
  }
  const marks = state.marks.map((m) => ({ ...m }));
  const ops = [splice(off, remove, insert)];
  for (const u of updates) ops.push(splice(u.at, u.bytes.length, u.bytes));
  moveMarks(off, remove, insert.length);
  state.undo.push({ ops, marks, sized: true });
  saveMarks();
  if (state.cursor != null) state.cursor = Math.min(state.cursor, n - 1);
  edited();
  if (updates.length) toast(`Updated ${updates.map((u) => u.text).join(', ')}`);
}

function undo() {
  const last = state.undo.pop();
  if (!last) return;
  for (const op of [...last.ops].reverse()) unsplice(op);
  if (last.marks) {
    state.marks = last.marks;
    saveMarks();
  }
  if (state.cursor != null) state.cursor = Math.min(state.cursor, state.file.bytes.length - 1);
  edited();
}

let reparseTimer = 0;
function edited() {
  $('undo').hidden = !state.undo.length;
  $('hex-name').textContent = `${state.file.name} · ${state.file.bytes.length.toLocaleString()} bytes`;
  setRange(null);
  $('save-file').hidden = !state.edited.some((b) => b);
  entropy = null;
  renderHex(false);
  clearTimeout(reparseTimer);
  reparseTimer = setTimeout(() => {
    reparseTimer = 0;
    reparsing = reparse();
  }, 120);
}

let reparsing = null;
let editQueue = Promise.resolve();

/// Runs edits made in the hex view one after the other, each once the file
/// edited by the previous one is parsed: lengths follow the tree.
function queueEdit(fn) {
  editQueue = editQueue
    .then(async () => {
      if (reparseTimer) {
        clearTimeout(reparseTimer);
        reparseTimer = 0;
        reparsing = reparse();
      }
      await reparsing;
      fn();
    })
    .catch((err) => toast(err.message));
  return editQueue;
}

/// Parses the edited file again, keeping the selected field.
async function reparse() {
  const names = [];
  for (let n = state.selected; n && state.parents.get(n); n = state.parents.get(n)) names.unshift(state.rows.get(n)._entry.name);
  await call({ type: 'data', data: state.file.bytes, name: state.file.name });
  state.hints = null;
  if (!$('hints').hidden) loadHints();
  if (state.ksy.original !== null && mainSpec() === state.ksy.original) await detect(state.format?.id);
  else await runSpec();
  // Where the cursor is now (it moves while typing), not where selecting the
  // field again puts it.
  const cursor = state.cursor;
  let node = state.tree;
  for (const name of names) {
    const kid = node && children(node).find((k) => k.name === name);
    if (!kid) break;
    const row = state.rows.get(node);
    if (row) expand(row);
    node = kid.node;
  }
  if (node && names.length) select(node, true);
  state.cursor = cursor;
  inspect();
  renderHex(false);
  // What is inside may have changed too (slow on large files: when idle).
  clearTimeout(state.rescan);
  state.rescan = setTimeout(scanFile, 400);
  await checkSums();
}

$('undo').addEventListener('click', undo);
document.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === 'z' && !/^(INPUT|TEXTAREA)$/.test(e.target.tagName) && state.undo.length) {
    e.preventDefault();
    undo();
  }
});
$('save-file').addEventListener('click', () => download(state.file.name, state.file.bytes, 'application/octet-stream'));

/// Text encoders for the `str:` types of `tree::Field::ty`.
const ENCODERS = {
  utf8: (s) => new TextEncoder().encode(s),
  ascii: (s) => byteChars(s, 0x7f),
  latin1: (s) => byteChars(s, 0xff),
  iso88591: (s) => byteChars(s, 0xff),
  utf16le: (s) => utf16(s, true),
  utf16be: (s) => utf16(s, false),
};
function byteChars(s, max) {
  return Uint8Array.from(s, (c) => {
    if (c.charCodeAt(0) > max || c.length > 1) throw new Error(`${JSON.stringify(c)} cannot be encoded`);
    return c.charCodeAt(0);
  });
}
function utf16(s, le) {
  const dv = new DataView(new ArrayBuffer(s.length * 2));
  for (let i = 0; i < s.length; i++) dv.setUint16(i * 2, s.charCodeAt(i), le);
  return new Uint8Array(dv.buffer);
}

/// The bytes of `text` as a value of type `ty` (`u4be`, `f8le`, `str:UTF-8`…),
/// replacing `node` in place: same size.
function encodeValue(ty, text, node) {
  const size = node.s[1] - node.s[0];
  let m = /^([us])([1248])(le|be)?$/.exec(ty);
  if (m) {
    const n = Number(m[2]);
    if (n !== size) throw new Error(`the field spans ${size} bytes, not ${n}`);
    let v;
    try {
      v = BigInt(text.trim());
    } catch {
      throw new Error(`not an integer: ${text}`);
    }
    const bits = BigInt(8 * n);
    const [min, max] = m[1] === 's' ? [-(1n << (bits - 1n)), (1n << (bits - 1n)) - 1n] : [0n, (1n << bits) - 1n];
    if (v < min || v > max) throw new Error(`${ty} holds ${min} to ${max}`);
    const u = BigInt.asUintN(8 * n, v);
    const out = new Uint8Array(n);
    for (let i = 0; i < n; i++) out[m[3] === 'be' ? n - 1 - i : i] = Number((u >> BigInt(8 * i)) & 0xffn);
    return out;
  }
  m = /^f([48])(le|be)$/.exec(ty);
  if (m) {
    const n = Number(m[1]);
    const t = text.trim();
    const v = Number(t);
    if (!t || (Number.isNaN(v) && t !== 'NaN')) throw new Error(`not a number: ${text}`);
    if (n !== size) throw new Error(`the field spans ${size} bytes, not ${n}`);
    const dv = new DataView(new ArrayBuffer(n));
    n === 4 ? dv.setFloat32(0, v, m[2] === 'le') : dv.setFloat64(0, v, m[2] === 'le');
    return new Uint8Array(dv.buffer);
  }
  m = /^str:(.+)$/.exec(ty);
  if (m) {
    const encode = ENCODERS[m[1].toLowerCase().replace(/[^a-z0-9]/g, '')];
    if (!encode) throw new Error(`cannot encode ${m[1]} text here: edit its bytes in the hex view`);
    const [now, before] = [encode(text), encode(node.v)];
    if (now.length !== before.length) throw new Error(`the new text must take ${before.length} bytes, as before (${now.length})`);
    return now;
  }
  throw new Error(`cannot edit ${ty}`);
}

// ---------- files inside the file ----------

async function scanFile() {
  const file = state.file;
  const r = await call({ type: 'scan' });
  if (state.file !== file || r.crash) return;
  if (r.stopped_at !== null) toast(`Too much to check: the search for embedded files stopped at 0x${r.stopped_at.toString(16)}`);
  // The file itself is not news, even with data after its end.
  state.found = r.found.filter((f) => !(f.offset === 0 && (f.len === file.bytes.length || f.id === state.format?.id)));
  showFound();
  drawOverview();
}

const size = (n) => (n < 1024 ? `${n} B` : n < 1 << 20 ? `${(n / 1024).toFixed(1)} KB` : `${(n / (1 << 20)).toFixed(1)} MB`);

function showFound() {
  const list = $('found');
  const toggle = $('found-toggle');
  const n = state.found?.length || 0;
  toggle.hidden = !n;
  toggle.textContent = `${n} embedded ${n === 1 ? 'file' : 'files'} ${list.hidden ? '▸' : '▾'}`;
  if (!n) list.hidden = true;
  list.textContent = '';
  for (const f of state.found || []) {
    const item = el('div', 'item' + (f === state.foundSel ? ' on' : ''));
    const what =
      f.id === 'zlib'
        ? `zlib stream → ${size(f.inflated)}`
        : (f.title || `${f.id} stream`) + (f.inflated != null ? ` → ${size(f.inflated)}` : '');
    item.append(el('span', 'off', '0x' + f.offset.toString(16)), el('span', 'id', f.id), el('span', 'what', `${size(f.len)} · ${what}`));
    const open = el('button', '', 'Open');
    open.title = f.inflated != null ? 'Open the inflated data' : 'Open these bytes as a file';
    open.onclick = (e) => {
      e.stopPropagation();
      openFound(f);
    };
    item.append(open);
    item.onclick = () => showFoundAt(f);
    list.append(item);
  }
}

function showFoundAt(f) {
  state.foundSel = f;
  state.gap = null;
  state.foundRange = [f.offset, f.offset + f.len];
  state.cursor = f.offset;
  scrollHexTo(f.offset);
  inspect();
  renderHex(false);
  showFound();
  const d = $('details');
  d.textContent = '';
  d.append(el('b', '', f.id), `  ·  0x${f.offset.toString(16)}–0x${(f.offset + f.len).toString(16)}  ·  ${f.len.toLocaleString()} bytes`);
}

/// Opens what was found as a file of its own (inflated, for streams).
async function openFound(f) {
  let bytes = state.file.bytes.slice(f.offset, f.offset + f.len);
  let format = f.path ? f.id : undefined;
  let ext = f.id;
  if (f.id === 'zlib' || (f.id === 'gzip' && f.inflated != null)) {
    try {
      const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream(f.id === 'zlib' ? 'deflate' : 'gzip'));
      bytes = new Uint8Array(await new Response(stream).arrayBuffer());
    } catch (e) {
      toast(`Cannot inflate: ${e.message}`);
      return;
    }
    format = undefined;
    ext = 'bin';
  }
  const base = state.file.name.replace(/@0x[0-9a-f]+\.[a-z0-9_]+$/, '');
  const name = `${base}@0x${f.offset.toString(16)}.${ext}`;
  const parent = { name: state.file.name, bytes: state.file.bytes, format: state.format?.id };
  $('format').value = '';
  await loadFile(name, bytes, format, parent);
}

// ---------- bookmarks ----------

const MARKS = 'kaitai-rs:marks:';

/// What the bookmarks of a file are kept under: its length and a hash of its
/// bytes (all of them up to 16 MB, else samples), as it was opened.
function fileKey(bytes) {
  let h = 0x811c9dc5;
  const step = bytes.length <= 1 << 24 ? 1 : Math.ceil(bytes.length / (1 << 24));
  for (let i = 0; i < bytes.length; i += step) h = Math.imul(h ^ bytes[i], 0x01000193);
  return `${bytes.length}:${(h >>> 0).toString(16)}`;
}

function loadMarks() {
  state.fileKey = fileKey(state.file.bytes);
  state.markSel = null;
  try {
    const saved = JSON.parse(localStorage.getItem(MARKS + state.fileKey));
    state.marks = Array.isArray(saved) ? saved.filter((m) => m.a < m.b && m.b <= state.file.bytes.length) : [];
  } catch {
    state.marks = [];
  }
  showMarks();
}

function saveMarks() {
  const key = MARKS + state.fileKey;
  try {
    // Offsets of the file as opened: not kept while bytes are inserted or
    // deleted.
    if (!state.undo.some((g) => g.sized)) {
      state.marks.length ? localStorage.setItem(key, JSON.stringify(state.marks)) : localStorage.removeItem(key);
    }
  } catch {
    toast('The browser does not keep the bookmarks (storage is full or off)');
  }
  showMarks();
  renderHex(false);
  drawOverview();
}

/// Names the bytes `a..b`: a new bookmark, or a new name for that range.
function addMark(a, b, name) {
  name = name.trim() || `0x${a.toString(16)}`;
  const same = state.marks.find((m) => m.a === a && m.b === b);
  if (same) same.name = name;
  else state.marks.push({ a, b, name });
  state.marks.sort((x, y) => x.a - y.a || x.b - y.b);
  state.markSel = same || state.marks.find((m) => m.a === a && m.b === b);
  saveMarks();
}

/// Bookmarks after `remove` bytes at `off` replaced with `len` bytes: those
/// after move, those around grow or shrink, those deleted go.
function moveMarks(off, remove, len) {
  const end = off + remove;
  const delta = len - remove;
  const start = (x) => (x <= off ? x : x >= end ? x + delta : off + len);
  const stop = (x) => (x <= off ? x : x >= end ? x + delta : off);
  state.marks = state.marks.map((m) => ({ ...m, a: start(m.a), b: stop(m.b) })).filter((m) => m.a < m.b);
  if (!state.marks.includes(state.markSel)) state.markSel = null;
}

function removeMark(m) {
  state.marks = state.marks.filter((x) => x !== m);
  if (state.markSel === m) state.markSel = null;
  saveMarks();
}

function showMarks() {
  const list = $('marks');
  const toggle = $('marks-toggle');
  const n = state.marks.length;
  toggle.hidden = !n;
  toggle.textContent = `${n} bookmark${n === 1 ? '' : 's'} ${list.hidden ? '▸' : '▾'}`;
  if (!n) list.hidden = true;
  list.textContent = '';
  for (const m of state.marks) {
    const item = el('div', 'item' + (m === state.markSel ? ' on' : ''));
    item.append(el('span', 'off', '0x' + m.a.toString(16)), el('span', 'id', m.name), el('span', 'what', size(m.b - m.a)));
    item.title = `${m.name}: 0x${m.a.toString(16)}–0x${m.b.toString(16)}\nClick: select these bytes (rename with Bookmark, or Add field)`;
    const del = el('button', '', '✕');
    del.title = 'Remove this bookmark';
    del.setAttribute('aria-label', `Remove the bookmark ${m.name}`);
    del.onclick = (e) => {
      e.stopPropagation();
      removeMark(m);
    };
    item.append(del);
    item.onclick = () => selectMark(m);
    list.append(item);
  }
}

/// Selects the bytes of a bookmark, its name ready to rename it or to make
/// a field of them.
function selectMark(m) {
  state.markSel = m;
  state.gap = null;
  state.foundRange = null;
  state.cursor = m.a;
  scrollHexTo(m.a);
  inspect();
  setRange([m.a, m.b - 1]);
  $('nf-name').value = m.name;
  showMarks();
}

$('nf-mark').addEventListener('click', () => {
  if (!state.range) return;
  const [a, b] = state.range;
  addMark(a, b, $('nf-name').value);
  $('marks').hidden = false;
  showMarks();
});
$('marks-toggle').addEventListener('click', () => {
  $('marks').hidden = !$('marks').hidden;
  showMarks();
});

// ---------- hints: leads for bytes no spec describes ----------

async function loadHints() {
  const file = state.file;
  if (!file) return;
  $('hints-toggle').textContent = 'hints…';
  const r = await call({ type: 'hints' });
  if (state.file !== file) return;
  state.hints = r.crash ? { sections: [], looked_at: 0, crash: r.crash } : r;
  showHints();
}

function openHints() {
  $('hints').hidden = false;
  if (state.hints) showHints();
  else loadHints();
}

function showHints() {
  const list = $('hints');
  const r = state.hints;
  const n = r ? r.sections.reduce((a, s) => a + s.hints.length, 0) : null;
  const arrow = list.hidden ? '▸' : '▾';
  $('hints-toggle').textContent = n === null ? `hints ${arrow}` : `${n} hint${n === 1 ? '' : 's'} ${arrow}`;
  list.textContent = '';
  if (!r) return;
  if (r.crash) list.append(el('div', 'note', `Failed: ${r.crash}`));
  else if (!n) list.append(el('div', 'note', 'No lead found: no strings, sizes, offsets nor padding that chance rarely gives.'));
  for (const sec of r.sections) {
    list.append(el('div', 'head', sec.title));
    for (const h of sec.hints) {
      const item = el('div', 'item' + (h === state.hintSel ? ' on' : ''));
      // The offset is in its own column.
      item.append(el('span', 'off', '0x' + h.start.toString(16)), el('span', 'what', h.text.replace(/^0x[0-9a-f]+(\.\.0x[0-9a-f]+)?: /, '')));
      item.title = `${h.text}\nClick: select these bytes (then Add field)`;
      item.onclick = () => selectHint(h);
      list.append(item);
    }
  }
  if (r.looked_at < state.file.bytes.length) list.append(el('div', 'note', `(the first ${size(r.looked_at)} looked at)`));
}

/// Selects the bytes of a hint: the form to make a field of them shows.
function selectHint(h) {
  state.hintSel = h;
  state.gap = null;
  state.foundRange = null;
  state.cursor = h.start;
  scrollHexTo(h.start);
  inspect();
  setRange([h.start, h.end - 1]);
  showHints();
}

$('hints-toggle').addEventListener('click', () => {
  if ($('hints').hidden) openHints();
  else {
    $('hints').hidden = true;
    showHints();
  }
});

$('found-toggle').addEventListener('click', () => {
  $('found').hidden = !$('found').hidden;
  showFound();
});
$('back').addEventListener('click', () => {
  const stack = state.stack;
  const parent = stack.pop();
  if (!parent) return;
  const rest = stack.slice();
  loadFile(parent.name, parent.bytes, parent.format);
  state.stack = rest;
  $('back').hidden = !rest.length;
});

// ---------- overview: coverage and entropy ----------

const ov = $('ov');
let coverage = null; // per byte: 0 undescribed, else the band of its top-level field
let gaps = []; // undescribed ranges
let entropy = null; // per pixel of the canvas, in bits per byte

/// Which bytes the fields describe: the spans of the leaves of the tree.
function computeCoverage() {
  const bytes = state.file?.bytes;
  coverage = null;
  gaps = [];
  if (bytes && state.tree) {
    const n = bytes.length;
    const cov = new Uint8Array(n);
    const spans = [];
    const walk = (node, band) => {
      const kids = children(node);
      if (kids.some((k) => k.node.s && k.node.s[1] > k.node.s[0])) kids.forEach((k) => walk(k.node, band));
      else if (node.s) {
        const [a, b] = [Math.max(0, node.s[0]), Math.min(n, node.s[1])];
        if (a < b) {
          cov.fill(band, a, b);
          spans.push([a, b]);
        }
      }
    };
    const top = children(state.tree);
    if (top.some((k) => k.node.s)) top.forEach((k, i) => walk(k.node, (i % 6) + 1));
    else walk(state.tree, 1);
    // Gaps: between the leaves' spans (not byte by byte: large files).
    spans.sort((x, y) => x[0] - y[0]);
    let end = 0;
    for (const [a, b] of spans) {
      if (a > end) gaps.push([end, a]);
      end = Math.max(end, b);
    }
    if (end < n) gaps.push([end, n]);
    coverage = cov;
  }
  drawOverview();
  buildMap();
}

function computeEntropy(bytes, w) {
  const out = new Float32Array(w);
  const hist = new Uint32Array(256);
  for (let x = 0; x < w; x++) {
    let a = Math.floor((x * bytes.length) / w);
    let b = Math.max(a + 1, Math.floor(((x + 1) * bytes.length) / w));
    // At least 256 bytes per window: entropy of fewer bytes means little.
    if (b - a < 256) {
      const mid = (a + b) >> 1;
      a = Math.max(0, mid - 128);
      b = Math.min(bytes.length, a + 256);
    }
    hist.fill(0);
    for (let i = a; i < b; i++) hist[bytes[i]]++;
    let h = 0;
    for (let k = 0; k < 256; k++) {
      if (hist[k]) {
        const p = hist[k] / (b - a);
        h -= p * Math.log2(p);
      }
    }
    out[x] = h;
  }
  return out;
}

/// Per pixel of a strip `w` wide: 0 if any of its bytes is undescribed, else
/// the band of its first field. Kept until the coverage or the width change:
/// on large files, going through every byte at each drawing is slow.
let covPixels = null;
function coveragePixels(w) {
  if (covPixels?.cov === coverage && covPixels.px.length === w) return covPixels.px;
  const n = coverage.length;
  const px = new Uint8Array(w);
  for (let x = 0; x < w; x++) {
    const a = Math.floor((x * n) / w);
    const b = Math.min(n, Math.max(a + 1, Math.floor(((x + 1) * n) / w)));
    // The first undescribed byte, if any (fill gives a typed array view).
    const sub = coverage.subarray(a, b);
    px[x] = sub.indexOf(0) >= 0 ? 0 : sub[0];
  }
  covPixels = { cov: coverage, px };
  return px;
}

function drawOverview() {
  const bytes = state.file?.bytes;
  $('overview').hidden = !bytes || !bytes.length;
  if ($('overview').hidden) return;
  const dpr = window.devicePixelRatio || 1;
  const w = Math.max(1, Math.round(ov.clientWidth * dpr));
  const h = Math.round(34 * dpr);
  if (ov.width !== w || ov.height !== h) {
    ov.width = w;
    ov.height = h;
    entropy = null;
  }
  if (!entropy || entropy.length !== w) entropy = computeEntropy(bytes, w);
  const css = getComputedStyle(document.documentElement);
  const color = (v) => css.getPropertyValue(v).trim();
  const bands = [1, 2, 3, 4, 5, 6].map((k) => color(`--band-${k}`));
  const g = ov.getContext('2d');
  g.clearRect(0, 0, w, h);
  const covH = Math.round(11 * dpr);
  const n = bytes.length;
  // Coverage lane: the band of the field, dithered where any byte is
  // undescribed (as the landscape).
  g.fillStyle = color('--border');
  g.fillRect(0, 0, w, covH);
  const dot = Math.max(1, Math.round(2 * dpr));
  if (coverage) {
    const px = coveragePixels(w);
    const [panel, error] = [color('--panel'), color('--error')];
    for (let x = 0; x < w; x++) {
      const gap = px[x] === 0;
      g.fillStyle = gap ? panel : bands[px[x] - 1];
      g.fillRect(x, 0, 1, covH);
      if (gap) {
        g.fillStyle = error;
        for (let y = (Math.floor(x / dot) % 2) * dot; y < covH; y += 2 * dot) g.fillRect(x, y, 1, Math.min(dot, covH - y));
      }
    }
  }
  // Files found inside: a line under their bytes.
  g.fillStyle = color('--text');
  for (const f of state.found || []) {
    const x0 = Math.floor((f.offset / n) * w);
    const x1 = Math.max(x0 + dot, Math.floor(((f.offset + f.len) / n) * w));
    g.fillRect(x0, covH + Math.round(dpr), x1 - x0, dot);
  }
  // Bookmarks: a line over their bytes.
  for (const m of state.marks) {
    const x0 = Math.floor((m.a / n) * w);
    const x1 = Math.max(x0 + dot, Math.floor((m.b / n) * w));
    g.fillRect(x0, 0, x1 - x0, dot);
  }
  // Entropy lane: 0 to 8 bits per byte.
  const top = covH + Math.round(4 * dpr);
  const laneH = h - top;
  g.fillStyle = color('--panel');
  g.fillRect(0, top, w, laneH);
  g.fillStyle = color('--entropy');
  for (let x = 0; x < w; x++) {
    const bh = Math.max(1, Math.round((entropy[x] / 8) * laneH));
    g.fillRect(x, h - bh, 1, bh);
  }
  // Stats.
  const undescribed = gaps.reduce((s, [a, b]) => s + b - a, 0);
  $('ov-cov').textContent = coverage
    ? undescribed
      ? `${(100 - (undescribed * 100) / n).toFixed(1)}% described · ${gaps.length.toLocaleString()} undescribed range${gaps.length > 1 ? 's' : ''} (${undescribed.toLocaleString()} B)`
      : 'every byte is described'
    : 'no structure';
  $('ov-next').hidden = !gaps.length;
  viewMarker();
}

/// The part of the file shown in the hex view.
function viewMarker() {
  const bytes = state.file?.bytes;
  const m = $('ov-view');
  if (!bytes || !bytes.length || $('overview').hidden) return;
  const first = Math.floor(hex.scrollTop / ROW_H) * PER_ROW;
  const last = Math.min(bytes.length, Math.ceil((hex.scrollTop + hex.clientHeight) / ROW_H) * PER_ROW);
  const w = ov.clientWidth;
  m.style.left = `${(first / bytes.length) * w}px`;
  m.style.width = `${Math.max(2, ((last - first) / bytes.length) * w)}px`;
}

const ovOffset = (e) => {
  const r = ov.getBoundingClientRect();
  const x = Math.min(Math.max(0, e.clientX - r.left), r.width - 1);
  return [Math.floor((x / r.width) * state.file.bytes.length), x / r.width];
};
ov.addEventListener('mousemove', (e) => {
  if (!state.file) return;
  const [off, f] = ovOffset(e);
  const ent = entropy ? entropy[Math.floor(f * entropy.length)] : 0;
  const what = coverage ? (coverage[off] ? 'described' : 'undescribed') : '';
  ov.title = `0x${off.toString(16)} · ${what} · entropy ${ent.toFixed(2)} bits/byte`;
});
ov.addEventListener('click', (e) => {
  if (!state.file) return;
  const [off] = ovOffset(e);
  state.cursor = off;
  revealByte(off);
  scrollHexTo(off);
  inspect();
  renderHex(false);
});
$('ov-next').addEventListener('click', () => {
  const at = state.cursor ?? -1;
  const next = gaps.find(([a]) => a > at) || gaps[0];
  if (!next) return;
  state.cursor = next[0];
  state.gap = next;
  scrollHexTo(next[0]);
  inspect();
  renderHex(false);
  setDetailsGap(next);
});
function setDetailsGap([a, b]) {
  const d = $('details');
  d.textContent = '';
  d.append(el('b', '', 'undescribed'), `  ·  0x${a.toString(16)}–0x${b.toString(16)}  ·  ${(b - a).toLocaleString()} bytes no field reads`);
}

// ---------- map ----------

/// The file as a map (an icicle chart): offsets across, the tree down, one
/// block per field that has a span. As in the hex view, the fields of the
/// selected struct are colored and bytes no field reads are dithered; blocks
/// too thin to see make dotted runs, one per row. Shown on demand, under the
/// panels; hidden when the page opens.
const mapCanvas = $('map');
const mapFig = $('map-fig');
const mapTip = $('map-tip');
const MAP_ROW = 22;
/// On top: the bar showing the part in view when zoomed (`MAP_TRACK` high),
/// then offsets.
const MAP_TRACK = 12;
const MAP_AXIS = 32;
/// Blocks thinner than this (in pixels) are drawn as runs of small fields.
const MAP_THIN = 2;
/// The ink of a value in the tree, by kind (see `summary`).
const MAP_INK = { str: '--string', struct: '--type', list: '--type', null: '--faint', error: '--error' };
const MAP_HOW = {
  mouse: 'rows: fields inside fields · ctrl + wheel, pinch or + −: zoom · drag: pan · double-click: fit · click, then arrows: walk the tree',
  keys: 'keys: ← → previous, next field · ↑ ↓ parent, first field inside · enter: fit · + −: zoom · 0 or esc: whole file',
};
/// `nodes`: the blocks { node, name, ty, depth, a, b, parent }, tree order;
/// `rows`: them by depth, sorted by start, with `reach`, the longest of each
/// row (to find the first one in view); `gaps` and `gapRows`: undescribed
/// bytes { a, b, depth, parent }, the same way; `v0`, `v1`: the bytes in view.
const map = {
  nodes: [],
  rows: [],
  reach: [],
  gaps: [],
  gapRows: [],
  gapReach: [],
  depth: 0,
  size: 0,
  v0: 0,
  v1: 0,
  hover: null,
  drag: null,
  pinch: null,
  pointers: new Map(),
  anim: 0,
  frame: 0,
  wheelHint: false,
};

function mapShown() {
  return !$('map-panel').hidden;
}

function showMap(on) {
  $('map-on').checked = on;
  $('map-panel').hidden = $('map-split').hidden = !on;
  if (on) buildMap();
}
$('map-on').addEventListener('change', (e) => showMap(e.target.checked));
$('map-close').addEventListener('click', () => showMap(false));

function buildMap() {
  if (!mapShown()) return;
  const size = state.file?.bytes.length ?? 0;
  if (size !== map.size) [map.v0, map.v1] = [0, size];
  map.size = size;
  const nodes = [];
  const gaps = [];
  let deepest = 0;
  const walk = (node, name, ty, depth, parent) => {
    let e = parent;
    if (node.s && node.s[1] > node.s[0] && node.s[0] < size) {
      e = { node, name, ty, depth, a: node.s[0], b: Math.min(node.s[1], size), parent };
      nodes.push(e);
      deepest = Math.max(deepest, depth);
    }
    const kids = children(node).filter((k) => k.node.k !== 'more');
    // What the fields of a struct (or the items of a list) leave out.
    if (e && e.node === node) {
      const spans = kids
        .map((k) => k.node.s)
        .filter((s) => s && s[1] > s[0] && s[0] >= e.a && s[1] <= e.b)
        .sort((x, y) => x[0] - y[0]);
      if (spans.length) {
        let at = e.a;
        for (const [a, b] of spans) {
          if (a > at) gaps.push({ a: at, b: a, depth: depth + 1, parent: e });
          at = Math.max(at, b);
        }
        if (at < e.b) gaps.push({ a: at, b: e.b, depth: depth + 1, parent: e });
      }
    }
    for (const k of kids) walk(k.node, k.name, k.ty, depth + 1, e);
  };
  if (state.tree) walk(state.tree, '', '', 0, null);
  const root = nodes[0];
  if (root && root.node === state.tree) {
    if (root.a > 0) gaps.push({ a: 0, b: root.a, depth: 0, parent: null });
    if (root.b < size) gaps.push({ a: root.b, b: size, depth: 0, parent: null });
  }
  const byDepth = (list) => {
    const rows = Array.from({ length: deepest + 1 }, () => []);
    for (const x of list) rows[x.depth].push(x);
    for (const r of rows) r.sort((x, y) => x.a - y.a);
    return [rows, rows.map((r) => r.reduce((m, x) => Math.max(m, x.b - x.a), 0))];
  };
  Object.assign(map, { nodes, gaps, depth: deepest, hover: null });
  [map.rows, map.reach] = byDepth(nodes);
  [map.gapRows, map.gapReach] = byDepth(gaps);
  paintMap();
}

/// Calls `f` on the items of `row` (sorted by start, none longer than
/// `reach`) that overlap [a, b).
function mapEach(row, reach, a, b, f) {
  let [lo, hi] = [0, row.length];
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (row[m].a < a - reach) lo = m + 1;
    else hi = m;
  }
  for (let i = lo; i < row.length && row[i].a < b; i++) if (row[i].b > a) f(row[i]);
}

/// The text of the node's row in the tree: [name, value] (the root: its type).
function mapLabel(e) {
  if (e.label === undefined) {
    const value = summary(e.node).map((x) => x.textContent).join('');
    e.label = e.name ? [e.name, `: ${value}`] : [value, ''];
  }
  return e.label;
}

/// As `pathOf`, from the map's own parents (rows may not exist yet).
function mapPath(e) {
  const parts = [];
  for (let x = e; x && x.name; x = x.parent) parts.unshift(x.name.startsWith('[') ? x.name : '.' + x.name);
  return parts.join('').replace(/^\./, '') || state.tree?.t || '(root)';
}

const mapHex = (v) => `0x${v.toString(16)}`;

/// Repaints at the next frame: hovering many rows of the tree repaints once.
function drawMap() {
  if (mapShown() && !map.frame) map.frame = requestAnimationFrame(paintMap);
}

function paintMap() {
  cancelAnimationFrame(map.frame);
  map.frame = 0;
  if (!mapShown()) return;
  const size = map.size;
  const span = map.v1 - map.v0;
  const empty = !size || !map.nodes.length;
  $('map-empty').hidden = !empty;
  mapFig.hidden = empty;
  $('map-zoom').disabled = empty || !state.selected?.s;
  $('map-all').disabled = $('map-out').disabled = empty || span >= size;
  $('map-in').disabled = empty || span <= Math.min(size, 16);
  $('map-name').textContent = empty
    ? ''
    : span >= size
      ? `the whole file · ${size.toLocaleString()} bytes`
      : `${mapHex(Math.floor(map.v0))}–${mapHex(Math.ceil(map.v1))} · ${Math.round(span).toLocaleString()} of ${size.toLocaleString()} bytes`;
  if (empty) {
    $('map-empty').textContent = !state.file
      ? 'Open a file to see the map of its fields.'
      : 'No field has a position in the file yet: write a spec, or pick a format.';
    return;
  }
  const dpr = window.devicePixelRatio || 1;
  const W = mapFig.clientWidth;
  const H = MAP_AXIS + (map.depth + 2) * MAP_ROW + 2;
  mapFig.style.height = `${H}px`;
  if (mapCanvas.width !== Math.round(W * dpr) || mapCanvas.height !== Math.round(H * dpr)) {
    mapCanvas.width = Math.round(W * dpr);
    mapCanvas.height = Math.round(H * dpr);
  }
  const css = getComputedStyle(document.documentElement);
  const color = (v) => css.getPropertyValue(v).trim();
  const [text, panel, faint, muted, sel, selText, error, border, block, value] = [
    '--text', '--panel', '--faint', '--muted', '--accent-soft', '--accent-text', '--error', '--border', '--row-hover', '--value',
  ].map(color);
  const inks = Object.fromEntries(Object.entries(MAP_INK).map(([k, v]) => [k, color(v)]));
  const bands = [1, 2, 3, 4, 5, 6].map((k) => color(`--band-${k}`));
  const g = mapCanvas.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, W, H);
  const mono = color('--mono');
  g.font = `12px ${mono}`;
  g.textBaseline = 'middle';
  const cw = g.measureText('0').width;
  const { v0, v1 } = map;
  const X = (o) => ((o - v0) / span) * W;
  const mid = (y) => y + MAP_ROW / 2 - 1;
  // A name in bold, then its value, as in the tree; cut to fit, stuck to
  // the left edge of the view.
  const label = ([head, rest], x0, x1, y, c, c2 = c) => {
    const [a, b] = [Math.max(x0, 0), Math.min(x1, W)];
    let max = Math.floor((b - a - 10) / cw);
    if (max < 2) return;
    const cut = (t) => {
      const out = t.length > max ? t.slice(0, Math.max(0, max - 1)) + '…' : t;
      max -= t.length;
      return out;
    };
    const [h, r] = [cut(head), max > 1 ? cut(rest) : ''];
    g.font = `700 12px ${mono}`;
    g.fillStyle = c;
    g.fillText(h, a + 5, mid(y));
    g.font = `12px ${mono}`;
    g.fillStyle = c2;
    if (r) g.fillText(r, a + 5 + h.length * cw, mid(y));
  };
  // Words on a dithered or dotted run: on a box of their own.
  const boxed = (words, x0, x1, y, c) => {
    const w = Math.min(x1, W) - Math.max(x0, 0);
    if (w < cw * words.length + 16) return;
    g.fillStyle = panel;
    g.fillRect(Math.max(x0, 0) + 3, y + 3, cw * words.length + 4, MAP_ROW - 8);
    label([words, ''], x0, x1, y, c);
  };
  const s = state.selected?.s;
  // Zoomed in: where the view is in the file (the frame of the overview
  // strip), and the selection.
  if (span < size) {
    const xs = (o) => (o / size) * W;
    g.fillStyle = border;
    g.fillRect(0, 6, W, 1);
    if (s) {
      g.fillStyle = muted;
      g.fillRect(xs(s[0]), 3, Math.max(xs(s[1]) - xs(s[0]), 2), 7);
    }
    g.strokeStyle = text;
    g.strokeRect(Math.min(xs(v0), W - 5) + 0.5, 1.5, Math.max(xs(v1) - xs(v0) - 1, 4), 9);
  }
  // Offsets: power-of-two steps, a label every 90 pixels or more.
  const step = Math.max(1, 2 ** Math.ceil(Math.log2(span / Math.max(1, W / 90))));
  g.strokeStyle = border;
  for (let t = Math.ceil(v0 / step) * step; t <= v1; t += step) {
    const x = Math.round(X(t)) + 0.5;
    g.beginPath();
    g.moveTo(x, MAP_AXIS - 5);
    g.lineTo(x, MAP_AXIS);
    g.stroke();
    g.fillStyle = muted;
    if (x < W - 60) g.fillText(mapHex(t), x + 3, (MAP_TRACK + MAP_AXIS) / 2);
  }
  // Guides at the edges of the selection, behind the blocks: where it is,
  // even when too thin to see.
  if (s && X(s[1]) >= 0 && X(s[0]) <= W) {
    const [a, b] = [Math.round(X(s[0])), Math.round(X(s[1]))];
    g.fillStyle = muted;
    g.fillRect(a, MAP_AXIS, 1, H - MAP_AXIS);
    g.fillRect(Math.max(a, b - 1), MAP_AXIS, 1, H - MAP_AXIS);
  }
  const texture = (paint) => {
    const c = document.createElement('canvas');
    c.width = c.height = 4;
    paint(c.getContext('2d'));
    return g.createPattern(c, 'repeat');
  };
  // Undescribed: the dither of the overview. Many small fields: dots.
  const dither = texture((d) => {
    d.fillStyle = panel;
    d.fillRect(0, 0, 4, 4);
    d.fillStyle = error;
    d.fillRect(0, 0, 2, 2);
    d.fillRect(2, 2, 2, 2);
  });
  const dots = texture((d) => {
    d.fillStyle = block;
    d.fillRect(0, 0, 4, 4);
    d.fillStyle = muted;
    d.fillRect(1, 1, 1, 1);
  });
  for (let depth = 0; depth <= map.depth; depth++) {
    const y = MAP_AXIS + depth * MAP_ROW + 1;
    mapEach(map.gapRows[depth], map.gapReach[depth], v0, v1, (gap) => {
      const [x0, x1] = [X(gap.a), X(gap.b)];
      g.fillStyle = dither;
      g.fillRect(x0, y, Math.max(x1 - x0 - 1, 1), MAP_ROW - 2);
      if (map.hover === gap) {
        g.strokeStyle = text;
        g.strokeRect(x0 + 0.5, y + 0.5, Math.max(x1 - x0 - 2, 1), MAP_ROW - 3);
      }
      boxed(`undescribed · ${(gap.b - gap.a).toLocaleString()} B`, x0, x1, y, error);
    });
  }
  // The fields of the selected struct: the colors of the hex view.
  const colored = new Map();
  const n = state.selected;
  if (n && (n.k === 'struct' || n.k === 'list')) {
    let k = 0;
    for (const c of children(n)) if (c.node.s && c.node.s[1] > c.node.s[0]) colored.set(c.node, k++ % 6);
  }
  const chain = new Set();
  for (let x = n; x; x = state.parents.get(x)) chain.add(x);
  for (let depth = 0; depth <= map.depth; depth++) {
    const y = MAP_AXIS + depth * MAP_ROW + 1;
    for (const run of mapThin(depth)) {
      g.fillStyle = dots;
      g.fillRect(run.x0, y, run.x1 - run.x0, MAP_ROW - 2);
      if (map.hover?.thin && map.hover.depth === depth && map.hover.a === run.a) {
        g.strokeStyle = text;
        g.strokeRect(run.x0 + 0.5, y + 0.5, Math.max(run.x1 - run.x0 - 1, 1), MAP_ROW - 3);
      }
      boxed(`${run.n.toLocaleString()} fields`, run.x0, run.x1, y, muted);
    }
    mapEach(map.rows[depth], map.reach[depth], v0, v1, (e) => {
      const [x0, x1] = [X(e.a), X(e.b)];
      const on = e.node === n;
      if (x1 - x0 < MAP_THIN && !on) return;
      const w = Math.max(x1 - x0 - 1, on ? 3 : 1);
      const k = colored.get(e.node);
      g.fillStyle = on ? sel : k === undefined ? block : bands[k];
      g.fillRect(x0, y, w, MAP_ROW - 2);
      if (!on && (map.hover === e || state.hover === e.node.s)) {
        g.strokeStyle = text;
        g.strokeRect(x0 + 0.5, y + 0.5, Math.max(w - 1, 1), MAP_ROW - 3);
      }
      // The structs holding the selection: underlined.
      if (!on && chain.has(e.node)) {
        g.fillStyle = text;
        g.fillRect(x0, y + MAP_ROW - 4, w, 2);
      }
      if (x1 - x0 > 3 * cw) label(mapLabel(e), x0, x1, y, on ? selText : text, on ? selText : (inks[e.node.k] ?? value));
    });
  }
  // Bytes: their values when there is room.
  const y = MAP_AXIS + (map.depth + 1) * MAP_ROW + 1;
  const ppb = W / span;
  if (ppb >= cw * 2 + 6) {
    const bytes = state.file.bytes;
    for (let o = Math.floor(v0); o < Math.min(size, Math.ceil(v1)); o++) {
      const x = X(o);
      const inSel = s && o >= s[0] && o < s[1];
      if (inSel) {
        g.fillStyle = sel;
        g.fillRect(x, y, ppb - 1, MAP_ROW - 2);
      }
      g.fillStyle = inSel ? selText : coverage && !coverage[o] ? error : text;
      g.fillText(bytes[o].toString(16).padStart(2, '0'), x + (ppb - 2 * cw) / 2, mid(y));
    }
  } else {
    const hint = 'zoom in to read the bytes';
    g.fillStyle = panel;
    g.fillRect(0, y, hint.length * cw + 10, MAP_ROW - 2);
    g.fillStyle = faint;
    g.fillText(hint, 5, mid(y));
  }
}

/// The runs of blocks too thin to see in row `depth`, in view: { x0, x1 (in
/// pixels), a, b (offsets), n (how many) }; runs closer than 3 pixels merge.
function mapThin(depth) {
  const W = mapFig.clientWidth;
  const span = map.v1 - map.v0;
  const runs = [];
  let run = null;
  mapEach(map.rows[depth], map.reach[depth], map.v0, map.v1, (e) => {
    const x0 = ((e.a - map.v0) / span) * W;
    const x1 = ((e.b - map.v0) / span) * W;
    if (x1 - x0 >= MAP_THIN || e.node === state.selected) return;
    if (run && x0 <= run.x1 + 3) {
      run.x1 = Math.max(run.x1, x1, run.x0 + 1);
      run.b = Math.max(run.b, e.b);
      run.n++;
    } else {
      run = { x0, x1: Math.max(x1, x0 + 1), a: e.a, b: e.b, n: 1, depth, thin: true };
      runs.push(run);
    }
  });
  return runs;
}

function setMapView(a, b) {
  const size = map.size;
  const span = Math.min(size, Math.max(Math.min(size, 16), b - a));
  a = Math.min(Math.max(0, a), size - span);
  [map.v0, map.v1] = [a, a + span];
  paintMap();
}

function animateMap(a, b) {
  cancelAnimationFrame(map.anim);
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return setMapView(a, b);
  const [f0, f1, t0] = [map.v0, map.v1, performance.now()];
  const frame = (t) => {
    const k = Math.min(1, (t - t0) / 250);
    const e = 1 - (1 - k) ** 3;
    setMapView(f0 + (a - f0) * e, f1 + (b - f1) * e);
    if (k < 1) map.anim = requestAnimationFrame(frame);
  };
  map.anim = requestAnimationFrame(frame);
}

function zoomMap([a, b]) {
  const pad = Math.max(1, (b - a) * 0.04);
  animateMap(a - pad, b + pad);
}

/// Zooms by `k` (< 1: in) around the selection when in view, else the middle.
function zoomMapBy(k) {
  const s = state.selected?.s;
  const at = s && s[1] > map.v0 && s[0] < map.v1 ? (Math.max(s[0], map.v0) + Math.min(s[1], map.v1)) / 2 : (map.v0 + map.v1) / 2;
  const f = (at - map.v0) / (map.v1 - map.v0);
  const span = (map.v1 - map.v0) * k;
  animateMap(at - f * span, at - f * span + span);
}

/// After a selection: brings it into view if it is not, zooming out if needed.
function mapSelected(node) {
  if (!mapShown()) return;
  drawMap();
  const s = node?.s;
  if (!s || s[1] <= s[0] || (s[0] < map.v1 && s[1] > map.v0)) return;
  const span = map.v1 - map.v0;
  if (s[1] - s[0] > span) zoomMap(s);
  else animateMap((s[0] + s[1] - span) / 2, (s[0] + s[1] + span) / 2);
}

const mapOnTrack = (ev) => map.v1 - map.v0 < map.size && ev.clientY - mapCanvas.getBoundingClientRect().top < MAP_TRACK + 4;

/// The block under the pointer: a run of small fields, else the smallest
/// field there at that depth, else the undescribed bytes.
function mapAt(ev) {
  const r = mapCanvas.getBoundingClientRect();
  const depth = Math.floor((ev.clientY - r.top - MAP_AXIS) / MAP_ROW);
  if (depth < 0 || depth > map.depth) return null;
  const px = ev.clientX - r.left;
  const run = mapThin(depth).find((t) => px >= t.x0 - 1 && px <= t.x1 + 1);
  if (run) return run;
  const off = map.v0 + (px / r.width) * (map.v1 - map.v0);
  let best = null;
  mapEach(map.rows[depth], map.reach[depth], off, off + 1e-9, (e) => {
    if (off >= e.a && off < e.b && (!best || e.b - e.a < best.b - best.a)) best = e;
  });
  if (best) return best;
  mapEach(map.gapRows[depth], map.gapReach[depth], off, off + 1e-9, (gap) => (best = gap));
  return best;
}

function showMapTip(t, ev) {
  if (!t) {
    mapTip.hidden = true;
    return;
  }
  mapTip.textContent = '';
  const range = `${mapHex(t.a)}–${mapHex(t.b)} · ${(t.b - t.a).toLocaleString()} byte${t.b - t.a === 1 ? '' : 's'}`;
  if (t.thin) mapTip.append(el('b', '', `${t.n.toLocaleString()} small field${t.n === 1 ? '' : 's'}`), `\n${range}\nclick to zoom in`);
  else if (t.node) {
    const value = summary(t.node).map((x) => x.textContent).join('');
    mapTip.append(el('b', '', mapPath(t)), `\n${value}${t.ty ? ` · ${t.ty.replace(/^str:/, 'str ')}` : ''}\n${range}`);
  } else mapTip.append(el('b', '', 'undescribed'), `\n${range} no field reads`);
  mapTip.hidden = false;
  const r = mapFig.getBoundingClientRect();
  let x = ev.clientX - r.left + 14;
  let y = ev.clientY - r.top + 16;
  if (x + mapTip.offsetWidth > r.width) x = Math.max(0, ev.clientX - r.left - mapTip.offsetWidth - 10);
  if (y + mapTip.offsetHeight > r.height) y = Math.max(0, ev.clientY - r.top - mapTip.offsetHeight - 10);
  mapTip.style.left = `${x}px`;
  mapTip.style.top = `${y}px`;
}

/// Centers the view on the offset under the pointer, on the bar on top.
function mapTrackTo(ev) {
  const r = mapCanvas.getBoundingClientRect();
  const at = ((ev.clientX - r.left) / r.width) * map.size;
  const span = map.v1 - map.v0;
  cancelAnimationFrame(map.anim);
  setMapView(at - span / 2, at + span / 2);
}

function mapPick(t) {
  if (t.thin) return zoomMap([t.a, t.b]);
  if (t.node) return revealNode(t.node);
  // Undescribed bytes: as `next gap`, in the struct leaving them out.
  if (t.parent) revealNode(t.parent.node);
  state.cursor = t.a;
  state.gap = [t.a, t.b];
  scrollHexTo(t.a);
  inspect();
  renderHex(false);
  setDetailsGap(state.gap);
}

function setMapHover(t) {
  if (t === map.hover || (t?.thin && map.hover?.thin && t.a === map.hover.a && t.depth === map.hover.depth)) return;
  map.hover = t;
  setHover(t ? [t.a, t.b] : null);
}

// One pointer drags (or moves the bar on top); two pinch to zoom.
mapCanvas.addEventListener('pointerdown', (ev) => {
  if (ev.button !== 0) return;
  map.pointers.set(ev.pointerId, ev.clientX);
  try {
    mapCanvas.setPointerCapture(ev.pointerId);
  } catch {}
  if (map.pointers.size === 2) {
    const [p, q] = [...map.pointers.values()];
    const r = mapCanvas.getBoundingClientRect();
    const span = map.v1 - map.v0;
    map.pinch = { d: Math.max(1, Math.abs(q - p)), span, at: map.v0 + (((p + q) / 2 - r.left) / r.width) * span };
    map.drag = null;
    mapTip.hidden = true;
    return;
  }
  const track = mapOnTrack(ev);
  if (track) mapTrackTo(ev);
  map.drag = { x: ev.clientX, v0: map.v0, moved: false, track };
});
mapCanvas.addEventListener('pointermove', (ev) => {
  if (map.pointers.has(ev.pointerId)) map.pointers.set(ev.pointerId, ev.clientX);
  const r = mapCanvas.getBoundingClientRect();
  if (map.pinch && map.pointers.size === 2) {
    const [p, q] = [...map.pointers.values()];
    const span = (map.pinch.span * map.pinch.d) / Math.max(1, Math.abs(q - p));
    const f = ((p + q) / 2 - r.left) / r.width;
    setMapView(map.pinch.at - f * span, map.pinch.at - f * span + span);
    return;
  }
  const drag = map.drag;
  const onTrack = !drag && mapOnTrack(ev);
  mapCanvas.style.cursor = drag?.track || onTrack ? 'pointer' : '';
  if (drag?.track) return mapTrackTo(ev);
  if (onTrack) {
    mapTip.hidden = true;
    return setMapHover(null);
  }
  if (drag && (drag.moved || Math.abs(ev.clientX - drag.x) > 3)) {
    drag.moved = true;
    mapCanvas.classList.add('drag');
    mapTip.hidden = true;
    const span = map.v1 - map.v0;
    const a = drag.v0 - ((ev.clientX - drag.x) / r.width) * span;
    setMapView(a, a + span);
    return;
  }
  const t = mapAt(ev);
  setMapHover(t);
  showMapTip(t, ev);
});
const mapRelease = (ev) => {
  map.pointers.delete(ev.pointerId);
  if (map.pinch) {
    if (map.pointers.size < 2) map.pinch = null;
    map.drag = null;
    return;
  }
  const drag = map.drag;
  map.drag = null;
  mapCanvas.classList.remove('drag');
  if (ev.type === 'pointerup' && drag && !drag.moved && !drag.track) {
    const t = mapAt(ev);
    if (t) mapPick(t);
  }
};
mapCanvas.addEventListener('pointerup', mapRelease);
mapCanvas.addEventListener('pointercancel', mapRelease);
mapCanvas.addEventListener('pointerleave', () => {
  mapTip.hidden = true;
  setMapHover(null);
});
mapCanvas.addEventListener('dblclick', (ev) => {
  const t = mapAt(ev);
  if (t) zoomMap([t.a, t.b]);
});
// The wheel scrolls, as everywhere; with Ctrl (or a pinch of the touchpad)
// it zooms, sideways (or with Shift) it pans.
mapCanvas.addEventListener(
  'wheel',
  (ev) => {
    if (!map.size) return;
    const span = map.v1 - map.v0;
    const r = mapCanvas.getBoundingClientRect();
    if (ev.ctrlKey || ev.metaKey) {
      ev.preventDefault();
      cancelAnimationFrame(map.anim);
      const k = (ev.clientX - r.left) / r.width;
      const at = map.v0 + k * span;
      const next = span * Math.exp(ev.deltaY * (ev.deltaMode ? 0.05 : 0.003));
      setMapView(at - k * next, at - k * next + next);
    } else if (ev.shiftKey || Math.abs(ev.deltaX) > Math.abs(ev.deltaY)) {
      if (span >= map.size) return;
      ev.preventDefault();
      cancelAnimationFrame(map.anim);
      const d = ((ev.deltaX || ev.deltaY) / r.width) * span;
      setMapView(map.v0 + d, map.v1 + d);
    } else if (!map.wheelHint) {
      map.wheelHint = true;
      toast('Ctrl + wheel (or pinch) zooms the map');
    }
  },
  { passive: false },
);
mapCanvas.addEventListener('keydown', (ev) => {
  const n = state.selected;
  const parent = n && state.parents.get(n);
  const siblings = parent ? children(parent).map((k) => k.node) : [];
  const go = {
    ArrowUp: () => parent,
    ArrowDown: () => n && children(n).find((k) => k.node.k !== 'more')?.node,
    ArrowLeft: () => siblings[siblings.indexOf(n) - 1],
    ArrowRight: () => siblings[siblings.indexOf(n) + 1],
  }[ev.key];
  if (go) {
    const next = n ? go() : state.tree;
    if (next && next.k !== 'more') revealNode(next);
  } else if (ev.key === 'Enter' && n?.s) zoomMap(n.s);
  else if (ev.key === 'Escape' || ev.key === '0') animateMap(0, map.size);
  else if (ev.key === '+' || ev.key === '=') zoomMapBy(0.5);
  else if (ev.key === '-') zoomMapBy(2);
  else return;
  ev.preventDefault();
});
// The keys, while they work.
mapCanvas.addEventListener('focus', () => ($('map-how').textContent = MAP_HOW.keys));
mapCanvas.addEventListener('blur', () => ($('map-how').textContent = MAP_HOW.mouse));
$('map-how').textContent = MAP_HOW.mouse;
$('map-zoom').addEventListener('click', () => state.selected?.s && zoomMap(state.selected.s));
$('map-all').addEventListener('click', () => animateMap(0, map.size));
$('map-in').addEventListener('click', () => zoomMapBy(0.5));
$('map-out').addEventListener('click', () => zoomMapBy(2));
// Its height: dragged, between a few rows and most of the page.
$('map-split').addEventListener('pointerdown', (e) => {
  const split = $('map-split');
  const panel = $('map-panel');
  const main = document.querySelector('main');
  const [y0, h0] = [e.clientY, panel.getBoundingClientRect().height];
  const max = main.getBoundingClientRect().height - 220;
  split.setPointerCapture(e.pointerId);
  split.classList.add('dragging');
  const move = (ev) => {
    main.style.setProperty('--map-h', `${Math.round(Math.min(max, Math.max(120, h0 - (ev.clientY - y0))))}px`);
    main.style.setProperty('--map-max', 'none');
    renderHex(false);
  };
  const up = () => {
    split.classList.remove('dragging');
    split.removeEventListener('pointermove', move);
    split.removeEventListener('pointerup', up);
  };
  split.addEventListener('pointermove', move);
  split.addEventListener('pointerup', up);
});
const mapResize = new ResizeObserver(() => drawMap());
mapResize.observe($('map-body'));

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
  const at = (i) => i + p.length <= n && p.every((b, j) => bytes[i + j] === b);
  // Candidates by their first byte (indexOf is native: fast on large files),
  // from `from` on, then around.
  const find = () => {
    if (!p.length) return -1;
    if (!backwards) {
      for (const [start, end] of [[Math.max(0, from), n], [0, Math.min(n, Math.max(0, from))]]) {
        for (let i = bytes.indexOf(p[0], start); i >= 0 && i < end; i = bytes.indexOf(p[0], i + 1)) if (at(i)) return i;
      }
    } else {
      for (const [start, end] of [[Math.min(n - 1, from), 0], [n - 1, Math.max(0, from + 1)]]) {
        if (start < 0) continue;
        for (let i = bytes.lastIndexOf(p[0], start); i >= end; i = i > 0 ? bytes.lastIndexOf(p[0], i - 1) : -1) if (at(i)) return i;
      }
    }
    return -1;
  };
  {
    const i = find();
    if (i >= 0) {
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
$('format').addEventListener('change', () => detect());
$('instances').addEventListener('change', () => (state.ksy.original !== null && mainSpec() === state.ksy.original ? detect() : runSpec()));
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

/// A small valid PNG (16x16 gradient, with a text chunk), built here, with
/// data after its end: bytes no field describes, and a GIF to be found.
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
    ...[...'Hidden after the end of the PNG: '].map((c) => c.charCodeAt(0)),
    ...(
      '47494638396101000100800000000000ffffff21f90401000000002c' + '00000000010001000002024401003b'
    ).match(/../g).map((h) => parseInt(h, 16)),
  ]);
}

/// What visitors see first: the sample, showing what the page can do.
async function openSample() {
  const loaded = loadFile('sample.png', samplePng());
  const file = state.file;
  await loaded;
  // Unless something else was opened, selected or edited meanwhile.
  if (state.file !== file || !state.tree || state.format?.id !== 'png' || mainSpec() !== state.ksy.original) return;
  setSpecStatus('ok', 'Sample file: edit this spec, change a value in the structure, or open your own file (nothing is uploaded).');
  $('found').hidden = false;
  showFound();
  const ihdr = children(state.tree).find((k) => k.name === 'ihdr');
  if (!state.selected && state.cursor == null && ihdr) select(ihdr.node, false, false);
}

/// The spec kept by `draft`, without a file.
async function restoreDraft(saved) {
  let original = null;
  if (saved.path.startsWith('/gallery/')) original = (await call({ type: 'source', path: saved.path.slice(9) })) || null;
  if (state.file) return;
  state.ksy = { path: original === null ? '' : saved.path, original };
  setEditor(saved.text);
  $('spec-name').textContent = saved.name || 'saved spec';
  setMode(original === null ? 'custom' : saved.text === original ? 'gallery' : 'live');
  setSpecStatus('', 'Your last spec, kept by this browser: open a file to parse it.');
}

// At startup: the files of one's own first (the parsers need them), then the
// file of `?url=<file>`, nothing with a shared spec (`#ksy=…`), else the last
// spec typed here, else the sample.
loadFiles();
const params = new URLSearchParams(location.search);
const startUrl = params.get('url');
if (startUrl) {
  fetch(startUrl)
    .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`${r.status} ${r.statusText}`))))
    .then((buf) => loadFile(startUrl.split('/').pop(), new Uint8Array(buf)))
    .catch((e) => setStatus(`Cannot open ${startUrl}: ${e.message}`));
} else if (!location.hash.startsWith('#ksy=')) {
  const saved = draft.load();
  if (saved) restoreDraft(saved);
  else openSample();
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
