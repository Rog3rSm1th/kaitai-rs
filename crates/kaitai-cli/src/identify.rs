//! `kaitai <file>...`: what a file is, in one line, like `file(1)`, with the
//! key facts of its format (size of an image, architecture of a program...).

use kaitai_formats::Format;
use kaitai_rt::tree::{Ctx, Value};

/// What a file was found to be.
pub struct Identity {
    /// Gallery format id, or the kind of a file known by its signature only
    /// (`xz`), or `text`, `empty`, `data`.
    pub id: String,
    /// Human name: `PNG image`.
    pub label: String,
    /// `24×16`, `x86-64`...
    pub facts: Vec<String>,
    /// Known by its first bytes only: no spec describes it.
    pub signature_only: bool,
    /// Parsed by a spec whose signature (if any) it does not have: only the
    /// file name points to that format.
    pub by_extension: bool,
    /// Formats whose signature matches but whose parsing failed: `(id, error)`.
    pub damaged: Vec<(&'static str, String)>,
    /// Files and streams found inside, not at offset 0: `(offset, id)`.
    pub inside: Vec<(usize, &'static str)>,
    /// Bytes looked into for `inside`: less than the file when it is large.
    pub scanned: usize,
}

/// Bytes of a file looked into for files inside it: scanning is much slower
/// than identifying (`kaitai scan` looks at everything).
pub const SCAN_LIMIT: usize = 32 << 20;

/// How to describe the formats people meet most: a name, and facts read from
/// the tree. A fact is a template: `{path}` is replaced by the value at `path`
/// (`a.b[0].c`, `list[field=enum_name]`, `list[field=prefix*]`), `{#path}` by
/// the number of elements, `{path|noun}` by `N noun(s)`, `{path|size}` by a
/// size in bytes. A fact whose values are not all found is left out.
struct Describe {
    id: &'static str,
    label: &'static str,
    /// Some facts come from instances.
    instances: bool,
    facts: &'static [&'static str],
    /// Enum names shown differently.
    names: &'static [(&'static str, &'static str)],
}

const ELF_NAMES: &[(&str, &str)] = &[
    ("relocatable", "relocatable object"),
    ("executable", "executable"),
    ("shared", "shared object"),
    ("core", "core dump"),
    ("x86_64", "x86-64"),
    ("b32", "32-bit"),
    ("b64", "64-bit"),
    ("le", "little-endian"),
    ("be", "big-endian"),
];

const DESCRIBE: &[Describe] = &[
    Describe {
        id: "png",
        label: "PNG image",
        instances: false,
        facts: &["{ihdr.width}×{ihdr.height}", "{ihdr.color_type}, {ihdr.bit_depth}-bit"],
        names: &[("truecolor_alpha", "RGBA"), ("truecolor", "RGB"), ("greyscale_alpha", "grey + alpha")],
    },
    Describe {
        id: "jpeg",
        label: "JPEG image",
        instances: false,
        facts: &[
            "{segments[marker=sof*].data.image_width}×{segments[marker=sof*].data.image_height}",
            "{segments[marker=sof*].data.num_components|component}",
        ],
        names: &[],
    },
    Describe {
        id: "gif",
        label: "GIF image",
        instances: false,
        facts: &[
            "{logical_screen_descriptor.screen_width}×{logical_screen_descriptor.screen_height}",
            "{#blocks[block_type=local_image_descriptor]|frame}",
            "version {hdr.version}",
        ],
        names: &[],
    },
    Describe {
        id: "bmp",
        label: "BMP image",
        instances: false,
        facts: &[
            "{dib_info.header.image_width}×{dib_info.header.image_height_raw}",
            "{dib_info.header.bits_per_pixel}-bit",
        ],
        names: &[],
    },
    Describe { id: "webp", label: "WebP image", instances: false, facts: &[], names: &[] },
    Describe {
        id: "tga",
        label: "TGA image",
        instances: false,
        facts: &["{width}×{height}", "{image_depth}-bit"],
        names: &[],
    },
    Describe {
        id: "ico",
        label: "Windows icon",
        instances: false,
        facts: &["{num_images|image}", "{images[0].width}×{images[0].height}"],
        names: &[],
    },
    Describe {
        id: "elf",
        label: "ELF",
        instances: false,
        facts: &["{bits} {header.e_type}", "{header.machine}"],
        names: ELF_NAMES,
    },
    Describe {
        id: "microsoft_pe",
        label: "Windows PE",
        instances: true,
        facts: &[
            "{pe.coff_hdr.machine}",
            "{pe.optional_hdr.std.format}",
            "{pe.optional_hdr.windows.subsystem}",
            "{pe.coff_hdr.number_of_sections|section}",
        ],
        names: &[
            ("i386", "x86"),
            ("amd64", "x86-64"),
            ("pe32", "32-bit"),
            ("pe32_plus", "64-bit"),
            ("windows_cui", "console"),
            ("windows_gui", "GUI"),
        ],
    },
    Describe {
        id: "java_class",
        label: "Java class",
        instances: false,
        facts: &["class file {version_major}.{version_minor}"],
        names: &[],
    },
    Describe {
        id: "python_pyc_27",
        label: "Python bytecode",
        instances: false,
        facts: &["version {version_magic}"],
        names: &[],
    },
    Describe {
        id: "zip",
        label: "ZIP archive",
        instances: false,
        facts: &["{#sections[section_type=513]|file}"],
        names: &[],
    },
    Describe {
        id: "gzip",
        label: "gzip",
        instances: false,
        facts: &["{name}", "{len_uncompressed|size} uncompressed"],
        names: &[],
    },
    Describe {
        id: "wav",
        label: "WAVE audio",
        instances: true,
        facts: &[
            "{subchunks[chunk_id=fmt].chunk_data.w_format_tag}",
            "{subchunks[chunk_id=fmt].chunk_data.n_samples_per_sec} Hz",
            "{subchunks[chunk_id=fmt].chunk_data.w_bits_per_sample}-bit",
            "{subchunks[chunk_id=fmt].chunk_data.n_channels|channel}",
        ],
        names: &[("pcm", "PCM")],
    },
    Describe { id: "ogg", label: "Ogg", instances: false, facts: &[], names: &[] },
    Describe {
        id: "id3v2_3",
        label: "MP3",
        instances: false,
        facts: &["ID3v2.{tag.header.version_major} tag", "{#tag.frames|frame}"],
        names: &[],
    },
    Describe {
        id: "id3v2_4",
        label: "MP3",
        instances: false,
        facts: &["ID3v2.{tag.header.version_major} tag", "{#tag.frames|frame}"],
        names: &[],
    },
    Describe {
        id: "ttf",
        label: "TrueType font",
        instances: false,
        facts: &["{offset_table.num_tables|table}"],
        names: &[],
    },
    Describe {
        id: "gettext_mo",
        label: "gettext catalog",
        instances: false,
        facts: &["{mo.num_translations|string}"],
        names: &[],
    },
    Describe {
        id: "sqlite3",
        label: "SQLite 3 database",
        instances: false,
        facts: &["{num_pages|page} of {len_page_mod|size}"],
        names: &[],
    },
    Describe {
        id: "icc_4",
        label: "ICC color profile",
        instances: false,
        facts: &["{header.device_class}", "{header.color_space}"],
        names: &[("display_device_profile", "display"), ("rgb", "RGB")],
    },
];

/// Formats no spec of the gallery describes, known by their first bytes:
/// (offset, bytes, id, label).
const SIGNATURES: &[(usize, &[u8], &str, &str)] = &[
    (0, b"\xfd7zXZ\0", "xz", "xz compressed data"),
    (0, b"BZh", "bzip2", "bzip2 compressed data"),
    (0, b"\x28\xb5\x2f\xfd", "zstd", "Zstandard compressed data"),
    (0, b"\x04\x22\x4d\x18", "lz4", "LZ4 compressed data"),
    (0, b"7z\xbc\xaf\x27\x1c", "7z", "7-Zip archive"),
    (257, b"ustar", "tar", "tar archive"),
    (0, b"MSCF\0\0\0\0", "cab", "Microsoft cabinet archive"),
    (0, b"%PDF-", "pdf", "PDF document"),
    (0, b"\0asm", "wasm", "WebAssembly module"),
    (0, b"OTTO", "otf", "OpenType font"),
    (0, b"wOFF", "woff", "WOFF font"),
    (0, b"wOF2", "woff2", "WOFF2 font"),
    (0, b"fLaC", "flac", "FLAC audio"),
    (0, b"\x1a\x45\xdf\xa3", "matroska", "Matroska/WebM video"),
    (0, b"\x0a\x0d\x0d\x0a", "pcapng", "pcapng capture"),
    (0, b"\x1bLua", "luac", "Lua bytecode"),
];

pub struct Options<'a> {
    pub format: Option<&'static Format>,
    pub scan: bool,
    /// File name, for its extension.
    pub name: &'a str,
}

