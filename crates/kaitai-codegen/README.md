# kaitai-codegen

A [Kaitai Struct](https://kaitai.io/) compiler for Rust: `.ksy` specs of binary formats, compiled to zero-copy parsers from `build.rs`, without Java. Also an interpreter, for specs known at run time.

```toml
[dependencies]
kaitai-rt = "0.1"

[build-dependencies]
kaitai-codegen = "0.1"
```

```rust,ignore
// build.rs
fn main() {
    kaitai_codegen::build::compile("formats/png.ksy");
}
```

```rust,ignore
// src/main.rs
mod png {
    kaitai_rt::include_ksy!("png");
}

fn main() -> Result<(), kaitai_rt::Error> {
    let data = std::fs::read("image.png").expect("read");
    let img = png::Png::parse(&data)?; // borrows `data`
    println!("{}x{}", img.ihdr.width, img.ihdr.height);
    Ok(())
}
```

[Documentation](https://github.com/Rog3rSm1th/kaitai-rs/blob/master/docs/usage.md) ·
[Web IDE](https://rog3rsm1th.github.io/kaitai-rs/)

kaitai-rs is an independent project, not affiliated with Kaitai Struct.
Licensed under MIT or Apache-2.0, at your option.
