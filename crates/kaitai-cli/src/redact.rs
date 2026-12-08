//! `kaitai redact`: the metadata of a file removed (texts, EXIF with GPS
//! and camera, XMP, comments), whole blocks at a time, into a new file that
//! reads as the old one less those blocks: the image is left as it is.

/// What a format keeps metadata in: blocks of a list, those for which a
/// condition (a Kaitai Struct expression on the block) holds.
pub struct Rule {
    pub format: &'static str,
    /// The list of blocks, as `kaitai get` takes it.
    pub list: &'static str,
    pub cond: &'static str,
    /// What these blocks hold.
    pub what: &'static str,
}

pub const RULES: &[Rule] = &[
    Rule {
        format: "png",
        list: "chunks",
        cond: r#"type_raw == "tEXt" or type_raw == "zTXt" or type_raw == "iTXt""#,
        what: "text (author, comment, software...)",
    },
    Rule { format: "png", list: "chunks", cond: r#"type_raw == "eXIf""#, what: "EXIF (camera, GPS, dates)" },
    Rule { format: "png", list: "chunks", cond: r#"type_raw == "tIME""#, what: "modification time" },
    Rule {
        format: "jpeg",
        list: "segments",
        cond: "marker == marker_enum::app1",
        what: "EXIF or XMP (camera, GPS, dates)",
    },
    Rule {
        format: "jpeg",
        list: "segments",
        cond: "marker == marker_enum::app13",
        what: "IPTC (captions, author, place)",
    },
    Rule { format: "jpeg", list: "segments", cond: "marker == marker_enum::com", what: "comment" },
    Rule {
        format: "gif",
        list: "blocks",
        cond: "block_type == block_type::extension and body.label == extension_label::comment",
        what: "comment",
    },
    Rule {
        format: "webp",
        list: "payload.chunks",
        cond: "name == chunk_names::exif",
        what: "EXIF (camera, GPS, dates)",
    },
    Rule {
        format: "webp",
        list: "payload.chunks",
        cond: "name == chunk_names::xmp or name == chunk_names::xmp_var",
        what: "XMP (author, place, history)",
    },
];

/// The formats redact knows.
pub fn formats() -> Vec<&'static str> {
    let mut out: Vec<&str> = RULES.iter().map(|r| r.format).collect();
    out.dedup();
    out
}
