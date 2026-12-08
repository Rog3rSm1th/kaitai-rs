//! The two helps: `kaitai --help` (short, for people), `kaitai <command>
//! --help` (one command), and `kaitai agent` (everything, for AI agents:
//! the command helps, then output formats, conventions and exit codes).
//! The command helps are the one source of both.

/// `kaitai --help`.
pub const MAIN: &str = "\
usage: kaitai [command] <file>... [options]

kaitai tells what files are and what is in them: their structure, field by
field, with the formats it knows (`kaitai formats`) or a .ksy spec you write.

  kaitai photo.png                 what it is, in one line
  kaitai tree photo.png            its structure, field by field
  kaitai hex photo.png             its bytes, named by field
  kaitai get photo.png ihdr.width  one value
  kaitai set photo.png ihdr.width=640 --out new.png   change values, checked
  kaitai compare a.png b.png       what differs, field by field
  kaitai audit photos/             bytes no field reads: hidden data
  kaitai query ~/Pictures --where 'png: ihdr.width > 4000'   files by their values
  kaitai redact photo.jpg --out clean.jpg   metadata removed: EXIF, GPS, comments
  kaitai doc my.ksy > my.md        a spec documented: RFC-style diagrams, tables
  kaitai scan firmware.bin         the files and compressed streams inside it
  kaitai study a.bin b.bin         leads in files of an unknown format
  kaitai -k my.ksy file.bin        read a file with your own spec

other commands: peek, hints, find, diff, check, formats, guide, licenses
  kaitai <command> --help          what a command does, its options, examples
  kaitai guide                     how to study an unknown file, step by step
  kaitai guide ksy                 how to write a .ksy spec

AI agents: `kaitai agent` is the full reference (every command and option,
output formats, exit codes).
";

/// The commands, in the order of `kaitai agent`.
pub const COMMANDS: &[&str] = &[
    "identify", "tree", "get", "set", "compare", "audit", "query", "redact", "hex", "find", "scan", "study", "hints",
    "peek", "diff", "check", "doc", "formats", "guide", "licenses",
];

