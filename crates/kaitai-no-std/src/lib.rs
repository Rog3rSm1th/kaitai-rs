//! Generated parsers in a `no_std` crate (with `alloc`): building this crate
//! is the check. `kaitai-rt` is used without its `std` feature.
#![no_std]

pub mod basic {
    kaitai_rt::include_ksy!("basic");
}

pub mod png {
    kaitai_rt::include_ksy!("png");
}

pub mod gif {
    kaitai_rt::include_ksy!("gif");
}

pub mod tcp_segment {
    kaitai_rt::include_ksy!("tcp_segment");
}