pub fn identify(data: &[u8], opts: &Options) -> Identity {
    let mut id = Identity {
        id: String::new(),
        label: String::new(),
        facts: Vec::new(),
        signature_only: false,
        by_extension: false,
        damaged: Vec::new(),
        inside: Vec::new(),
        scanned: 0,
    };
    if opts.scan {
        let part = &data[..data.len().min(SCAN_LIMIT)];
        id.inside =
            kaitai_formats::scan(part).found.iter().filter(|e| e.offset > 0).map(|e| (e.offset, e.id)).collect();
        id.scanned = part.len();
    }
    let tried = match opts.format {
        Some(f) => vec![f],
        None => {
            let ext = std::path::Path::new(opts.name).extension().map(|e| e.to_string_lossy().to_lowercase());
            kaitai_formats::candidates(ext.as_deref().unwrap_or(""), data)
        }
    };
    let text = !data.is_empty() && std::str::from_utf8(data).is_ok_and(|s| !s.contains('\0'));
    for f in tried {
        let signed = f.matches_signature(data);
        // Text is text, unless a format's signature says otherwise (some
        // specs accept anything, with `.txt` as extension).
        if text && !signed && opts.format.is_none() {
            continue;
        }
        let describe = DESCRIBE.iter().find(|d| d.id == f.id);
        let mut ctx = Ctx {
            instances: describe.is_some_and(|d| d.instances),
            depth: 8,
            max_bytes: 64,
            max_items: 4096,
            ..Ctx::default()
        };
        match (f.parse)(data, &mut ctx) {
            Ok(tree) => {
                // Others sharing its signature (RIFF, ID3...) failed: no matter.
                id.damaged.clear();
                id.id = f.id.to_string();
                id.by_extension = !signed && opts.format.is_none();
                id.label = describe.map_or_else(|| f.title.unwrap_or(f.id).to_string(), |d| d.label.to_string());
                if let Some(d) = describe {
                    id.facts = d.facts.iter().filter_map(|t| fill(t, &tree, d.names)).collect();
                }
                return id;
            }
            // Only a signature makes a failure worth telling.
            Err(e) if signed || opts.format.is_some() => id.damaged.push((f.id, e.to_string())),
            Err(_) => {}
        }
    }
    if let Some(&(_, _, sid, label)) =
        SIGNATURES.iter().find(|(at, sig, _, _)| data.get(*at..).is_some_and(|d| d.starts_with(sig)))
    {
        id.id = sid.to_string();
        id.label = label.to_string();
        id.signature_only = true;
        return id;
    }
    let (kind, label) = match std::str::from_utf8(data) {
        _ if data.is_empty() => ("empty", "empty".to_string()),
        Ok(s) if !s.contains('\0') => {
            let lines = s.lines().count();
            let enc = if s.is_ascii() { "ASCII text" } else { "UTF-8 text" };
            id.facts.push(plural(lines as u128, "line"));
            ("text", enc.to_string())
        }
        _ => ("data", "data".to_string()),
    };
    id.id = kind.to_string();
    id.label = label;
    id
}