/// `kaitai <command> --help`; `identify` is `kaitai <file>...`.
pub fn command(name: &str) -> Option<&'static str> {
    Some(match name {
        "identify" => {
            "\
kaitai <file>... [-f <id> | -k <spec>] [--json]
  What each file is: one line per file with its format and key facts, then
  indented lines for what is wrong (a bad checksum, why a file with a known
  signature does not parse) and what is hidden inside.
  -f, --format <id>   use this format instead of detecting it (`kaitai formats`)
  -k, --ksy <spec>    use this .ksy spec: says how much of each file it describes
      --json          print JSON
  kaitai photo.png
  kaitai *.bin
  kaitai -k my.ksy *.bin
"
        }
        "tree" => {
            "\
kaitai tree <file> [-f <id> | -k <spec>] [options]
  The structure of a file, field by field.
      --flat          one line per value: `path = value  [type @offset+size]`
  -i, --instances     also evaluate instances (values computed or read elsewhere)
  -d, --depth <n>     expand nested structs down to depth <n> (default 64)
  -a, --all           every array element, full byte arrays, null fields
  -o, --offsets       the byte range of each field
      --at <n>        the file from offset <n>: a spec or format for a part of it
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print JSON
  kaitai tree photo.png
  kaitai tree --flat -i photo.png
  kaitai tree -f zip --at 0x104 photo.png
"
        }
        "get" => {
            "\
kaitai get <file> <path> [-f <id> | -k <spec>] [options]
  One value. Paths: `ihdr.width`, `chunks.2` (= `chunks[2]`),
  `chunks[type=iend]` (first match), `segments[marker=sof*]` (prefix).
  Quote paths with brackets: shells expand them. A wrong path says which
  fields exist there.
      --raw           write the bytes the value was read from
      --inflate       the same, inflated (zlib, gzip or raw deflate: a zip entry)
      --at <n>        the file from offset <n>
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print JSON
  kaitai get photo.png ihdr.width
  kaitai get --raw photo.png 'chunks[type=idat].body' > idat.bin
"
        }
        "set" => {
            "\
kaitai set <file> <path>=<value>... --out <new> [-f <id> | -k <spec>] [options]
  Values changed, written to a new file: numbers, enums (by number) and
  texts read from the file, encoded as their field is. A text of another
  length moves what follows it, and the length fields measuring it are
  updated (a chunk's length...); a text of fixed size keeps its padding.
  Checksums the format requires (CRCs of PNG, ZIP, gzip, Ogg...) are
  updated. The new file is read again and written only if the
  values set read back and no other field changed (setting a size, count or
  offset would move what it measures: refused). Paths as `get` takes them.
  The structure is checked, not the meaning (a color type that no longer
  matches the pixels).
      --out <new>     the file to write (`-`: stdout); may be <file> itself
      --no-fix        leave checksums and sizes as they are
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print what was done as JSON
  kaitai set photo.png ihdr.width=640 ihdr.height=480 --out new.png
  kaitai set save.dat player.gold=99999 -k save.ksy --out save.dat
"
        }
        "compare" => {
            "\
kaitai compare <a> <b> [-f <id> | -k <spec>] [-i] [--json]
  Two files of one format, field by field: `~ path: old → new`, `+ path`
  (only in b), `- path` (only in a), with the byte range in the file. List
  elements are aligned: a chunk inserted is one `+ chunks[2]: (chunk tEXt)`
  line, not a change of every chunk after it; paths are b's (a's for what
  was removed). b is read with a's format. Byte by byte, for files of an
  unknown format: `kaitai diff`.
  -i, --instances     also compare instances
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print JSON
  kaitai compare old.png new.png
  In git, field by field diffs of binaries (a textconv):
    git config diff.kaitai.textconv 'kaitai tree --flat -i'
    echo '*.png diff=kaitai' >> .gitattributes
"
        }
        "audit" => {
            "\
kaitai audit <file or dir>... [-f <id> | -k <spec>] [-a] [--json]
  The bytes of each file that no field reads, where they are (after the end
  of the format, inside a struct) and what they hold (zeros, text, a file,
  compressed or encrypted data): data appended to a file, a file hidden in
  another, what a format leaves unread. A verdict per file: `clean` (all
  read, or padding), `unread bytes`, `hidden data` (after the end of the
  format, a file inside, or 64 bytes and more that are not padding), `not
  parsed`. Directories are walked.
  -a, --all           also the regions of padding
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print JSON
  kaitai audit photo.png
  kaitai audit --json ~/Pictures
"
        }
        "query" => {
            "\
kaitai query <file or dir>... --where '[FORMAT:] CONDITION' [--show EXPRS] [options]
  The files whose values meet a condition, one per line (directories are
  walked; how many match goes to stderr). The condition is a Kaitai Struct
  expression on the file's tree, instances included: fields by path,
  `and`/`or`/`not`, `== != < <= > >=`, arithmetic, `.size`, `.length`,
  `.first`, `.last`, `.min`, `.max`, `.to_i`, `.to_s`, `_io.size` (the
  file's size). On a list, a field gives that field of every element, and a
  comparison holds if one of them matches: `chunks.type == \"tEXt\"`. An
  enum equals its name and its number; bytes equal a text of the same bytes.
  `png:` before the condition (or -f png) keeps to files of that format,
  without parsing the others.
  -w, --where <cond>  the condition (required)
      --show <exprs>  values to print for each file, separated by commas
  -f, --format <id>   only files of this format
  -k, --ksy <spec>    parse every file with this .ksy spec
      --json          print JSON
  kaitai query photos --where 'png: ihdr.width > 4000' --show 'ihdr.width, ihdr.height'
  kaitai query . -w 'chunks.type == \"tEXt\"'
  kaitai query bin/ -w 'elf: header.machine == machine::x86_64'
"
        }
        "redact" => {
            "\
kaitai redact <file> --out <new> [-f <id>] [-n] [--json]
  The metadata of an image removed, whole blocks at a time, into a new
  file: PNG text chunks (tEXt, zTXt, iTXt), eXIf and tIME; JPEG APP1 (EXIF
  with GPS and camera, XMP), APP13 (IPTC) and comments; GIF comments; WebP
  EXIF and XMP. Sizes and checksums follow. The new file is read again and
  written only if it reads as the old one less those blocks: the image is
  the same. ICC color profiles are kept. A file with no metadata is copied
  as it is (`no metadata found`).
      --out <new>     the file to write (`-`: stdout); may be <file> itself
  -n, --dry-run       say what would be removed, write nothing
  -f, --format <id>   use this format instead of detecting it
      --json          print what was done as JSON
  kaitai redact photo.jpg --out clean.jpg
  kaitai redact -n photo.png
"
        }
        "doc" => {
            "\
kaitai doc <spec.ksy | format id>
  A spec documented in Markdown, on stdout: for each type, its fields drawn
  as in RFCs (32 bits a line, bit fields included; a field of variable size
  is a `/ name (size) /` line, after which offsets are not known), then a
  table of its fields (offset, size, type, notes: magic, enum, repeat, if,
  doc), its instances and its enums. A format id documents the gallery's
  spec of it.
  kaitai doc my.ksy > my.md
  kaitai doc tcp_segment
"
        }
        "hex" => {
            "\
kaitai hex <file> [-f <id> | -k <spec>] [options]
  The bytes, each line named by the field it belongs to; then how much of the
  file the spec describes and the ranges it does not (the gaps).
  -s, --start <n>     from offset <n>
  -l, --length <n>    only <n> bytes
  -a, --all           every line, even inside long fields
      --at <n>        the file from offset <n>
  -f, --format <id>   use this format instead of detecting it
  -k, --ksy <spec>    use this .ksy spec
      --json          print JSON: fields and gaps
  kaitai hex photo.png
  kaitai hex -k my.ksy -s 0x400 -l 64 file.bin
"
        }
        "find" => {
            "\
kaitai find <file> <value> [--bytes] [-a]
  Where a value one knows is stored: a number (every width and byte order,
  floats too), a text (ASCII, UTF-8, UTF-16) or bytes, with the field that
  holds each place when the format is known.
      --bytes         the value is hex bytes: `--bytes '89 50 4e 47'`
  -a, --all           every place, not the first 50
  -f, --format <id>   name the fields with this format
  -k, --ksy <spec>    name the fields with this spec
  kaitai find photo.png 1600
  kaitai find save.dat 'Player One'
"
        }
        "scan" => {
            "\
kaitai scan <file> [-x <dir>] [--json]
  The files (by signature) and zlib/gzip streams inside a file, by offset.
  -x, --extract <dir> write them to <dir> (streams also inflated: OFFSET.inflated)
      --json          print JSON
  kaitai scan firmware.bin
  kaitai scan -x out firmware.bin
"
        }
        "study" => {
            "\
kaitai study <file>... [-a]
  For files of an unknown format, all at once: what they are, what the
  samples share (bytes equal in all, sizes), and the leads in each.
  -a, --all           every lead, not the first ones of each kind
  kaitai study *.sav
"
        }
        "hints" => {
            "\
kaitai hints <file> [-a]
  Leads in raw bytes: strings with their length before them, NUL-terminated
  and UTF-16 strings, xored text, numbers pointing at other leads, the file
  size, padding, compressed or encrypted parts. Leads are guesses: check them.
  -a, --all           every lead
  kaitai hints unknown.bin
"
        }
        "peek" => {
            "\
kaitai peek <file> [-s <n>] [-l <n>]
  Some bytes read every way: integers and floats in both byte orders (and
  which could be an offset or a length), Unix dates, ASCII/UTF-8/UTF-16
  text, one-byte xor keys.
  -s, --start <n>     from offset <n>
  -l, --length <n>    <n> bytes (default 16)
  kaitai peek -s 0x27 -l 8 file.bin
"
        }
        "diff" => {
            "\
kaitai diff <file> <file>... [-s <n>] [-l <n>]
  Samples of one format byte by byte: what is the same in all (magic,
  version), what differs (fields), and the size fields.
  -s, --start <n>     from offset <n>
  -l, --length <n>    <n> bytes (default 256)
  kaitai diff a.sav b.sav c.sav
"
        }
        "check" => {
            "\
kaitai check <spec.ksy>
  The errors and warnings of a spec, as `file:line:column: error: message`,
  or `spec.ksy: ok`.
  kaitai check my.ksy
"
        }
        "formats" => {
            "\
kaitai formats
  The formats kaitai knows: `id  title [.extensions]`.
"
        }
        "guide" => {
            "\
kaitai guide [ksy [topic]]
  `kaitai guide`: how to study a file with these commands, step by step.
  `kaitai guide ksy`: how to write a .ksy spec, in full.
  `kaitai guide ksy <topic>`: one part of it (repeat, switch, instances,
  enums, errors...; words like array, offset or endianness work too).
"
        }
        "licenses" => {
            "\
kaitai licenses
  The license of kaitai and of each format it includes.
"
        }
        "agent" => {
            "\
kaitai agent
  The reference for AI agents: every command and option, what to run when,
  output formats, conventions and exit codes.
"
        }
        _ => return None,
    })
}

