fn main() {
    // Formats written for these tests.
    kaitai_codegen::build::compile_dir("formats");
    // Formats copied verbatim from the official gallery (CC0-1.0).
    kaitai_codegen::build::compile_dir("formats/gallery");
}
