#!/bin/sh
# Line coverage of the default test suite (`cargo test`), build scripts
# included: the .ksy compiler mostly runs in them.
# Needs `rustup component add llvm-tools`. Report: target/cov/report.txt
set -e
cd "$(dirname "$0")/.."
bin="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/host: //p')/bin"
out="$PWD/target/cov"
rm -rf "$out/prof" && mkdir -p "$out/prof"
# Binaries of older code would count as not covered.
rm -rf "$out/build/debug/deps"/*kaitai* "$out/build/debug/deps"/*ksc_rs* "$out/build/debug/build"/kaitai-* "$out/build/debug/.fingerprint"/kaitai-* "$out/build/debug/.fingerprint"/ksc-rs-*
export CARGO_TARGET_DIR="$out/build" RUSTFLAGS="-C instrument-coverage" LLVM_PROFILE_FILE="$out/prof/%p-%m.profraw"
# Build scripts only rerun when their inputs change: force them.
find "$out/build" -path '*/build/kaitai-*' -name output -delete 2>/dev/null || true
nice -n 19 cargo test -q -j "${JOBS:-3}" >/dev/null
"$bin/llvm-profdata" merge -sparse "$out"/prof/*.profraw -o "$out/merged.profdata"
objects=$(find "$out/build/debug" -type f -perm -u+x \( -path '*/deps/*' -o -name 'build-script-build' \) ! -name '*.so' ! -name '*.d' | sed 's/^/-object=/')
# shellcheck disable=SC2086
"$bin/llvm-cov" report $objects -instr-profile="$out/merged.profdata" \
    -ignore-filename-regex='(/\.cargo/|/rustc/|/target/|/vendor/|/tests/|build\.rs$)' > "$out/report.txt"
cat "$out/report.txt"