/// A fact template filled from the tree, or `None` when a value is missing.
fn fill(template: &str, tree: &Value, names: &[(&str, &str)]) -> Option<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = open + rest[open..].find('}')?;
        let expr = &rest[open + 1..close];
        let (path, filter) = expr.split_once('|').map_or((expr, None), |(p, f)| (p, Some(f)));
        let n = match path.strip_prefix('#') {
            Some(p) => Some(count(tree, p)?),
            None => None,
        };
        let text = match (n, filter) {
            (Some(n), Some(noun)) => plural(n, noun),
            (Some(n), None) => n.to_string(),
            (None, f) => {
                let v = get(tree, path)?;
                match (f, v) {
                    (Some("size"), Value::Int(i)) => size(u64::try_from(*i).ok()?),
                    (Some(noun), Value::Int(i)) => plural(u128::try_from(*i).ok()?, noun),
                    (Some(_), _) => return None,
                    (None, v) => scalar(v, names)?,
                }
            }
        };
        out.push_str(&text);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// `2 frames`, `1 frame`.
fn plural(n: u128, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// `1.2 KiB`.
pub fn size(n: u64) -> String {
    const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
    if n < 1024 {
        return plural(n.into(), "byte");
    }
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", UNITS[unit])
    } else {
        format!("{v:.0} {}", UNITS[unit])
    }
}

