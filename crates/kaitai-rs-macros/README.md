# kaitai-rs-macros

`ksy!("format.ksy")`: compiles a [Kaitai Struct](https://kaitai.io/) spec in place, without a `build.rs`.

```toml
[dependencies]
kaitai-rt = "0.1"
kaitai-rs-macros = "0.1"
```

```rust,ignore
mod png {
    kaitai_rs_macros::ksy!("formats/png.ksy");
}

let img = png::Png::parse(&data)?;
```

[Documentation](https://github.com/Rog3rSm1th/kaitai-rs/blob/master/docs/usage.md) ·
[Web IDE](https://rog3rsm1th.github.io/kaitai-rs/)

kaitai-rs is an independent project, not affiliated with Kaitai Struct.
Licensed under MIT or Apache-2.0, at your option.
