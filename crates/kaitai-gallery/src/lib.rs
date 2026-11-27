//! Every format of the official Kaitai Struct gallery, compiled by
//! kaitai-rs. Building this crate checks that all of them compile and that
//! the generated Rust code is valid.

include!(concat!(env!("OUT_DIR"), "/gallery.rs"));