/// A value as words, or `None` if it has none (struct, missing...).
fn scalar(v: &Value, names: &[(&str, &str)]) -> Option<String> {
    Some(match v {
        Value::Int(i) => i.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => s.trim_end_matches('\0').to_string(),
        Value::Enum { name: Some(n), .. } => names.iter().find(|(k, _)| k == n).map_or(*n, |(_, v)| *v).to_string(),
        // A value the spec does not know: often a newer version of the format.
        Value::Enum { name: None, value } => format!("{value} (unknown)"),
        Value::Bytes { len, head } if *len == head.len() => {
            let text = std::str::from_utf8(head).ok()?.trim_end_matches('\0');
            if text.is_empty() || text.chars().any(char::is_control) {
                return None;
            }
            text.to_string()
        }
        _ => return None,
    })
}

/// One step of a path: `name`, `name[3]`, `name[field=value]`.
fn step<'a>(v: &'a Value, seg: &str) -> Option<&'a Value> {
    let (name, sel) = match seg.split_once('[') {
        Some((n, s)) => (n, Some(s.strip_suffix(']')?)),
        None => (seg, None),
    };
    let Value::Struct(s) = v else { return None };
    let v = &s.fields.iter().find(|f| f.name == name)?.value;
    match sel {
        None => Some(v),
        Some(sel) => {
            let Value::List(items) = v else { return None };
            match sel.parse::<usize>() {
                Ok(i) => items.get(i).filter(|v| !matches!(v, Value::More(_))),
                Err(_) => items.iter().find(|it| matches(it, sel)),
            }
        }
    }
}

/// Whether a list element has `field=value` (enum name, `prefix*`, or number).
fn matches(item: &Value, sel: &str) -> bool {
    let Some((field, want)) = sel.split_once('=') else { return false };
    let Value::Struct(s) = item else { return false };
    let Some(f) = s.fields.iter().find(|f| f.name == field) else { return false };
    let text = match &f.value {
        Value::Enum { name: Some(n), .. } => n.to_string(),
        Value::Enum { name: None, value } => value.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Str(s) => s.clone(),
        _ => return false,
    };
    match want.strip_suffix('*') {
        Some(prefix) => text.starts_with(prefix),
        None => text == want,
    }
}

fn get<'a>(tree: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(tree, step).filter(|v| !matches!(v, Value::Null | Value::Error(_)))
}

