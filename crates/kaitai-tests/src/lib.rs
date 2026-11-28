//! End-to-end tests: the `.ksy` files of `formats/` are compiled by
//! `build.rs`, then parsed in `tests/`.

pub mod basic {
    kaitai_rt::include_ksy!("basic");
}

pub mod switch {
    kaitai_rt::include_ksy!("switch");
}

pub mod instances {
    kaitai_rt::include_ksy!("instances");
}

pub mod imports {
    kaitai_rt::include_ksy!("imports");
}

pub mod params {
    kaitai_rt::include_ksy!("params");
}

pub mod streams {
    kaitai_rt::include_ksy!("streams");
}

pub mod context {
    kaitai_rt::include_ksy!("context");
}

pub mod dynamic {
    kaitai_rt::include_ksy!("dynamic");
}

pub mod sizes {
    kaitai_rt::include_ksy!("sizes");
}

pub mod valids {
    kaitai_rt::include_ksy!("valids");
}

pub mod lazyctx {
    kaitai_rt::include_ksy!("lazyctx");
}

pub mod realfile_bugs {
    kaitai_rt::include_ksy!("realfile_bugs");
}

pub mod exprs {
    kaitai_rt::include_ksy!("exprs");
}

/// Compiled with `Options::tree`.
pub mod tree {
    kaitai_rt::include_ksy!("tree");
}

/// Compiled with `Options::lazy`.
pub mod lazy {
    kaitai_rt::include_ksy!("lazy");
}

/// Compiled with `Options::cache`.
pub mod cache {
    kaitai_rt::include_ksy!("cache");
}

/// Formats from the official gallery (submodule).
pub mod tcp_segment {
    kaitai_rt::include_ksy!("tcp_segment");
}

pub mod udp_datagram {
    kaitai_rt::include_ksy!("udp_datagram");
}

pub mod gif {
    kaitai_rt::include_ksy!("gif");
}

pub mod png {
    kaitai_rt::include_ksy!("png");
}
