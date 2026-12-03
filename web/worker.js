// Runs the parsers (kaitai_wasm.wasm) off the main thread.
//
// The page sends the module first: {type: 'module', bytes} (or {type:
// 'module', error}); no reply. It fetches it itself so that the service
// worker serves it offline: Safari does not route a dedicated worker's
// requests through it.
//
// Messages: {type: 'formats'}, {type: 'source', path},
// {type: 'data', data, name} (kept for the next calls),
// {type: 'parse', format, instances} (compiled gallery parsers),
// {type: 'interpret', ksy, path, instances} (.ksy interpreter),
// {type: 'eval', ksy, path, ty, expr, instances} (interpret, with `expr`
// evaluated in the structs of type `ty`),
// {type: 'compile', ksy, path} (the Rust generated for a spec),
// {type: 'complete' | 'hover', ksy, line, col} (help for the editor),
// {type: 'outline', ksy} (where its types and fields are declared),
// {type: 'checksums', format} (those of the data that are wrong),
// {type: 'other', data, message}: `message`, on other data than the file,
// {type: 'scan'} (files and compressed streams inside the data),
// {type: 'hints'} (leads in data no spec describes),
// {type: 'files', files: {name: source}} (the user's .ksy files, importable
// by name; kept for the next calls).
// Replies carry JSON; {crash: message} when the module trapped.
let wasm = null;
let file = null; // {data, name}
let data = null; // [ptr, len] of the file in wasm memory
let files = ''; // the user's files, for kaitai_set_files

/// The module, compiled once (a reload after a crash only instantiates it).
let giveModule;
const given = new Promise((resolve, reject) => (giveModule = (m) => (m.error ? reject(new Error(m.error)) : resolve(m.bytes))));
let module = null;

async function load() {
  module ??= await WebAssembly.compile(await given);
  const instance = await WebAssembly.instantiate(module, {});
  wasm = instance.exports;
  data = file ? put(file.data) : null;
  if (files) withStrings([files], wasm.kaitai_set_files);
}

const enc = new TextEncoder();

function put(bytes) {
  const p = wasm.kaitai_alloc(bytes.length);
  new Uint8Array(wasm.memory.buffer, p, bytes.length).set(bytes);
  return [p, bytes.length];
}

/// Calls `f` with (pointer, length) pairs for `strings`, then reads the result.
function withStrings(strings, f) {
  const ptrs = strings.map((s) => put(enc.encode(s)));
  try {
    f(...ptrs.flat());
  } finally {
    ptrs.forEach(([p, n]) => wasm.kaitai_free(p, n));
  }
  const bytes = new Uint8Array(wasm.memory.buffer, wasm.kaitai_result_ptr(), wasm.kaitai_result_len());
  return new TextDecoder().decode(bytes);
}

let ready = load();

function handle(msg) {
  const inst = msg.instances ? 1 : 0;
  switch (msg.type) {
    case 'formats':
      return withStrings([], () => wasm.kaitai_formats());
    case 'source':
      return JSON.stringify(withStrings([msg.path], wasm.kaitai_source));
    case 'data':
      file = { data: msg.data, name: msg.name };
      if (data) wasm.kaitai_free(...data);
      data = put(msg.data);
      return 'null';
    case 'parse':
      return withStrings([file.name, msg.format], (a, b, c, d) => wasm.kaitai_parse(...data, a, b, c, d, inst));
    case 'complete':
      return withStrings([msg.ksy], (p, n) => wasm.kaitai_complete(p, n, msg.line, msg.col));
    case 'hover':
      return withStrings([msg.ksy], (p, n) => wasm.kaitai_hover(p, n, msg.line, msg.col));
    case 'outline':
      return withStrings([msg.ksy], wasm.kaitai_outline);
    case 'checksums':
      return withStrings([msg.format], (p, n) => wasm.kaitai_checksums(...data, p, n));
    case 'other': {
      const [own, ownFile] = [data, file];
      file = { data: msg.data, name: msg.name };
      data = put(msg.data);
      try {
        return handle(msg.message);
      } finally {
        wasm.kaitai_free(...data);
        [data, file] = [own, ownFile];
      }
    }
    case 'scan':
      return withStrings([], () => wasm.kaitai_scan(...data));
    case 'hints':
      return withStrings([], () => wasm.kaitai_hints(...data));
    case 'compile':
      return withStrings([msg.ksy, msg.path], wasm.kaitai_compile);
    case 'eval':
      return withStrings([msg.ksy, msg.path, msg.ty, msg.expr], (...p) => wasm.kaitai_eval(...p, ...data, inst));
    case 'files':
      files = Object.entries(msg.files)
        .map(([name, src]) => `${name}\0${src}\0`)
        .join('');
      withStrings([files], wasm.kaitai_set_files);
      return 'null';
    case 'interpret':
      return withStrings([msg.ksy, msg.path], (a, b, c, d) => wasm.kaitai_interpret(a, b, c, d, ...data, inst));
  }
  return 'null';
}

self.onmessage = async ({ data: msg }) => {
  if (msg.type === 'module') return giveModule(msg);
  let json;
  try {
    await ready;
    json = handle(msg);
  } catch (e) {
    // A trap (e.g. stack exhaustion) leaves the instance unusable: reload it.
    json = JSON.stringify({ crash: e.message });
    ready = load();
  }
  self.postMessage({ id: msg.id, json });
};
