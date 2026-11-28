#!/bin/sh
# Builds the WebAssembly module of the Web IDE into web/ (and a gzipped copy).
# Then serve this directory, e.g.: python3 -m http.server -d web 8000
set -e
cd "$(dirname "$0")/.."
nice -n 19 cargo build --profile wasm -j "${JOBS:-3}" --target wasm32-unknown-unknown -p kaitai-wasm
cp target/wasm32-unknown-unknown/wasm/kaitai_wasm.wasm web/
# Served compressed whatever the server does (see worker.js).
gzip -9 -k -f web/kaitai_wasm.wasm
echo "web/kaitai_wasm.wasm: $(wc -c < web/kaitai_wasm.wasm) bytes, $(wc -c < web/kaitai_wasm.wasm.gz) gzipped"
