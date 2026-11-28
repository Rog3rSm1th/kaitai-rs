fn main() {
    // Formats written for these tests.
    kaitai_codegen::build::compile_dir("formats");
    // `_tree` methods (kaitai_rt::tree).
    let tree = kaitai_codegen::Options { tree: true, ..Default::default() };
    kaitai_codegen::build::compile_with("formats/tree/tree.ksy", &tree);
    // Lazy arrays (`Options::lazy`), also written and as trees.
    let lazy = kaitai_codegen::Options { lazy: true, write: true, tree: true, ..Default::default() };
    kaitai_codegen::build::compile_with("formats/lazy/lazy.ksy", &lazy);
    // Cached instances (`Options::cache`).
    let cache = kaitai_codegen::Options { cache: true, ..Default::default() };
    kaitai_codegen::build::compile_with("formats/cache/cache.ksy", &cache);
    // Formats of the official gallery (submodule).
    let gallery = std::path::Path::new("../../vendor/kaitai_struct_formats");
    for f in ["image/png.ksy", "image/gif.ksy", "network/tcp_segment.ksy", "network/udp_datagram.ksy"] {
        kaitai_codegen::build::compile(gallery.join(f));
    }
}
