fn main() {
    let gallery = std::path::Path::new("../../vendor/kaitai_struct_formats");
    let opts = kaitai_codegen::Options { import_paths: vec![gallery.into()], tree: true, ..Default::default() };
    kaitai_codegen::build::compile_with("../kaitai-tests/formats/basic.ksy", &opts);
    for f in ["image/png.ksy", "image/gif.ksy", "network/tcp_segment.ksy"] {
        kaitai_codegen::build::compile_with(gallery.join(f), &opts);
    }
}
