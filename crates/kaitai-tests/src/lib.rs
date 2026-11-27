//! Tests de bout en bout : les `.ksy` de `formats/` sont compilés par
//! `build.rs`, puis parsés dans `tests/`.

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

pub mod exprs {
    kaitai_rt::include_ksy!("exprs");
}

/// Formats de la galerie officielle (CC0-1.0), copiés tels quels.
pub mod tcp_segment {
    kaitai_rt::include_ksy!("tcp_segment");
}

pub mod udp_datagram {
    kaitai_rt::include_ksy!("udp_datagram");
}

pub mod gif {
    kaitai_rt::include_ksy!("gif");
}
