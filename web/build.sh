#!/bin/sh
# Builds the WebAssembly module of the viewer into web/.
# Then serve this directory, e.g.: python3 -m http.server -d web 8000
set -e
cd "$(dirname "$0")/.."
nice -n 19 cargo build --release -j "${JOBS:-3}" --target wasm32-unknown-unknown -p kaitai-wasm
cp target/wasm32-unknown-unknown/release/kaitai_wasm.wasm web/
echo "web/kaitai_wasm.wasm: $(wc -c < web/kaitai_wasm.wasm) bytes"
