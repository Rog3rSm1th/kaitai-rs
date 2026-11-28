fn main() {
    // Deeply nested formats recurse a lot: 8 MiB of stack instead of 1.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-cdylib-link-arg=-zstack-size=8388608");
    }
}
