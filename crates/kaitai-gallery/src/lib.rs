//! Every format of the official Kaitai Struct gallery, plus every format of
//! the official test suite (modules prefixed with `t_`), compiled by
//! kaitai-rs. Building this crate checks that all of them compile and that
//! the generated Rust code is valid.

/// The custom processors the test-suite formats use (`process: name(args)`).
pub mod custom_processors {
    use kaitai_rt::Result;

    pub fn my_custom_fx(data: &[u8], key: i64, flag: bool, _some_bytes: &[u8]) -> Result<Vec<u8>> {
        let key = if flag { key } else { -key };
        Ok(data.iter().map(|&b| (b as i64 + key) as u8).collect())
    }

    pub fn custom_fx_no_args(data: &[u8]) -> Result<Vec<u8>> {
        Ok([&b"_"[..], data, b"_"].concat())
    }

    pub mod nested {
        pub mod deeply {
            pub fn custom_fx(data: &[u8], _key: i64) -> kaitai_rt::Result<Vec<u8>> {
                super::super::custom_fx_no_args(data)
            }
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/gallery.rs"));