/// Elements of the list at `path`; with a `[field=value]` at its end, those
/// that match.
fn count(tree: &Value, path: &str) -> Option<u128> {
    let (base, sel) = match path.strip_suffix(']').and_then(|p| p.rsplit_once('[')) {
        Some((b, s)) if s.contains('=') => (b, Some(s)),
        _ => (path, None),
    };
    let Value::List(items) = get(tree, base)? else { return None };
    let n = match sel {
        Some(sel) => items.iter().filter(|it| matches(it, sel)).count(),
        None => items.iter().map(|it| if let Value::More(n) = it { *n } else { 1 }).sum(),
    };
    Some(n as u128)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind, Struct};

    fn st(name: &'static str, fields: Vec<(&'static str, Value)>) -> Value {
        Value::Struct(Struct {
            type_name: name,
            span: None,
            fields: fields
                .into_iter()
                .map(|(name, value)| Field { name, kind: FieldKind::Seq, value, span: None, ty: "" })
                .collect(),
        })
    }

    #[test]
    fn fills_templates() {
        let block = |kind| st("b", vec![("kind", Value::Enum { name: Some(kind), value: 1 }), ("w", Value::Int(7))]);
        let tree = st(
            "root",
            vec![
                (
                    "hdr",
                    st("h", vec![("width", Value::Int(24)), ("name", Value::Bytes { len: 3, head: b"a.b".to_vec() })]),
                ),
                ("blocks", Value::List(vec![block("ext"), block("image"), block("image_x"), Value::More(5)])),
                ("mode", Value::Enum { name: Some("rgb"), value: 2 }),
                ("odd", Value::Enum { name: None, value: 9 }),
                ("none", Value::Null),
            ],
        );
        let f = |t| fill(t, &tree, &[("rgb", "RGB")]);
        assert_eq!(f("{hdr.width}×{hdr.width}").as_deref(), Some("24×24"));
        assert_eq!(f("{hdr.name}").as_deref(), Some("a.b"));
        assert_eq!(f("{mode}, {odd}").as_deref(), Some("RGB, 9 (unknown)"));
        assert_eq!(f("{#blocks|block}").as_deref(), Some("8 blocks"));
        assert_eq!(f("{#blocks[kind=image]|frame}").as_deref(), Some("1 frame"));
        assert_eq!(f("{#blocks[kind=image*]}").as_deref(), Some("2"));
        assert_eq!(f("{blocks[kind=ext].w} / {blocks[1].w|size}").as_deref(), Some("7 / 7 bytes"));
        assert_eq!(f("{none}"), None);
        assert_eq!(f("{hdr.nope}"), None);
        assert_eq!(f("{blocks[3].w}"), None);
        assert_eq!(f("{blocks[kind=zzz].w}"), None);
    }

    #[test]
    fn sizes() {
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(1023), "1023 bytes");
        assert_eq!(size(1229), "1.2 KiB");
        assert_eq!(size(50 << 20), "50 MiB");
    }

    #[test]
    fn without_a_spec() {
        let o = Options { format: None, scan: true, name: "x" };
        let id = identify(b"", &o);
        assert_eq!((id.id.as_str(), id.label.as_str()), ("empty", "empty"));
        let id = identify("héllo\nworld\n".as_bytes(), &o);
        assert_eq!((id.label.as_str(), id.facts.join(",").as_str()), ("UTF-8 text", "2 lines"));
        let id = identify(b"one\ntwo", &Options { format: None, scan: false, name: "a.txt" });
        assert_eq!((id.id.as_str(), id.by_extension), ("text", false));
        let id = identify(b"\xfd7zXZ\0\0\x04", &o);
        assert_eq!((id.id.as_str(), id.signature_only), ("xz", true));
        assert_eq!(identify(b"\x00\x01\x02", &o).id, "data");
        // A PNG signature on something else.
        let id = identify(b"\x89PNG\r\n\x1a\n\0\0", &o);
        assert_eq!(id.id, "data");
        assert_eq!(id.damaged.first().map(|d| d.0), Some("png"));
    }
}
