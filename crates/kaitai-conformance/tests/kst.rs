//! Generated from `vendor/kaitai_struct_tests/spec/ks/*.kst` by `build.rs`.
#![allow(non_snake_case, unused_imports, unused_mut, unused_variables, dead_code, clippy::all)]

/// The custom processors of the official test suite (`process: name(args)`),
/// as kaitai-rs expects them: `fn(data, args...) -> Result<Vec<u8>>`, in scope
/// where the generated code is included.
mod custom_processors {
    use kaitai_rt::Result;

    /// Adds `key` (or `-key`) to every byte.
    pub fn my_custom_fx(data: &[u8], key: i64, flag: bool, _some_bytes: &[u8]) -> Result<Vec<u8>> {
        let key = if flag { key } else { -key };
        Ok(data.iter().map(|&b| (b as i64 + key) as u8).collect())
    }

    /// Wraps the data in underscores.
    pub fn custom_fx_no_args(data: &[u8]) -> Result<Vec<u8>> {
        Ok([&b"_"[..], data, b"_"].concat())
    }

    pub mod nested {
        pub mod deeply {
            /// Wraps the data in underscores (the key is unused).
            pub fn custom_fx(data: &[u8], _key: i64) -> kaitai_rt::Result<Vec<u8>> {
                super::super::custom_fx_no_args(data)
            }
        }
    }
}

/// Whether a tree holds a value that could not be read (an instance).
fn has_error(v: &kaitai_rt::tree::Value) -> bool {
    use kaitai_rt::tree::Value;
    match v {
        Value::Error(_) => true,
        Value::Struct(s) => s.fields.iter().any(|f| has_error(&f.value)),
        Value::List(l) => l.iter().any(has_error),
        _ => false,
    }
}

include!(concat!(env!("OUT_DIR"), "/kst_tests.rs"));
