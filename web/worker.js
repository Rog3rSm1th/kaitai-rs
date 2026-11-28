// Runs the parsers (kaitai_wasm.wasm) off the main thread.
let exports = null;

async function load() {
  const res = await fetch('kaitai_wasm.wasm');
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer(), {});
  exports = instance.exports;
}

function put(bytes) {
  const p = exports.kaitai_alloc(bytes.length);
  new Uint8Array(exports.memory.buffer, p, bytes.length).set(bytes);
  return [p, bytes.length];
}

function result() {
  const bytes = new Uint8Array(exports.memory.buffer, exports.kaitai_result_ptr(), exports.kaitai_result_len());
  return new TextDecoder().decode(bytes);
}

const ready = load();

self.onmessage = async ({ data: msg }) => {
  try {
    await ready;
    if (!exports) await load();
    if (msg.type === 'formats') {
      exports.kaitai_formats();
      self.postMessage({ id: msg.id, json: result() });
      return;
    }
    const enc = new TextEncoder();
    const inputs = [put(msg.data), put(enc.encode(msg.name)), put(enc.encode(msg.format))];
    exports.kaitai_parse(...inputs[0], ...inputs[1], ...inputs[2], msg.instances ? 1 : 0);
    const json = result();
    for (const [p, n] of inputs) exports.kaitai_free(p, n);
    self.postMessage({ id: msg.id, json });
  } catch (e) {
    // A trap (e.g. stack exhaustion) leaves the instance unusable: reload it.
    exports = null;
    self.postMessage({ id: msg.id, json: JSON.stringify({ error: 'parser crashed: ' + e.message, tried: [] }) });
  }
};