/// The options every command takes.
const GLOBAL: &str = "\
options of every command:
      --color <when>  auto (default: when the output is a terminal and NO_COLOR
                      is not set), always or never
  -h, --help          the help of the command
  -V, --version       the version
";

const AGENT_HEAD: &str = "\
kaitai: reference for AI agents

kaitai tells what files are and what is in them, with the formats of the
Kaitai Struct gallery (`kaitai formats`) or a .ksy spec. It never changes
the files it reads; `kaitai set` and `kaitai redact` write the file named by
`--out`.
Everything below is also in `kaitai <command> --help`.
Method: `kaitai guide`. Writing a spec: `kaitai guide ksy [topic]`.

What to run:
  a file of a known format    kaitai FILE, then kaitai tree --flat FILE,
                              kaitai get FILE PATH
  something hidden inside     kaitai scan FILE, then the commands with --at
  where a known value is      kaitai find FILE VALUE
  change values               kaitai set FILE PATH=VALUE... --out NEW
                              (checked: refused if anything else would change)
  what differs between two    kaitai compare A B   (an unknown format:
  files                                             kaitai diff A B)
  hidden or unread data       kaitai audit FILE|DIR..., then kaitai hex -s OFFSET
  files by their values       kaitai query DIR --where 'png: ihdr.width > 4000'
  remove metadata (EXIF, GPS, kaitai redact FILE --out NEW   (-n: only say what)
  document a spec             kaitai doc SPEC.ksy (Markdown, RFC-style diagrams)
  texts, comments)
                              (one command instead of a loop over get)
  an unknown format           kaitai study FILE..., then write a spec and loop:
                                kaitai check SPEC        until `ok`
                                kaitai -k SPEC FILE...   until 100% described
                                kaitai hex -k SPEC FILE  shows the gaps (`not
                                                         described: a..b`)
                                kaitai tree --flat -i -k SPEC FILE
                                                         the values make sense
                                                         (sizes, texts, offsets)

