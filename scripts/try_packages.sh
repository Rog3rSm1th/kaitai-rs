#!/bin/sh
# scripts/try_packages.sh [toolchain]: builds the packages for crates.io, and a
# project that only uses them (build.rs and macro) with that Rust version.
# Uploads nothing.
set -eu
cd "$(dirname "$0")/.."
root=$PWD
rust=${1:-stable}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
crates="kaitai-rt kaitai-ksy kaitai-expr kaitai-codegen kaitai-rs-macros ksc-rs kaitai-lsp"
args=
for c in $crates; do args="$args -p $c"; done
# Cargo writes over existing packages without truncating them.
rm -rf "${CARGO_TARGET_DIR:-target}/package"
# Also builds each one from its package.
cargo +stable package --locked $args ${PACKAGE_ARGS:-}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p "$tmp/pkg" "$tmp/use/src" "$tmp/use/formats"
patch=
for c in $crates; do
  tar xzf "${CARGO_TARGET_DIR:-target}/package/$c-$version.crate" -C "$tmp/pkg"
  for f in LICENSE-MIT LICENSE-APACHE README.md; do
    # A file, with its text: not a dangling link.
    test -f "$tmp/pkg/$c-$version/$f" && test "$(wc -c < "$tmp/pkg/$c-$version/$f")" -gt 100
  done
  patch="$patch
$c = { path = \"$tmp/pkg/$c-$version\" }"
done
cd "$tmp/use"
cp "$root/vendor/kaitai_struct_formats/image/bmp.ksy" formats/bmp.ksy
cp "$root/crates/kaitai-formats/tests/samples/rgb.bmp" .
cat > Cargo.toml <<EOF
[package]
name = "try-packages"
version = "0.0.0"
edition = "2021"
rust-version = "1.77"
[workspace]
[dependencies]
kaitai-rt = "0.1"
kaitai-rs-macros = "0.1"
[build-dependencies]
kaitai-codegen = "0.1"
[patch.crates-io]$patch
EOF
cat > build.rs <<'EOF'
fn main() {
    let opts = kaitai_codegen::Options { write: true, tree: true, ..Default::default() };
    kaitai_codegen::build::compile_with("formats/bmp.ksy", &opts);
}
EOF
cat > src/main.rs <<'EOF'
// Private modules, mostly unused: the generated code must not warn.
#![deny(warnings)]
mod built {
    kaitai_rt::include_ksy!("bmp");
}
mod inplace {
    kaitai_rs_macros::ksy!("formats/bmp.ksy");
}
fn main() {
    let data = std::fs::read("rgb.bmp").unwrap();
    let a = built::Bmp::parse(&data).unwrap();
    let b = inplace::Bmp::parse(&data).unwrap();
    assert_eq!(a.file_hdr.len_file, b.file_hdr.len_file);
    assert_eq!(a.file_hdr.len_file as usize, data.len());
    assert_eq!(a._to_bytes_from(&data).unwrap(), data);
    println!("ok");
}
EOF
# Dependencies that this Rust version supports, as Cargo picks for users; lock
# files of version 4 are newer than old Cargos.
CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo +stable generate-lockfile -q
sed -i 's/^version = 4/version = 3/' Cargo.lock
test "$(CARGO_TARGET_DIR="$tmp/t" cargo "+$rust" run -q --locked)" = ok
echo "packages $version work with Rust $rust"