Commands (one per paragraph: usage, what it does, options, examples)

";

const AGENT_TAIL: &str = "
Conventions
  - Options go anywhere after the command; a file named like a command is
    given as a path (`./tree`), and `--` ends the options.
  - Numbers in options: decimal or hex (`1024`, `0x400`). Offsets are printed
    in hex. A range `a..b` excludes b. `@0x30+4`: 4 bytes at 0x30.
  - Without a terminal (a pipe, a program), there is no color: no need for
    `--color never`.
  - Leads (`study`, `hints`, `peek`) are guesses: check them in the bytes and
    in other samples before relying on them.

Output formats
  kaitai FILE...
    FILE  LABEL · FACT · FACT · SIZE         one line per file; LABEL is
                                             `data` when the format is unknown
              not a valid ID: REASON         a known signature, but it does not parse
              wrong CRC of X at 0xOFF (should be ..)
              contains ID at 0xOFF → kaitai scan
              (by extension)                 only the file name points to it
    with -k:  FILE  SPEC · P% described · SIZE
  kaitai tree --flat
    # FILE: FORMAT
    path = value  [type @0xOFF+SIZE]         path as `get` takes it
  kaitai hex (the end)
    N of M bytes described by the spec (P%)
    not described: 0xA..0xB (N bytes), ...
    the last 4 bytes are the CRC-32 (le) of 0x0..0xN
  kaitai find
    FILE: VALUE found N times
    0xOFF: READING at 0xOFF  → in PATH
  kaitai set
    set PATH: OLD → NEW  [@0xOFF+SIZE]
    updated PATH: OLD → NEW (the length of the text)
    updated WHAT at 0xOFF                    a checksum or size made right
    wrote NEW
  kaitai compare
    A → B (FORMAT): N changed, N added, N removed
    ~ PATH: OLD → NEW  [@0xOFF+SIZE]         + PATH: NEW, - PATH: OLD
  kaitai audit
    FILE  FORMAT · P% read by fields · VERDICT
      0xA..0xB  N bytes  PLACE: WHAT         one line per region
    N files: N clean, N hidden data, ...     with several files
  kaitai query
    FILE  FORMAT  EXPR=VALUE...              one line per file that matches
    (stderr) kaitai: N of M FORMAT files match (K files read)
  kaitai redact
    removed PATH: WHAT (BLOCK)  [@0xOFF+SIZE]
    updated WHAT at 0xOFF
    wrote NEW                                or: nothing written (--dry-run)
  kaitai study: sections `== what they are`, `== what they share`, `== leads
    in FILE`, each lead as `0xOFF: what it is`.
  JSON (--json)
    kaitai FILE...: [{file, size, id, label, facts, signature_only,
      by_extension, bad_checksums, errors, inside: [{offset, id}]}]
    kaitai hex: {size, described, fields: [{start, end, path}], gaps: [[start, end]]}
    kaitai scan: {found: [{offset, len, id, inflated}], stopped_at}
    kaitai set: {file, out, set: [{path, old, new, at: [start, end]}],
      lengths: [{path, old, new}], fixed: [{offset, len, what}]}
    kaitai compare: {a, b, format, changed, added, removed, changes: [{path,
      change: changed|added|removed, old, new, old_at, new_at}]} (values as
      `get` prints them, ranges [start, end] or null)
    kaitai query: [{file, format, values: {EXPR: VALUE}}] (the files that
      match; values as `get` prints them)
    kaitai redact: {file, out (null with -n), removed: [{path, what, block,
      at: [start, end]}], bytes_removed, fixed: [{offset, len, what}]}
    kaitai audit: [{file, format, size, read, verdict: clean|unread bytes|
      hidden data|not parsed, error?, regions: [{start, end, place, what,
      padding, suspect}]}]
    kaitai tree / get: a node {\"s\": [start, end] | null, \"k\": kind, ...}; kinds:
      int, float (\"v\": the number as a string), bool, str, bytes (\"v\": hex,
      \"len\"), enum (\"v\": name, \"n\": value), struct (\"t\": type, \"f\": [{\"name\",
      \"kind\", \"ty\", \"node\"}]), list (\"v\": nodes), null, error (\"v\"),
      truncated, context, more (\"v\": elements left out)

Exit codes
  0  done, whatever the answer: a file of no known format (`data`), a value
     found 0 times, a spec describing 60% of a file, files that differ
     (compare), hidden data (audit)
  1  failed: a file that cannot be read, a spec that does not load or has
     errors (`check`), a file the spec or format cannot parse (tree, hex,
     get, compare, set), a path that does not exist (get, set), a value
     that cannot be set (set) or a format redact does not know (nothing is
     written); the reason is on stderr
  2  wrong usage: an unknown option or command, a missing argument
";

/// `kaitai agent`.
pub fn agent() -> String {
    let mut s = String::from(AGENT_HEAD);
    for name in COMMANDS {
        s.push_str(command(name).unwrap_or(""));
        s.push('\n');
    }
    s.push_str(command("agent").unwrap_or(""));
    s.push('\n');
    s.push_str(GLOBAL);
    s.push_str(AGENT_TAIL);
    s
}

/// `kaitai <command> --help`.
pub fn for_command(name: &str) -> String {
    format!("{}\n{GLOBAL}", command(name).unwrap_or(MAIN))
}
