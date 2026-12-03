//! `.ksy` -> Rust compiler.
//!
//! ```ignore
//! let out = kaitai_codegen::compile_str(include_str!("png.ksy"))?;
//! std::fs::write("png.rs", out.code)?;
//! ```
//!
//! The generated code depends on the `kaitai-rt` crate.

pub mod build;
mod diagram;
mod emit;
mod expr;
mod interp;
mod lazy;
mod write;

pub use diagram::{diagram, DiagramFormat};
pub use interp::{interpret, interpret_eval, Interpretation, EVAL};
mod names;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use kaitai_expr::Expr;
use kaitai_ksy::{Attr, TypeSpec, Value};

/// Result of a compilation.
#[derive(Debug, Clone)]
pub struct Output {
    /// Formatted Rust code.
    pub code: String,
    /// Warnings (ignored features...).
    pub warnings: Vec<String>,
    /// Imported files (for `cargo:rerun-if-changed`).
    pub dependencies: Vec<PathBuf>,
    /// Rust name of the root type.
    pub root_type: String,
    /// What the root type describes (for format registries such as the CLI).
    pub info: FormatInfo,
}

/// Metadata of the root type of a compiled format.
#[derive(Debug, Clone, Default)]
pub struct FormatInfo {
    /// `meta/id`.
    pub id: String,
    /// `meta/title`.
    pub title: Option<String>,
    /// `meta/file-extension`.
    pub file_extensions: Vec<String>,
    /// Fixed bytes the format starts with (a leading `contents:`).
    pub signature: Option<Vec<u8>>,
    /// The root type can be parsed from data alone (no parameter).
    pub standalone: bool,
}

/// Compilation options.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Directories searched for absolute imports (`/common/dos_datetime`),
    /// like the `-I` option of the official compiler. Relative imports are
    /// looked up next to the importing file, then in these directories.
    pub import_paths: Vec<PathBuf>,
    /// Files available in memory (path -> contents), looked up before the
    /// file system: imports where there is no file system (WebAssembly).
    pub files: std::collections::BTreeMap<PathBuf, String>,
    /// Also generate a hidden `_tree` method building a generic
    /// `kaitai_rt::tree::Value` (for viewers such as the `kaitai` CLI).
    pub tree: bool,
    /// Cache the instances read from a stream (`pos:`/`io:`): their method
    /// computes the value on the first call and then returns `&T` (a
    /// `std::cell::OnceCell` in the struct). Only values that do not borrow
    /// the input are cached (a cell would make the struct invariant in `'a`),
    /// and not instances taking context arguments.
    pub cache: bool,
    /// Also generate `_write(&self, &mut kaitai_rt::Writer)` and
    /// `_to_bytes()` (serialization). Types that cannot be written get a
    /// `_write` that fails, and a warning.
    pub write: bool,
    /// Also derive `serde::Serialize` on generated types (the crate using
    /// them depends on `serde` with its `derive` feature): fields by name,
    /// enums as their Kaitai name (or number when unknown), switch-ons as
    /// their value; internal fields are skipped.
    pub serde: bool,
    /// Read arrays of fixed-size elements lazily (`kaitai_rt::LazyArray`):
    /// `repeat-expr` fields of a standalone type of static size that no
    /// expression reads. Their elements are parsed by `get(i)`.
    pub lazy: bool,
    /// Generate what the conformance suite (kaitai-conformance) compares
    /// values with.
    #[doc(hidden)]
    pub kst: bool,
}

/// Compilation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

macro_rules! bail {
    ($($t:tt)*) => { return Err($crate::Error(format!($($t)*))) };
}
pub(crate) use bail;

/// Compiles the contents of a `.ksy` file. Imports are only looked up in
/// `Options::import_paths`.
pub fn compile_str(src: &str) -> Result<Output> {
    compile_str_with(src, &Options::default())
}

/// Like [`compile_str`], with options.
pub fn compile_str_with(src: &str, opts: &Options) -> Result<Output> {
    let spec = kaitai_ksy::parse(src).map_err(|e| Error(format!("invalid YAML: {e}")))?;
    compile_spec(spec, None, opts)
}

fn compile_spec(spec: TypeSpec, path: Option<&Path>, opts: &Options) -> Result<Output> {
    let loaded = load_imports(spec, path, opts)?;
    let mut c = Compiler::new(&loaded)?;
    c.tree = opts.tree;
    c.kst = opts.kst;
    c.cache = opts.cache;
    c.write = opts.write;
    c.serde = opts.serde;
    c.lazy = opts.lazy;
    c.run()
}

/// Like [`compile_str_with`], for the contents of the file at `path`:
/// relative imports are resolved next to it, and it is never imported twice.
pub fn compile_str_at(src: &str, path: &Path, opts: &Options) -> Result<Output> {
    let spec = kaitai_ksy::parse(src).map_err(|e| Error(format!("{}: invalid YAML: {e}", path.display())))?;
    compile_spec(spec, Some(path), opts)
}

/// Compiles a `.ksy` file.
pub fn compile_file(path: impl AsRef<Path>) -> Result<Output> {
    compile_file_with(path, &Options::default())
}

/// Like [`compile_file`], with options.
pub fn compile_file_with(path: impl AsRef<Path>, opts: &Options) -> Result<Output> {
    let path = path.as_ref();
    compile_spec(read_spec(path, opts)?, Some(path), opts)
}

fn read_spec(path: &Path, opts: &Options) -> Result<TypeSpec> {
    let src = match opts.files.get(path) {
        Some(s) => s.clone(),
        None => std::fs::read_to_string(path).map_err(|e| Error(format!("cannot read {}: {e}", path.display())))?,
    };
    kaitai_ksy::parse(&src).map_err(|e| Error(format!("{}: invalid YAML: {e}", path.display())))
}

/// A loaded `.ksy` file: the root (index 0), then its imports.
struct Loaded {
    spec: TypeSpec,
    path: Option<PathBuf>,
}

fn resolve_import(imp: &str, dir: Option<&Path>, opts: &Options) -> Result<PathBuf> {
    let file = format!("{}.ksy", imp.trim_start_matches('/'));
    let mut candidates = Vec::new();
    if !imp.starts_with('/') {
        if let Some(d) = dir {
            candidates.push(d.join(&file));
        }
    }
    candidates.extend(opts.import_paths.iter().map(|p| p.join(&file)));
    match candidates.iter().find(|c| opts.files.contains_key(*c) || c.is_file()) {
        Some(c) => Ok(c.clone()),
        None => {
            let tried: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
            if tried.is_empty() {
                bail!("import `{imp}` not found: no import directory configured (Options::import_paths)");
            }
            bail!("import `{imp}` not found (searched: {})", tried.join(", "))
        }
    }
}

/// Names of the types a spec uses but does not define.
fn opaque_type_names(spec: &TypeSpec) -> Vec<String> {
    fn defined(t: &TypeSpec, out: &mut HashSet<String>) {
        for (name, sub) in &t.types {
            out.insert(name.clone());
            defined(sub, out);
        }
    }
    fn used(t: &TypeSpec, out: &mut Vec<String>) {
        let attrs = t.seq.iter().chain(t.instances.values()).chain(t.params.iter());
        for a in attrs {
            match &a.ty {
                Some(Value::String(s)) => out.push(s.clone()),
                Some(Value::Mapping(m)) => {
                    if let Some(Value::Mapping(cases)) = m.get("cases") {
                        out.extend(cases.values().filter_map(Value::as_str).map(str::to_string));
                    }
                }
                _ => {}
            }
        }
        for sub in t.types.values() {
            used(sub, out);
        }
    }
    let mut def = HashSet::new();
    defined(spec, &mut def);
    let mut names = Vec::new();
    used(spec, &mut names);
    let builtin = |n: &str| {
        matches!(n, "str" | "strz" | "bytes" | "bool" | "struct" | "io" | "any")
            || parse_prim(n, &TypeEndian::Fixed(Endian::Le), Endian::Be, "").ok().flatten().is_some()
    };
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let base = n.split('(').next().unwrap_or(&n).trim().trim_end_matches("[]");
        let first = base.split("::").next().unwrap_or(base).to_string();
        if !builtin(&first) && !def.contains(&first) && !out.contains(&first) {
            out.push(first);
        }
    }
    out
}

/// Recursively loads imports (each file only once).
fn load_imports(root: TypeSpec, root_path: Option<&Path>, opts: &Options) -> Result<Vec<Loaded>> {
    let mut seen = HashSet::new();
    if let Some(p) = root_path {
        seen.insert(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    }
    let mut out = vec![Loaded { spec: root, path: root_path.map(Path::to_path_buf) }];
    let mut queue = VecDeque::from([0usize]);
    while let Some(i) = queue.pop_front() {
        let mut imports: Vec<(String, bool)> = out[i]
            .spec
            .meta
            .as_ref()
            .map(|m| m.imports.iter().map(|i| (i.clone(), true)).collect())
            .unwrap_or_default();
        // `ks-opaque-types: true`: types used but not defined come from
        // `<name>.ksy` files found like imports.
        let opaque = out[i].spec.meta.as_ref().and_then(|m| m.extra.get("ks-opaque-types")).and_then(Value::as_bool);
        if opaque == Some(true) {
            imports.extend(opaque_type_names(&out[i].spec).into_iter().map(|n| (n, false)));
        }
        let dir = out[i].path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        for (imp, required) in imports {
            let path = match resolve_import(&imp, dir.as_deref(), opts) {
                Ok(p) => p,
                Err(e) if required => return Err(e),
                // An opaque type without a `.ksy`: reported when it is used.
                Err(_) => continue,
            };
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            if !seen.insert(canon) {
                continue;
            }
            let spec = read_spec(&path, opts)?;
            out.push(Loaded { spec, path: Some(path) });
            queue.push_back(out.len() - 1);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Resolved model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endian {
    Le,
    Be,
}

/// Integer or float read directly by a `Reader` method.
#[derive(Debug, Clone)]
struct Prim {
    /// Rust type (`u16`, `f32`...).
    rust: &'static str,
    /// `Reader` method (`read_u2le`...).
    method: String,
    float: bool,
    /// Computed endianness: the `le` and `be` methods, chosen with `_is_le`.
    dyn_methods: Option<(String, String)>,
}

/// Endianness of a type.
#[derive(Debug, Clone)]
enum TypeEndian {
    None,
    Fixed(Endian),
    /// `endian: {switch-on, cases}` on the type itself.
    Computed {
        on: Expr,
        cases: Vec<(Expr, Endian)>,
    },
    /// Inherited from an enclosing type with a computed endianness: `_is_le`
    /// is passed by the caller.
    Inherited,
}

impl TypeEndian {
    fn is_dynamic(&self) -> bool {
        matches!(self, TypeEndian::Computed { .. } | TypeEndian::Inherited)
    }
}

#[derive(Debug, Clone)]
enum BytesSource {
    /// Not read: an element that is an owned `Vec<u8>` (processed bytes).
    Owned,
    Contents(Vec<u8>),
    Size(Expr),
    Eos,
    Term {
        term: u8,
        include: bool,
        consume: bool,
        eos_error: bool,
    },
    /// A multi-byte terminator (`strz` in UTF-16: two zero bytes).
    TermMulti {
        term: Vec<u8>,
        include: bool,
        consume: bool,
        eos_error: bool,
    },
}

#[derive(Debug, Clone)]
struct BytesSpec {
    source: BytesSource,
    pad_right: Option<u8>,
    /// Terminator applied after a fixed-size read.
    terminate: Option<(u8, bool)>,
    /// Width of the terminator in bytes (2 for UTF-16 strings).
    term_width: u8,
}

#[derive(Debug, Clone)]
enum UserSize {
    Size(Expr),
    Eos,
    /// Any byte read (terminator, padding...): the substream is its result.
    Bytes(BytesSpec),
}

#[derive(Debug, Clone)]
enum ElemTy {
    Prim(Prim),
    /// `bN`: width and bit order.
    Bits(u32, Endian),
    Bytes(BytesSpec),
    Str(BytesSpec, Enc),
    User {
        id: usize,
        size: Option<UserSize>,
        args: Vec<Expr>,
        /// Stored as `Box<T>` to break a recursive type (see `box_recursion`).
        boxed: bool,
    },
    Enum {
        src: Box<ElemTy>,
        id: usize,
    },
    /// `type: { switch-on: ..., cases: ... }`, index into `Compiler::switches`.
    Switch(usize),
    /// A stream (`kaitai_rt::Reader`); only used by implicit parameters such
    /// as `_parent.x._io`, never read from the input.
    Stream,
}

impl ElemTy {
    /// A computed number (`i64` or `f64`), not read from the stream.
    fn num(float: bool) -> Self {
        ElemTy::Prim(Prim { rust: if float { "f64" } else { "i64" }, method: String::new(), float, dyn_methods: None })
    }

    /// User type `id`, without size or arguments.
    fn user(id: usize) -> Self {
        ElemTy::User { id, size: None, args: Vec::new(), boxed: false }
    }
}

/// What a `switch-on` produces when no case matches.
#[derive(Debug, Clone, Copy)]
enum SwitchFallback {
    /// The `_` case (variant index).
    Default(usize),
    /// No `_` but a known size: raw bytes.
    Raw,
    /// Neither `_` nor a size: nothing is read.
    Unmatched,
}

struct SwitchInfo {
    /// Type owning the `switch-on` field.
    owner: usize,
    rust_name: String,
    label: String,
    on: Expr,
    /// (key, variant index)
    arms: Vec<(Expr, usize)>,
    /// (variant name, element type)
    variants: Vec<(String, ElemTy)>,
    fallback: SwitchFallback,
    size: Option<UserSize>,
    needs_lt: bool,
}

/// `process:` applied to the raw bytes of a field.
#[derive(Debug, Clone)]
enum Process {
    Zlib,
    Xor(Expr),
    /// Rotate left (`ror(n)` is stored as a negated left rotation).
    Rol {
        amount: Expr,
        right: bool,
    },
    /// A user-provided function: `path(data, args...) -> Result<Vec<u8>>`.
    Custom {
        path: Vec<String>,
        args: Vec<Expr>,
    },
}

/// A `valid:` constraint.
#[derive(Debug, Clone)]
enum Valid {
    /// A boolean expression over `_` (eq, min, max, any-of and expr forms).
    Expr(Expr),
    /// `in-enum: true`: the value is one of the enum's variants.
    InEnum,
}

/// Types `name` is cast to in `e` (`name.as<T>`).
fn casts_of(e: &Expr, name: &str, out: &mut Vec<String>) {
    let mut sub = |x: &Expr| casts_of(x, name, out);
    match e {
        Expr::Cast { e: inner, ty } => {
            if matches!(&**inner, Expr::Name(n) if n == name) {
                out.push(ty.clone());
            }
            casts_of(inner, name, out);
        }
        Expr::Unary { e, .. } | Expr::Attr { e, .. } => sub(e),
        Expr::Binary { l, r, .. } => {
            sub(l);
            sub(r);
        }
        Expr::Ternary { cond, then, else_ } => {
            sub(cond);
            sub(then);
            sub(else_);
        }
        Expr::Call { e, args, .. } => {
            sub(e);
            args.iter().for_each(&mut sub);
        }
        Expr::Index { e, idx } => {
            sub(e);
            sub(idx);
        }
        Expr::Array(items) => items.iter().for_each(&mut sub),
        _ => {}
    }
}

/// Replaces every `Name(from)` with `Name(to)` (`to` is `_` for a field
/// referring to itself in its own `valid:`).
fn rename(e: &Expr, from: &str, to: &str) -> Expr {
    let r = |e: &Expr| Box::new(rename(e, from, to));
    match e {
        Expr::Name(n) if n == from => Expr::Name(to.to_string()),
        Expr::Unary { op, e } => Expr::Unary { op: *op, e: r(e) },
        Expr::Binary { op, l, r: rhs } => Expr::Binary { op: *op, l: r(l), r: r(rhs) },
        Expr::Ternary { cond, then, else_ } => Expr::Ternary { cond: r(cond), then: r(then), else_: r(else_) },
        Expr::Attr { e, name } => Expr::Attr { e: r(e), name: name.clone() },
        Expr::Call { e, name, args } => {
            Expr::Call { e: r(e), name: name.clone(), args: args.iter().map(|a| rename(a, from, to)).collect() }
        }
        Expr::Index { e, idx } => Expr::Index { e: r(e), idx: r(idx) },
        Expr::Array(items) => Expr::Array(items.iter().map(|a| rename(a, from, to)).collect()),
        Expr::Cast { e, ty } => Expr::Cast { e: r(e), ty: ty.clone() },
        other => other.clone(),
    }
}

/// `valid:` -> constraints.
fn parse_valid(v: &Value, what: &str) -> Result<Vec<Valid>> {
    let it = || Box::new(Expr::Name("_".into()));
    let cmp = |op: kaitai_expr::BinOp, v: &Value| -> Result<Valid> {
        let r = parse_expr(&value_expr(v, what)?, what)?;
        Ok(Valid::Expr(Expr::Binary { op, l: it(), r: Box::new(r) }))
    };
    use kaitai_expr::BinOp;
    let Value::Mapping(m) = v else { return Ok(vec![cmp(BinOp::Eq, v)?]) };
    let mut out = Vec::new();
    for (k, v) in m {
        match k.as_str() {
            Some("eq") => out.push(cmp(BinOp::Eq, v)?),
            Some("min") => out.push(cmp(BinOp::Ge, v)?),
            Some("max") => out.push(cmp(BinOp::Le, v)?),
            Some("expr") => out.push(Valid::Expr(parse_expr(&value_expr(v, what)?, what)?)),
            Some("in-enum") if v.as_bool() == Some(true) => out.push(Valid::InEnum),
            Some("any-of") => {
                let Value::Sequence(items) = v else { bail!("{what}: `valid/any-of` must be a list") };
                let mut alts = items.iter().map(|i| match cmp(BinOp::Eq, i)? {
                    Valid::Expr(e) => Ok(e),
                    Valid::InEnum => unreachable!(),
                });
                let Some(first) = alts.next() else { bail!("{what}: empty `valid/any-of`") };
                let any = alts.try_fold(first?, |acc, e| -> Result<Expr> {
                    Ok(Expr::Binary { op: BinOp::Or, l: Box::new(acc), r: Box::new(e?) })
                })?;
                out.push(Valid::Expr(any));
            }
            _ => bail!("{what}: unsupported `valid` key {k:?}"),
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Repeat {
    None,
    Expr(Expr),
    Eos,
    Until(Expr),
}

#[derive(Debug, Clone)]
enum InstKind {
    /// `value:`: pure expression, optionally converted to an enum, optionally
    /// conditional (`if:`).
    Value { expr: Expr, enum_id: Option<usize>, cond: Option<Expr> },
    /// A field read lazily, from the type's stream or from `io:`, at `pos:`
    /// or at the stream's current position.
    Parse { field: Box<Field>, pos: Option<Expr>, io: Option<Expr> },
}

#[derive(Debug, Clone)]
struct Instance {
    ks_id: String,
    doc: Option<String>,
    kind: InstKind,
}

/// An implicit parameter standing for `_parent.a.b` or `_root.a.b`: the
/// caller evaluates the value in its own context and passes it down.
#[derive(Debug, Clone)]
struct CtxParam {
    /// The chain as written, e.g. `_parent.a.b` (identity of the parameter).
    key: String,
    /// True for `_root....`, false for `_parent....`.
    root: bool,
    /// The chain without its first segment (`a.b`).
    rest: Expr,
    field: Field,
    kind: CtxKind,
    /// Used while parsing (not only by instance methods).
    parse_use: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CtxKind {
    /// A scalar passed to `_read` and stored in the struct.
    Stored,
    /// A reference passed to `_read`, valid while parsing only.
    Ref,
    /// A reference passed to the instance methods (`lazy_args`).
    MethodArg,
}

impl Field {
    /// Scalars are copied into implicit parameters; anything else is passed
    /// by reference.
    fn is_scalar(&self) -> bool {
        matches!(self.repeat, Repeat::None)
            && matches!(
                self.elem,
                ElemTy::Prim(_)
                    | ElemTy::Bits(..)
                    | ElemTy::Str(..)
                    | ElemTy::Bytes(_)
                    | ElemTy::Stream
                    | ElemTy::Enum { .. }
            )
    }
}

impl Compiler<'_> {
    /// `tree::Field::ty`: how a scalar field is encoded, for editors
    /// (empty for anything else).
    fn edit_type(&self, f: &Field) -> String {
        // Under `if:`, a value that is there is encoded as any other.
        if f.param || f.process.is_some() || !matches!(f.repeat, Repeat::None) {
            return String::new();
        }
        let mut e = &f.elem;
        if let ElemTy::Enum { src, .. } = e {
            e = src;
        }
        match e {
            ElemTy::Prim(p) if p.dyn_methods.is_none() && !p.method.is_empty() => {
                p.method.trim_start_matches("read_").to_string()
            }
            ElemTy::Bits(n, Endian::Le) => format!("b{n}le"),
            ElemTy::Bits(n, _) => format!("b{n}"),
            ElemTy::Str(_, enc) => format!(
                "str:{}",
                match enc {
                    Enc::Utf8 => "UTF-8",
                    Enc::Ascii => "ASCII",
                    Enc::Decoded(e) | Enc::Label(e) => e,
                }
            ),
            _ => String::new(),
        }
    }
}

/// Type of a value of `Compiler::io_values`.
#[derive(Debug, Clone, Copy)]
enum IoValue {
    /// Also enums.
    Int,
    Float,
    Bool,
}

impl IoValue {
    fn rust(self) -> proc_macro2::TokenStream {
        match self {
            IoValue::Int => quote::quote!(i64),
            IoValue::Float => quote::quote!(f64),
            IoValue::Bool => quote::quote!(bool),
        }
    }
}

#[derive(Debug, Clone)]
struct Field {
    ks_id: String,
    /// A type parameter (`params:`): passed to `read` instead of being read.
    param: bool,
    /// `process:`: the field stores the processed bytes (`Vec<u8>`); for a
    /// user type, a method of the same name parses them on demand.
    process: Option<Process>,
    /// `valid:`, checked on each element right after it is read.
    valid: Vec<Valid>,
    /// `parent:`: what the parsed type sees as `_parent`.
    parent: Option<Expr>,
    doc: Option<String>,
    elem: ElemTy,
    repeat: Repeat,
    cond: Option<Expr>,
    /// Read lazily (`Options::lazy`): a `kaitai_rt::LazyArray`.
    lazy: bool,
}

struct TypeInfo<'s> {
    spec: &'s TypeSpec,
    /// `meta/id` of the file defining this type.
    ns: String,
    /// Path from the root (empty for the root itself).
    path: Vec<String>,
    rust_name: String,
    parent: Option<usize>,
    endian: TypeEndian,
    encoding: Option<String>,
    bit_endian: Endian,
    children: IndexMap<String, usize>,
    enums: IndexMap<String, usize>,
    fields: Vec<Field>,
    instances: Vec<Instance>,
    /// The type keeps its stream (`_io`) and the root stream: needed by its
    /// instances, or because an expression reads `x._io` on it.
    stores_io: bool,
    needs_lt: bool,
}

impl TypeInfo<'_> {
    fn has_io(&self) -> bool {
        self.stores_io
    }
}

struct EnumInfo {
    rust_name: String,
    doc_path: String,
    /// (value, variant name, doc, Kaitai identifier)
    variants: Vec<(i64, String, Option<String>, String)>,
}

struct Compiler<'s> {
    root_id: String,
    /// Root type of each file (`meta/id` -> type), imports included.
    roots: IndexMap<String, usize>,
    dependencies: Vec<PathBuf>,
    title: Option<String>,
    types: Vec<TypeInfo<'s>>,
    enums: Vec<EnumInfo>,
    switches: Vec<SwitchInfo>,
    /// Types whose `_io` is read by an expression (filled during emission).
    io_needed: RefCell<HashSet<usize>>,
    /// Implicit `_parent`/`_root` parameters of each type (filled during emission).
    ctx_params: RefCell<Vec<Vec<CtxParam>>>,
    /// `_parent`/`_root` values the instance methods of each type receive as
    /// arguments (filled during emission).
    lazy_args: RefCell<Vec<Vec<CtxParam>>>,
    /// Set during emission when a signature changed in a way that needs
    /// another pass.
    retry: Cell<bool>,
    /// `pos:` instances evaluated while parsing their type: computed once and
    /// stored (Kaitai's instance cache), as (type, instance).
    cached: RefCell<BTreeSet<(usize, String)>>,
    /// Value instances depending on the stream (`_io.pos`…) evaluated while
    /// parsing their type: computed once and stored, like `cached`.
    io_values: RefCell<BTreeMap<(usize, String), IoValue>>,
    /// Context arguments each instance method actually uses:
    /// (type, instance) -> keys of `lazy_args`.
    inst_uses: RefCell<HashMap<(usize, String), BTreeSet<String>>>,
    /// Where a struct value came from: (type of the expression, tokens) ->
    /// (tokens of the struct holding it, type of that struct). Gives the
    /// `_parent` of a method call receiver.
    owners: RefCell<HashMap<(usize, String), (proc_macro2::TokenStream, usize)>>,
    /// `struct` parameters to resolve from their callers: (type, param id).
    any_struct_params: Vec<(usize, String)>,
    /// Set when an expression calls an instance method (see `ctx_value`).
    instance_called: Cell<bool>,
    /// Instances being evaluated, to detect cycles.
    evaluating: RefCell<Vec<(usize, String)>>,
    /// See `own_value`; of the current pass.
    values: RefCell<HashMap<(usize, String), expr::Value>>,
    /// Generate `_tree` methods (see `Options::tree`).
    tree: bool,
    /// Generate `kst::ToKv` impls (see `Options::kst`).
    kst: bool,
    /// Cache stream instances (see `Options::cache`).
    cache: bool,
    /// Generate `write` (see `Options::write`).
    write: bool,
    /// Derive `serde::Serialize` (see `Options::serde`).
    serde: bool,
    /// Lazy arrays (see `Options::lazy`).
    lazy: bool,
    /// Instances without a method (their value has no single Rust type).
    no_method: RefCell<HashSet<(usize, String)>>,
    /// Fields that would recurse forever (see `infinite_fields`).
    infinite: HashSet<(usize, usize)>,
    /// Types that store each type inline (for `_parent`).
    parents: Vec<Vec<usize>>,
    /// Set when an expression goes through a temporary struct or array (a
    /// lazily parsed instance, a processed type): a reference to it cannot
    /// be returned by a `value` instance method.
    temp_struct: Cell<bool>,
    /// Set when an expression reads a temporary byte buffer (a processed
    /// instance, computed bytes): a slice of it cannot be returned either.
    temp_bytes: Cell<bool>,
    /// Set when an expression goes through a struct parsed from a buffer
    /// owned by `self` (a processed type): it cannot be cloned into an
    /// owned `'a` value.
    temp_self: Cell<bool>,
    used_names: HashSet<String>,
    warnings: Vec<String>,
}

/// Scalar YAML value -> expression text.
fn value_expr(v: &Value, what: &str) -> Result<kaitai_ksy::Expr> {
    Ok(kaitai_ksy::Expr(match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => bail!("{what}: expected an expression, found {other:?}"),
    }))
}

fn parse_expr(src: &kaitai_ksy::Expr, what: &str) -> Result<Expr> {
    kaitai_expr::parse(&src.0).map_err(|e| Error(format!("{what}: expression `{}`: {e}", src.0)))
}

fn value_to_byte(v: &Value, what: &str) -> Result<u8> {
    match v.as_i64() {
        Some(n) if (0..=255).contains(&n) => Ok(n as u8),
        _ => bail!("{what}: expected a byte, found {v:?}"),
    }
}

fn int_to_u8(v: i64, what: &str) -> Result<u8> {
    u8::try_from(v).map_err(|_| Error(format!("{what}: {v} is not a byte")))
}

/// Rust variant name of an enum value (`Unknown` is reserved).
fn variant_name(vid: &str) -> String {
    match names::camel(vid) {
        v if v == "Unknown" => "UnknownValue".into(),
        v => v,
    }
}

fn parse_endian(v: &Value, what: &str) -> Result<TypeEndian> {
    let simple = |s: &str| match s {
        "le" => Ok(Endian::Le),
        "be" => Ok(Endian::Be),
        _ => bail!("{what}: meta/endian: expected `le` or `be`, found `{s}`"),
    };
    match v {
        Value::String(s) => Ok(TypeEndian::Fixed(simple(s)?)),
        Value::Mapping(m) => {
            let on = match m.get("switch-on") {
                Some(v) => parse_expr(&value_expr(v, what)?, what)?,
                None => bail!("{what}: meta/endian: missing `switch-on`"),
            };
            let Some(Value::Mapping(cases)) = m.get("cases") else {
                bail!("{what}: meta/endian: missing or invalid `cases`");
            };
            let mut out = Vec::new();
            for (k, v) in cases {
                let Some(e) = v.as_str() else { bail!("{what}: meta/endian: invalid case {v:?}") };
                out.push((parse_expr(&value_expr(k, what)?, what)?, simple(e)?));
            }
            Ok(TypeEndian::Computed { on, cases: out })
        }
        other => bail!("{what}: meta/endian: invalid value {other:?}"),
    }
}

/// How a string field is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Enc {
    /// UTF-8 or ASCII: borrowed as `&'a str`.
    Utf8,
    /// The same, declared as ASCII (editors must not write anything else).
    Ascii,
    /// Decoded into a `Cow<'a, str>`; the name of a `kaitai_rt::Encoding` variant.
    Decoded(&'static str),
    /// Decoded by `encoding_rs` (`kaitai_rt::decode_label`), into a
    /// `Cow<'a, str>`; unknown labels fail at runtime.
    Label(&'static str),
}

thread_local! {
    /// Warnings raised where the compiler is not mutably available.
    static LATE_WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

impl Compiler<'_> {
    /// Records a warning from code that only has `&self`.
    fn late_warning(&self, w: String) {
        LATE_WARNINGS.with(|l| {
            let mut l = l.borrow_mut();
            if !l.contains(&w) {
                l.push(w);
            }
        });
    }
}

/// Kaitai Struct version this compiler implements (for `meta/ks-version`).
const KS_VERSION: (u64, u64, u64) = (0, 11, 0);

/// `meta` keys and `meta/ks-version`.
fn check_meta(m: &kaitai_ksy::Meta, what: &str) -> Result<()> {
    const ALLOWED: &[&str] =
        &["application", "file-extension", "xref", "license", "ks-version", "ks-debug", "ks-opaque-types", "tags"];
    for k in m.extra.keys() {
        if !(k.starts_with('-') || ALLOWED.contains(&k.as_str())) {
            bail!(
                "{what}: unknown key `{k}` in meta, expected: application, bit-endian, encoding, endian, \
                 file-extension, id, imports, ks-debug, ks-opaque-types, ks-version, license, tags, title, xref"
            );
        }
    }
    let Some(v) = m.extra.get("ks-version") else { return Ok(()) };
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => bail!("{what}: invalid `ks-version` {other:?}"),
    };
    let parts: Vec<&str> = text.split('.').collect();
    let valid = (2..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0')));
    if !valid {
        bail!("{what}: invalid compiler version `{text}`, expected `X.Y` or `X.Y.Z`");
    }
    let n: Vec<u64> = parts.iter().map(|p| p.parse().unwrap_or(u64::MAX)).collect();
    let version = (n[0], n[1], n.get(2).copied().unwrap_or(0));
    if version < (0, 6, 0) {
        bail!("{what}: minimum allowed `ks-version` is 0.6, but got {text} (for 0.10, write it as a string: '0.10')");
    }
    if version > KS_VERSION {
        bail!(
            "{what}: this ksy requires compiler version at least {text}, but kaitai-rs implements {}.{}.{}",
            KS_VERSION.0,
            KS_VERSION.1,
            KS_VERSION.2
        );
    }
    Ok(())
}

/// Canonical encoding names (as in the Kaitai Struct style guide).
const CANONICAL_ENCODINGS: &[&str] = &[
    "ASCII",
    "UTF-8",
    "UTF-16BE",
    "UTF-16LE",
    "UTF-32BE",
    "UTF-32LE",
    "ISO-8859-1",
    "ISO-8859-2",
    "ISO-8859-3",
    "ISO-8859-4",
    "ISO-8859-5",
    "ISO-8859-6",
    "ISO-8859-7",
    "ISO-8859-8",
    "ISO-8859-9",
    "ISO-8859-10",
    "ISO-8859-11",
    "ISO-8859-13",
    "ISO-8859-14",
    "ISO-8859-15",
    "ISO-8859-16",
    "windows-1250",
    "windows-1251",
    "windows-1252",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "windows-1258",
    "IBM437",
    "IBM866",
    "Shift_JIS",
    "Big5",
    "EUC-KR",
    "EUC-JP",
    "GB2312",
    "GBK",
    "GB18030",
    "KOI8-R",
    "KOI8-U",
];

/// Warning when an encoding is spelled differently from its canonical name.
fn encoding_style(enc: &str, what: &str) -> Option<String> {
    let up = enc.to_ascii_uppercase();
    let alias = match up.as_str() {
        "US-ASCII" => Some("ASCII"),
        "UTF8" => Some("UTF-8"),
        "LATIN1" | "LATIN-1" | "ISO8859-1" => Some("ISO-8859-1"),
        "CP437" => Some("IBM437"),
        "SJIS" | "SHIFT-JIS" => Some("Shift_JIS"),
        _ => None,
    };
    let canonical = alias.or_else(|| CANONICAL_ENCODINGS.iter().copied().find(|c| c.to_ascii_uppercase() == up))?;
    (canonical != enc).then(|| format!("{what}: use canonical encoding name `{canonical}` instead of `{enc}`"))
}

fn check_encoding(enc: &str, what: &str) -> Result<Enc> {
    if let Some(w) = encoding_style(enc, what) {
        LATE_WARNINGS.with(|l| {
            let mut l = l.borrow_mut();
            if !l.contains(&w) {
                l.push(w);
            }
        });
    }
    Ok(match enc.to_ascii_uppercase().replace('_', "-").as_str() {
        "UTF-8" | "UTF8" => Enc::Utf8,
        "ASCII" | "US-ASCII" => Enc::Ascii,
        "ISO-8859-1" | "ISO8859-1" | "LATIN1" | "LATIN-1" => Enc::Decoded("Latin1"),
        "WINDOWS-1252" | "CP1252" => Enc::Decoded("Windows1252"),
        "WINDOWS-1251" | "CP1251" => Enc::Decoded("Windows1251"),
        "CP437" | "IBM437" => Enc::Decoded("Cp437"),
        "UTF-16LE" => Enc::Decoded("Utf16Le"),
        "UTF-16BE" => Enc::Decoded("Utf16Be"),
        // Anything else: `encoding_rs` labels, or an unknown encoding that
        // fails when decoded (as with the official compiler).
        _ => {
            if encoding_rs::Encoding::for_label(enc.as_bytes()).is_none() {
                LATE_WARNINGS.with(|w| {
                    w.borrow_mut().push(format!("{what}: unrecognized encoding name `{enc}`: decoding it always fails"))
                });
            }
            let _ = what;
            Enc::Label(Box::leak(enc.to_string().into_boxed_str()))
        }
    })
}

/// `u4le`, `s2`, `f8be`, `b3`... -> `ElemTy`, or `None` if not a primitive.
fn parse_prim(s: &str, endian: &TypeEndian, bit_endian: Endian, what: &str) -> Result<Option<ElemTy>> {
    if let Some(rest) = s.strip_prefix('b') {
        let (digits, suffix) = match rest.len().checked_sub(2) {
            Some(k) if rest.ends_with("le") || rest.ends_with("be") => (&rest[..k], Some(&rest[k..])),
            _ => (rest, None),
        };
        if let Ok(n) = digits.parse::<u32>() {
            if !(1..=64).contains(&n) {
                bail!("{what}: invalid bit width `{s}`");
            }
            let order = match suffix {
                Some("le") => Endian::Le,
                Some(_) => Endian::Be,
                None => bit_endian,
            };
            return Ok(Some(ElemTy::Bits(n, order)));
        }
    }
    let (base, suffix) = match s.len().checked_sub(2) {
        Some(k) if k > 0 && (s.ends_with("le") || s.ends_with("be")) => (&s[..k], Some(&s[k..])),
        _ => (s, None),
    };
    let (rust, width, float) = match base {
        "u1" => ("u8", 1, false),
        "u2" => ("u16", 2, false),
        "u4" => ("u32", 4, false),
        "u8" => ("u64", 8, false),
        "s1" => ("i8", 1, false),
        "s2" => ("i16", 2, false),
        "s4" => ("i32", 4, false),
        "s8" => ("i64", 8, false),
        "f4" => ("f32", 4, true),
        "f8" => ("f64", 8, true),
        _ => return Ok(None),
    };
    let mut dyn_methods = None;
    let method = if width == 1 {
        if suffix.is_some() {
            bail!("{what}: `{s}`: a one-byte type has no endianness");
        }
        format!("read_{base}")
    } else {
        let e = match suffix {
            Some(e) => e,
            None => match endian {
                TypeEndian::Fixed(Endian::Le) => "le",
                TypeEndian::Fixed(Endian::Be) => "be",
                TypeEndian::Computed { .. } | TypeEndian::Inherited => {
                    dyn_methods = Some((format!("read_{base}le"), format!("read_{base}be")));
                    "le"
                }
                TypeEndian::None => bail!("{what}: `{s}` has no endianness and `meta/endian` is missing"),
            },
        };
        format!("read_{base}{e}")
    };
    Ok(Some(ElemTy::Prim(Prim { rust, method, float, dyn_methods })))
}

impl<'s> Compiler<'s> {
    fn new(loaded: &'s [Loaded]) -> Result<Self> {
        let file_id = |l: &Loaded| -> Result<String> {
            let origin = l.path.as_ref().map(|p| format!("{}: ", p.display())).unwrap_or_default();
            match l.spec.meta.as_ref().and_then(|m| m.id.clone()) {
                Some(id) if names::is_valid_id(&id) => Ok(id),
                Some(id) => bail!("{origin}meta/id: invalid identifier `{id}`"),
                None => bail!("{origin}meta/id is required"),
            }
        };
        let root = &loaded[0].spec;
        let root_id = file_id(&loaded[0])?;
        let mut c = Compiler {
            root_id: root_id.clone(),
            roots: IndexMap::new(),
            dependencies: loaded[1..].iter().filter_map(|l| l.path.clone()).collect(),
            title: root.meta.as_ref().and_then(|m| m.title.clone()),
            types: Vec::new(),
            enums: Vec::new(),
            switches: Vec::new(),
            io_needed: RefCell::new(HashSet::new()),
            ctx_params: RefCell::new(Vec::new()),
            lazy_args: RefCell::new(Vec::new()),
            retry: Cell::new(false),
            inst_uses: RefCell::new(HashMap::new()),
            cached: RefCell::new(BTreeSet::new()),
            io_values: RefCell::new(BTreeMap::new()),
            owners: RefCell::new(HashMap::new()),
            parents: Vec::new(),
            infinite: HashSet::new(),
            tree: false,
            kst: false,
            cache: false,
            write: false,
            serde: false,
            lazy: false,
            instance_called: Cell::new(false),
            evaluating: RefCell::new(Vec::new()),
            values: RefCell::new(HashMap::new()),
            no_method: RefCell::new(HashSet::new()),
            any_struct_params: Vec::new(),
            temp_struct: Cell::new(false),
            temp_bytes: Cell::new(false),
            temp_self: Cell::new(false),
            used_names: HashSet::new(),
            warnings: Vec::new(),
        };
        c.collect(root, Vec::new(), None, &root_id, false)?;
        for l in &loaded[1..] {
            let id = file_id(l)?;
            if c.roots.contains_key(&id) {
                bail!(
                    "{}: `meta/id: {id}` is already defined by another file",
                    l.path.as_ref().map_or(String::new(), |p| p.display().to_string())
                );
            }
            c.collect(&l.spec, Vec::new(), None, &id, true)?;
        }
        Ok(c)
    }

    fn label(&self, tid: usize) -> String {
        let mut s = self.types[tid].ns.clone();
        for p in &self.types[tid].path {
            s.push_str("::");
            s.push_str(p);
        }
        s
    }

    /// Reserves `base`, or `base` + `suffix` (+ a number) when it is taken.
    fn unique_name(&mut self, base: String, suffix: &str) -> String {
        let mut name = base.clone();
        let mut n = 1;
        while !self.used_names.insert(name.clone()) {
            name = if n == 1 { format!("{base}{suffix}") } else { format!("{base}{suffix}{n}") };
            n += 1;
        }
        name
    }

    // Phase 1: types and enums.
    fn collect(
        &mut self,
        spec: &'s TypeSpec,
        path: Vec<String>,
        parent: Option<usize>,
        ns: &str,
        imported: bool,
    ) -> Result<usize> {
        let id = self.types.len();
        // Imported types are prefixed with their file's id.
        let name_path: Vec<String> =
            if imported { std::iter::once(ns.to_string()).chain(path.iter().cloned()).collect() } else { path.clone() };
        let rust_name = if path.is_empty() { names::camel(ns) } else { names::camel(&name_path.join("_")) };
        let rust_name = self.unique_name(rust_name, "Type");
        let label = if path.is_empty() { ns.to_string() } else { format!("{ns}::{}", path.join("::")) };
        if parent.is_none() {
            self.roots.insert(ns.to_string(), id);
        }

        let meta = spec.meta.as_ref();
        if let Some(m) = meta {
            check_meta(m, &label)?;
        }
        let endian = match meta.and_then(|m| m.endian.as_ref()) {
            Some(v) => parse_endian(v, &label)?,
            None => match parent.map(|p| &self.types[p].endian) {
                Some(TypeEndian::Fixed(e)) => TypeEndian::Fixed(*e),
                Some(TypeEndian::Computed { .. } | TypeEndian::Inherited) => TypeEndian::Inherited,
                Some(TypeEndian::None) | None => TypeEndian::None,
            },
        };
        if let Some(enc) = meta.and_then(|m| m.encoding.as_ref()) {
            check_encoding(enc, &format!("{label}: meta/encoding"))?;
        }
        let encoding =
            meta.and_then(|m| m.encoding.clone()).or_else(|| parent.and_then(|p| self.types[p].encoding.clone()));
        let bit_endian = match meta.and_then(|m| m.bit_endian.as_deref()) {
            Some("le") => Endian::Le,
            Some("be") => Endian::Be,
            Some(other) => bail!("{label}: invalid `meta/bit-endian: {other}`"),
            None => parent.map_or(Endian::Be, |p| self.types[p].bit_endian),
        };

        for k in spec.extra.keys() {
            if !(k.starts_with('-') || k == "doc-ref" || k == "to-string") {
                bail!("{label}: unknown or unsupported key `{k}`");
            }
        }

        self.types.push(TypeInfo {
            spec,
            ns: ns.to_string(),
            path: path.clone(),
            rust_name,
            parent,
            endian,
            encoding,
            bit_endian,
            children: IndexMap::new(),
            enums: IndexMap::new(),
            fields: Vec::new(),
            instances: Vec::new(),
            stores_io: false,
            needs_lt: false,
        });

        for (ename, values) in &spec.enums {
            if !names::is_valid_id(ename) {
                bail!("{label}: invalid enum name `{ename}`");
            }
            let eid = self.collect_enum(&name_path, &label, ename, values)?;
            self.types[id].enums.insert(ename.clone(), eid);
        }
        for (cname, cspec) in &spec.types {
            if !names::is_valid_id(cname) {
                bail!("{label}: invalid type name `{cname}`");
            }
            let mut p = path.clone();
            p.push(cname.clone());
            let cid = self.collect(cspec, p, Some(id), ns, imported)?;
            self.types[id].children.insert(cname.clone(), cid);
        }
        Ok(id)
    }

    fn collect_enum(
        &mut self,
        path: &[String],
        label: &str,
        name: &str,
        values: &IndexMap<Value, Value>,
    ) -> Result<usize> {
        let mut full = path.to_vec();
        full.push(name.to_string());
        let rust_name = self.unique_name(names::camel(&full.join("_")), "Enum");
        let what = format!("{label}: enum `{name}`");
        let mut variants = Vec::new();
        let mut seen = HashSet::new();
        for (k, v) in values {
            let val = match k {
                Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                    (Some(i), _) => i,
                    (None, Some(u)) => u as i64,
                    _ => bail!("{what}: non-integer key {k:?}"),
                },
                // Keys written as strings, e.g. "0x0253_f200".
                Value::String(s) => match kaitai_expr::parse(s) {
                    Ok(Expr::Int(i)) => i as i64,
                    _ => bail!("{what}: non-integer key {k:?}"),
                },
                _ => bail!("{what}: non-integer key {k:?}"),
            };
            let (vid, doc) = match v {
                Value::String(s) => (s.clone(), None),
                // `0x30: false` - YAML reads the identifier as a boolean.
                Value::Bool(b) => (b.to_string(), None),
                Value::Mapping(m) => {
                    let id = m.get("id").and_then(Value::as_str);
                    let doc = m.get("doc").and_then(Value::as_str).map(str::to_string);
                    match id {
                        Some(id) => (id.to_string(), doc),
                        None => bail!("{what}: missing `id` for value {val}"),
                    }
                }
                _ => bail!("{what}: invalid entry for value {val}"),
            };
            if !names::is_valid_id(&vid) {
                bail!("{what}: invalid identifier `{vid}`");
            }
            if variants.iter().any(|(_, _, _, id): &(i64, String, Option<String>, String)| *id == vid) {
                bail!("{what}: duplicate enum member ID `{vid}`");
            }
            // `gsm610` and `gsm_610` both give `Gsm610`.
            let base = variant_name(&vid);
            let mut variant = base.clone();
            let mut n = 1;
            while !seen.insert(variant.clone()) {
                variant = if n == 1 { format!("{base}Alt") } else { format!("{base}Alt{n}") };
                n += 1;
            }
            variants.push((val, variant, doc, vid));
        }
        self.enums.push(EnumInfo { rust_name, doc_path: full.join("::"), variants });
        Ok(self.enums.len() - 1)
    }

    /// Looks up the first segment of `segs` in the scope of `tid` and its
    /// parents, then walks down nested types. Returns the reached type id.
    fn resolve_scope(&self, tid: usize, segs: &[&str], what: &str) -> Result<usize> {
        let (first, rest) = segs.split_first().expect("at least one segment");
        let mut t = tid;
        let mut found = loop {
            if let Some(&c) = self.types[t].children.get(*first) {
                break c;
            }
            match self.types[t].parent {
                Some(p) => t = p,
                None if *first == self.types[t].ns => break t,
                None => match self.roots.get(*first) {
                    Some(&r) => break r,
                    None => bail!("{what}: type `{first}` not found"),
                },
            }
        };
        for seg in rest {
            found = match self.types[found].children.get(*seg) {
                Some(&c) => c,
                None => bail!("{what}: type `{seg}` not found in `{}`", self.label(found)),
            };
        }
        Ok(found)
    }

    fn resolve_type(&self, tid: usize, name: &str, what: &str) -> Result<usize> {
        let segs: Vec<&str> = name.split("::").collect();
        self.resolve_scope(tid, &segs, what)
    }

    /// `elem` as enum `en` (`enum:` key), if any.
    fn with_enum(&self, tid: usize, elem: ElemTy, en: Option<&str>, what: &str) -> Result<ElemTy> {
        let Some(en) = en else { return Ok(elem) };
        if !matches!(elem, ElemTy::Prim(Prim { float: false, .. }) | ElemTy::Bits(..)) {
            bail!("{what}: `enum` only applies to integers");
        }
        let segs: Vec<&str> = en.split("::").collect();
        Ok(ElemTy::Enum { id: self.resolve_enum(tid, &segs, what)?, src: Box::new(elem) })
    }

    fn resolve_enum(&self, tid: usize, segs: &[&str], what: &str) -> Result<usize> {
        let (last, scope) = segs.split_last().expect("at least one segment");
        if scope.is_empty() {
            let mut t = tid;
            loop {
                if let Some(&e) = self.types[t].enums.get(*last) {
                    return Ok(e);
                }
                match self.types[t].parent {
                    Some(p) => t = p,
                    None => bail!("{what}: enum `{last}` not found"),
                }
            }
        }
        let owner = self.resolve_scope(tid, scope, what)?;
        match self.types[owner].enums.get(*last) {
            Some(&e) => Ok(e),
            None => bail!("{what}: enum `{last}` not found in `{}`", self.label(owner)),
        }
    }

    // Phase 2: fields.
    fn resolve_fields(&mut self) -> Result<()> {
        for tid in 0..self.types.len() {
            let spec = self.types[tid].spec;
            let mut seen = HashSet::new();
            let mut fields = Vec::new();
            // Parameters come first: they are available to every expression.
            for (i, attr) in spec.params.iter().enumerate() {
                let what = format!("{}: params[{i}]", self.label(tid));
                let f = self.resolve_param(tid, attr, &what)?;
                if !seen.insert(f.ks_id.clone()) {
                    bail!("{what}: duplicate name `{}`", f.ks_id);
                }
                fields.push(f);
            }
            for (i, attr) in spec.seq.iter().enumerate() {
                let ks_id = attr.id.clone().unwrap_or_else(|| format!("unnamed{i}"));
                let what = format!("{}: seq[{i}] `{ks_id}`", self.label(tid));
                if attr.pos.is_some() || attr.io.is_some() || attr.value.is_some() {
                    bail!("{what}: `pos`, `io` and `value` are only allowed in instances");
                }
                let f = self.resolve_field(tid, ks_id, attr, &what)?;
                if !seen.insert(f.ks_id.clone()) {
                    bail!("{}: duplicate field `{}`", self.label(tid), f.ks_id);
                }
                fields.push(f);
            }
            let mut instances = Vec::new();
            for (name, attr) in &spec.instances {
                let what = format!("{}: instance `{name}`", self.label(tid));
                if !seen.insert(name.clone()) {
                    bail!("{what}: name already used by a field");
                }
                instances.push(self.resolve_instance(tid, name, attr, &what)?);
            }
            // `stores_io` is set during emission, when a method or an
            // expression uses the type's streams.
            self.types[tid].fields = fields;
            self.types[tid].instances = instances;
            self.style_warnings(tid);
        }
        Ok(())
    }

    fn resolve_param(&mut self, tid: usize, attr: &Attr, what: &str) -> Result<Field> {
        let Some(id) = attr.id.clone() else { bail!("{what}: missing `id`") };
        if !names::is_valid_id(&id) {
            bail!("{what}: invalid identifier `{id}`");
        }
        let what = format!("{what} `{id}`");
        let ty = match &attr.ty {
            Some(Value::String(s)) => s.as_str(),
            Some(v) => bail!("{what}: invalid `type` {v:?}"),
            None => bail!("{what}: missing `type`"),
        };
        // Strings and byte arrays have no size here: only their Rust type matters.
        let unsized_bytes = || BytesSpec { source: BytesSource::Eos, pad_right: None, terminate: None, term_width: 1 };
        // `T[]`: an array parameter (a `Vec<T>`).
        let (ty, repeat) = match ty.strip_suffix("[]") {
            Some(t) => (t, Repeat::Eos),
            None => (ty, Repeat::None),
        };
        let elem = match ty {
            "bool" => ElemTy::Bits(1, Endian::Be),
            "str" => ElemTy::Str(unsized_bytes(), Enc::Utf8),
            "bytes" => ElemTy::Bytes(unsized_bytes()),
            "io" => ElemTy::Stream,
            // Any struct: its type is resolved from the callers (see
            // `resolve_struct_params`).
            "struct" => {
                self.any_struct_params.push((tid, id.clone()));
                ElemTy::user(usize::MAX)
            }
            // The endianness of a parameter is irrelevant: it is never read.
            s => match parse_prim(s, &TypeEndian::Fixed(Endian::Le), Endian::Be, &what)? {
                Some(p) => p,
                // A struct parameter: the callee keeps its own copy.
                None => ElemTy::user(self.resolve_type(tid, s, &what)?),
            },
        };
        let elem = self.with_enum(tid, elem, attr.enum_.as_deref(), &what)?;
        Ok(Field {
            ks_id: id,
            param: true,
            process: None,
            valid: Vec::new(),
            parent: None,
            doc: attr.doc.clone(),
            elem,
            repeat,
            cond: None,
            lazy: false,
        })
    }

    fn resolve_instance(&mut self, tid: usize, name: &str, attr: &Attr, what: &str) -> Result<Instance> {
        if !names::is_valid_id(name) {
            bail!("{what}: invalid identifier");
        }
        let kind = if let Some(v) = &attr.value {
            let others = attr.pos.is_some()
                || attr.io.is_some()
                || attr.ty.is_some()
                || attr.repeat.is_some()
                || attr.repeat_expr.is_some()
                || attr.repeat_until.is_some()
                || attr.size.is_some()
                || attr.size_eos
                || attr.contents.is_some()
                || attr.encoding.is_some()
                || attr.terminator.is_some()
                || attr.consume.is_some()
                || attr.include.is_some()
                || attr.eos_error.is_some()
                || attr.pad_right.is_some()
                || attr.process.is_some()
                || attr.valid.is_some()
                || attr.parent.is_some()
                || attr.extra.keys().any(|k| !(k.starts_with('-') || k == "doc-ref"));
            if others {
                bail!("{what}: invalid key in a value instance, allowed: doc, doc-ref, enum, if, value");
            }
            let enum_id = match &attr.enum_ {
                Some(en) => {
                    let segs: Vec<&str> = en.split("::").collect();
                    Some(self.resolve_enum(tid, &segs, what)?)
                }
                None => None,
            };
            let cond = attr.if_.as_ref().map(|c| parse_expr(c, what)).transpose()?;
            InstKind::Value { expr: parse_expr(v, what)?, enum_id, cond }
        } else {
            let pos = attr.pos.as_ref().map(|p| parse_expr(p, what)).transpose()?;
            let io = attr.io.as_ref().map(|p| parse_expr(p, what)).transpose()?;
            let field = self.resolve_field(tid, name.to_string(), attr, what)?;
            InstKind::Parse { field: Box::new(field), pos, io }
        };
        Ok(Instance { ks_id: name.to_string(), doc: attr.doc.clone(), kind })
    }

    fn resolve_field(&mut self, tid: usize, ks_id: String, attr: &Attr, what: &str) -> Result<Field> {
        let what = what.to_string();
        if !names::is_valid_id(&ks_id) {
            bail!("{what}: invalid identifier");
        }
        for k in attr.extra.keys() {
            match k.as_str() {
                k if k.starts_with('-') || k == "doc-ref" => {}
                _ => bail!("{what}: unknown or unsupported key `{k}`"),
            }
        }
        let repeat = match attr.repeat.as_deref() {
            None => {
                if attr.repeat_expr.is_some() || attr.repeat_until.is_some() {
                    bail!("{what}: `repeat-expr`/`repeat-until` without `repeat`");
                }
                Repeat::None
            }
            Some("expr") => match (&attr.repeat_expr, &attr.repeat_until) {
                (_, Some(_)) => bail!("{what}: `repeat-until` is incompatible with `repeat: expr`"),
                (Some(e), None) => Repeat::Expr(parse_expr(e, &what)?),
                (None, None) => bail!("{what}: `repeat: expr` without `repeat-expr`"),
            },
            Some("until") => match (&attr.repeat_until, &attr.repeat_expr) {
                (_, Some(_)) => bail!("{what}: `repeat-expr` is incompatible with `repeat: until`"),
                (Some(e), None) => Repeat::Until(parse_expr(e, &what)?),
                (None, None) => bail!("{what}: `repeat: until` without `repeat-until`"),
            },
            Some("eos") => {
                if attr.repeat_expr.is_some() || attr.repeat_until.is_some() {
                    bail!("{what}: `repeat-expr`/`repeat-until` are incompatible with `repeat: eos`");
                }
                Repeat::Eos
            }
            Some(o) => bail!("{what}: unknown `repeat: {o}`"),
        };
        let cond = attr.if_.as_ref().map(|e| parse_expr(e, &what)).transpose()?;
        let elem = self.resolve_elem(tid, attr, &what)?;
        let elem = self.with_enum(tid, elem, attr.enum_.as_deref(), &what)?;
        if let ElemTy::Switch(sid) = elem {
            let name = format!("{}{}", self.types[tid].rust_name, names::camel(&ks_id));
            self.switches[sid].rust_name = self.unique_name(name, "Switch");
        }
        let process = match attr.process.as_deref() {
            None => None,
            Some(p) => {
                let switch_sized = matches!(elem, ElemTy::Switch(s) if self.switches[s].size.is_some());
                if !matches!(elem, ElemTy::Bytes(_) | ElemTy::User { size: Some(_), .. }) && !switch_sized {
                    bail!("{what}: `process` only applies to sized byte arrays, user types and switch-on types");
                }
                if !matches!(repeat, Repeat::None) && cond.is_some() && !matches!(elem, ElemTy::Bytes(_)) {
                    bail!("{what}: `process` with both `repeat` and `if` is not supported yet");
                }
                let arg = |name: &str| -> Result<Option<Expr>> {
                    match p.strip_prefix(name).and_then(|r| r.strip_prefix('(')).and_then(|r| r.strip_suffix(')')) {
                        Some(inner) => kaitai_expr::parse(inner)
                            .map(Some)
                            .map_err(|e| Error(format!("{what}: `process: {p}`: {e}"))),
                        None => Ok(None),
                    }
                };
                Some(if p == "zlib" {
                    Process::Zlib
                } else if let Some(k) = arg("xor")? {
                    Process::Xor(k)
                } else if let Some(n) = arg("rol")? {
                    Process::Rol { amount: n, right: false }
                } else if let Some(n) = arg("ror")? {
                    Process::Rol { amount: n, right: true }
                } else {
                    // A custom processor: `name`, `a.b.name` or `name(args)`.
                    let (name, args) = match p.split_once('(') {
                        Some((name, rest)) => {
                            let Some(inner) = rest.trim_end().strip_suffix(')') else {
                                bail!("{what}: malformed `process: {p}`")
                            };
                            match kaitai_expr::parse(&format!("[{inner}]")) {
                                Ok(Expr::Array(args)) => (name.trim(), args),
                                _ => bail!("{what}: malformed arguments in `process: {p}`"),
                            }
                        }
                        None => (p.trim(), Vec::new()),
                    };
                    let path: Vec<String> = name.split('.').map(str::to_string).collect();
                    if !path.iter().all(|s| names::is_valid_id(s)) {
                        bail!("{what}: invalid processor name `{name}`");
                    }
                    Process::Custom { path, args }
                })
            }
        };
        let valid: Vec<Valid> = match &attr.valid {
            Some(v) => parse_valid(v, &what)?
                .into_iter()
                .map(|c| match c {
                    Valid::Expr(e) => Valid::Expr(rename(&e, &ks_id, "_")),
                    other => other,
                })
                .collect(),
            None => Vec::new(),
        };
        if valid.iter().any(|v| matches!(v, Valid::InEnum)) && !matches!(elem, ElemTy::Enum { .. }) {
            bail!("{what}: `valid/in-enum` needs an `enum`");
        }
        let parent = attr.parent.as_ref().map(|p| parse_expr(p, &what)).transpose()?;
        Ok(Field {
            ks_id,
            param: false,
            process,
            valid,
            parent,
            doc: attr.doc.clone(),
            elem,
            repeat,
            cond,
            lazy: false,
        })
    }

    fn resolve_switch(&mut self, tid: usize, attr: &Attr, m: &kaitai_ksy::Mapping, what: &str) -> Result<ElemTy> {
        for k in m.keys() {
            let vendor = k.as_str().is_some_and(|k| k.starts_with('-'));
            if !vendor && !matches!(k.as_str(), Some("switch-on" | "cases")) {
                bail!("{what}: unexpected key `{k:?}` in `type`");
            }
        }
        let on = match m.get("switch-on") {
            Some(v) => parse_expr(&value_expr(v, what)?, what)?,
            None => bail!("{what}: missing `switch-on`"),
        };
        let Some(Value::Mapping(cases)) = m.get("cases") else {
            bail!("{what}: missing or invalid `cases`");
        };
        let size = if let Some(sz) = &attr.size {
            Some(UserSize::Size(parse_expr(sz, what)?))
        } else if attr.size_eos {
            Some(UserSize::Eos)
        } else {
            None
        };
        let mut variants: Vec<(String, ElemTy)> = Vec::new();
        let mut by_type: IndexMap<String, usize> = IndexMap::new();
        let mut arms = Vec::new();
        let mut default = None;
        for (k, v) in cases {
            let Some(tyname) = v.as_str() else {
                bail!("{what}: case {k:?} must name a type");
            };
            let vi = match by_type.get(tyname) {
                Some(&i) => i,
                None => {
                    // With a size, every case reads from a substream, so
                    // strings extend to the end of that substream.
                    let case_attr = Attr {
                        ty: Some(Value::String(tyname.to_string())),
                        size: None,
                        size_eos: size.is_some() && matches!(tyname, "str" | "strz"),
                        enum_: None,
                        ..attr.clone()
                    };
                    let elem = self.resolve_elem(tid, &case_attr, what)?;
                    let bare = tyname.split('(').next().unwrap_or(tyname);
                    let base = names::camel(bare.rsplit("::").next().unwrap_or(bare));
                    let mut name = base.clone();
                    let mut n = 2;
                    while name == "Raw" || name == "Unmatched" || variants.iter().any(|(v, _)| *v == name) {
                        name = format!("{base}{n}");
                        n += 1;
                    }
                    variants.push((name, elem));
                    by_type.insert(tyname.to_string(), variants.len() - 1);
                    variants.len() - 1
                }
            };
            let key = value_expr(k, what)?;
            if key.0 == "_" {
                default = Some(vi);
            } else {
                arms.push((parse_expr(&key, what)?, vi));
            }
        }
        let fallback = match (default, &size) {
            (Some(d), _) => SwitchFallback::Default(d),
            (None, Some(_)) => SwitchFallback::Raw,
            (None, None) => SwitchFallback::Unmatched,
        };
        self.switches.push(SwitchInfo {
            owner: tid,
            rust_name: String::new(),
            label: what.to_string(),
            on,
            arms,
            variants,
            fallback,
            size,
            needs_lt: false,
        });
        Ok(ElemTy::Switch(self.switches.len() - 1))
    }

    fn resolve_elem(&mut self, tid: usize, attr: &Attr, what: &str) -> Result<ElemTy> {
        let ty = match &attr.ty {
            None => None,
            Some(Value::String(s)) => Some(s.as_str()),
            Some(Value::Mapping(m)) => return self.resolve_switch(tid, attr, m, what),
            Some(v) => bail!("{what}: invalid `type` {v:?}"),
        };
        if attr.contents.is_some() && ty.is_some() {
            bail!("{what}: `contents` and `type` are mutually exclusive");
        }
        let str_elem = |strz: bool| -> Result<ElemTy> {
            let enc = attr.encoding.as_ref().or(self.types[tid].encoding.as_ref());
            let enc = match enc {
                Some(e) => check_encoding(e, what)?,
                None => bail!("{what}: string without `encoding` (nor `meta/encoding`)"),
            };
            let mut spec = self.bytes_spec(attr, strz, what)?;
            // In UTF-16, a terminator is a two-byte code unit.
            if matches!(enc, Enc::Decoded("Utf16Le" | "Utf16Be")) {
                if let BytesSource::Term { term, include, consume, eos_error } = spec.source {
                    spec.source = BytesSource::TermMulti { term: vec![term, term], include, consume, eos_error };
                }
                spec.term_width = 2;
            }
            Ok(ElemTy::Str(spec, enc))
        };
        match ty {
            None => Ok(ElemTy::Bytes(self.bytes_spec(attr, false, what)?)),
            Some("str") => str_elem(false),
            Some("strz") => str_elem(true),
            Some(s) => {
                if let Some(p) = parse_prim(s, &self.types[tid].endian, self.types[tid].bit_endian, what)? {
                    if attr.size.is_some() || attr.size_eos {
                        bail!("{what}: `size` makes no sense for `{s}`");
                    }
                    return Ok(p);
                }
                // `name(arg1, arg2)`: arguments are parsed as an array literal.
                let s = s.trim();
                let (name, args) = match s.split_once('(') {
                    Some((name, rest)) => {
                        let Some(inner) = rest.strip_suffix(')') else {
                            bail!("{what}: malformed type `{s}`");
                        };
                        match kaitai_expr::parse(&format!("[{inner}]")) {
                            Ok(Expr::Array(args)) => (name.trim(), args),
                            Ok(_) => unreachable!("an array literal parses as an array"),
                            Err(e) => bail!("{what}: arguments of `{s}`: {e}"),
                        }
                    }
                    None => (s, Vec::new()),
                };
                let id = self.resolve_type(tid, name, what)?;
                let size = if attr.terminator.is_some() || attr.pad_right.is_some() {
                    Some(UserSize::Bytes(self.bytes_spec(attr, false, what)?))
                } else if let Some(sz) = &attr.size {
                    Some(UserSize::Size(parse_expr(sz, what)?))
                } else if attr.size_eos {
                    Some(UserSize::Eos)
                } else {
                    None
                };
                Ok(ElemTy::User { id, size, args, boxed: false })
            }
        }
    }

    fn bytes_spec(&self, attr: &Attr, strz: bool, what: &str) -> Result<BytesSpec> {
        let pad_right = attr.pad_right.map(|p| int_to_u8(p, what)).transpose()?;
        if let Some(c) = &attr.contents {
            let mut bytes = Vec::new();
            let items = match c {
                Value::Sequence(s) => s.clone(),
                other => vec![other.clone()],
            };
            for it in &items {
                match it {
                    Value::String(s) => bytes.extend_from_slice(s.as_bytes()),
                    other => bytes.push(value_to_byte(other, what)?),
                }
            }
            return Ok(BytesSpec {
                source: BytesSource::Contents(bytes),
                pad_right: None,
                terminate: None,
                term_width: 1,
            });
        }
        let term = match attr.terminator {
            Some(t) => Some(int_to_u8(t, what)?),
            None if strz => Some(0),
            None => None,
        };
        let include = attr.include.unwrap_or(false);
        let (source, terminate) = if let Some(sz) = &attr.size {
            (BytesSource::Size(parse_expr(sz, what)?), term.map(|t| (t, include)))
        } else if attr.size_eos {
            (BytesSource::Eos, term.map(|t| (t, include)))
        } else if let Some(term) = term {
            let source = BytesSource::Term {
                term,
                include,
                consume: attr.consume.unwrap_or(true),
                eos_error: attr.eos_error.unwrap_or(true),
            };
            (source, None)
        } else {
            bail!("{what}: unknown size (`size`, `size-eos`, `terminator` or `contents` is required)");
        };
        Ok(BytesSpec { source, pad_right, terminate, term_width: 1 })
    }

    /// Nodes of the "stored inline" graph: types, then switch enums.
    fn inline_edges(&self, node: usize) -> Vec<usize> {
        let n = self.types.len();
        let target = |e: &ElemTy| match e {
            ElemTy::User { id, .. } => Some(*id),
            ElemTy::Switch(s) => Some(n + s),
            _ => None,
        };
        if node < n {
            // `Vec` already adds indirection; `Option` does not.
            self.types[node]
                .fields
                .iter()
                .filter(|f| matches!(f.repeat, Repeat::None) && f.process.is_none())
                .filter_map(|f| target(&f.elem))
                .collect()
        } else {
            self.switches[node - n].variants.iter().filter_map(|(_, e)| target(e)).collect()
        }
    }

    fn reaches(&self, from: usize, to: usize) -> bool {
        let mut seen = HashSet::new();
        let mut stack = vec![from];
        while let Some(x) = stack.pop() {
            if x == to {
                return true;
            }
            if seen.insert(x) {
                stack.extend(self.inline_edges(x));
            }
        }
        false
    }

    // Phase 2b: a type stored inline in itself (directly or through other
    // types / switch enums) would have an infinite size. Every inline edge
    // that closes such a cycle is boxed.
    /// Style guide: `size_of_foo` only used as the size of `foo` should be
    /// `len_foo`; only used as the repeat count of `foos`, `num_foos`.
    fn style_warnings(&mut self, tid: usize) {
        let spec = self.types[tid].spec;
        let label = self.label(tid);
        let attrs: Vec<(String, &Attr)> = spec
            .seq
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id.clone().unwrap_or_else(|| format!("unnamed{i}")), a))
            .chain(spec.instances.iter().map(|(n, a)| (n.clone(), a)))
            .collect();
        // Every expression text of the type, with where it is used.
        let mut uses: Vec<(String, &str, String)> = Vec::new();
        for (id, a) in &attrs {
            let mut add = |e: &Option<kaitai_ksy::Expr>, kind: &'static str| {
                if let Some(e) = e {
                    uses.push((id.clone(), kind, e.0.clone()));
                }
            };
            add(&a.size, "size");
            add(&a.repeat_expr, "repeat");
            add(&a.repeat_until, "other");
            add(&a.if_, "other");
            add(&a.pos, "other");
            add(&a.value, "other");
        }
        let word = |text: &str, w: &str| {
            text.match_indices(w).any(|(i, _)| {
                let before = text[..i].chars().last();
                let after = text[i + w.len()..].chars().next();
                let ident = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                !ident(before) && !ident(after)
            })
        };
        for (id, _) in &attrs {
            if !id.starts_with("size_of_") {
                continue;
            }
            let found: Vec<&(String, &str, String)> = uses.iter().filter(|(_, _, t)| word(t, id)).collect();
            let [(user, kind, text)] = found.as_slice() else { continue };
            if text.trim() != id.as_str() {
                continue;
            }
            let at = if spec.instances.contains_key(id) { format!("instance `{id}`") } else { format!("`{id}`") };
            match *kind {
                "size" => self.warnings.push(format!(
                    "{label}: {at}: use `len_{user}` instead of `{id}`, given that it's only used as a byte size of `{user}`"
                )),
                "repeat" => self.warnings.push(format!(
                    "{label}: {at}: use `num_{user}` instead of `{id}`, given that it's only used as repeat count of `{user}`"
                )),
                _ => {}
            }
        }
    }

    /// A `struct` parameter takes the type its callers pass: it must be the
    /// same struct type everywhere.
    fn resolve_struct_params(&mut self) -> Result<()> {
        let pending = std::mem::take(&mut self.any_struct_params);
        let mut unresolved: Vec<(usize, String)> = pending.clone();
        // Several rounds: a `struct` parameter may be passed on to another.
        for _ in 0..8 {
            let mut resolved = Vec::new();
            for (callee, pname) in &unresolved {
                let index = self.types[*callee].fields.iter().filter(|f| f.param).position(|f| f.ks_id == *pname);
                let Some(index) = index else { continue };
                let mut found: HashSet<usize> = HashSet::new();
                let mut unknown = false;
                for (caller, ti) in self.types.iter().enumerate() {
                    let inst_fields = ti.instances.iter().filter_map(|i| match &i.kind {
                        InstKind::Parse { field, .. } => Some(&**field),
                        InstKind::Value { .. } => None,
                    });
                    for f in ti.fields.iter().chain(inst_fields) {
                        let ElemTy::User { id, args, .. } = &f.elem else { continue };
                        if id != callee {
                            continue;
                        }
                        let Some(arg) = args.get(index) else { continue };
                        let ty = match arg {
                            Expr::Name(n) if n == "_root" => Some(self.root_of(caller)),
                            Expr::Name(n) => match self.types[caller].fields.iter().find(|f| f.ks_id == *n) {
                                Some(f) if f.param => match &f.elem {
                                    ElemTy::User { id, .. } if *id != usize::MAX => Some(*id),
                                    _ => None,
                                },
                                _ => self.static_type(arg, caller),
                            },
                            _ => self.static_type(arg, caller),
                        };
                        match ty {
                            Some(t) => {
                                found.insert(t);
                            }
                            None => unknown = true,
                        }
                    }
                }
                // No caller (e.g. a root type): the casts applied to the
                // parameter tell its type.
                if !unknown && found.is_empty() {
                    let mut exprs: Vec<&Expr> = Vec::new();
                    for i in &self.types[*callee].instances {
                        if let InstKind::Value { expr, .. } = &i.kind {
                            exprs.push(expr);
                        }
                    }
                    for f in &self.types[*callee].fields {
                        exprs.extend(f.cond.iter());
                    }
                    let mut casts = Vec::new();
                    for e in exprs {
                        casts_of(e, pname, &mut casts);
                    }
                    for ty in casts {
                        let id = self.resolve_type(*callee, &ty, &self.label(*callee))?;
                        found.insert(id);
                    }
                }
                if !unknown && found.len() == 1 {
                    resolved.push((*callee, pname.clone(), *found.iter().next().expect("one type")));
                }
            }
            if resolved.is_empty() {
                break;
            }
            for (callee, pname, t) in resolved {
                if let Some(f) = self.types[callee].fields.iter_mut().find(|f| f.ks_id == pname) {
                    if let ElemTy::User { id, .. } = &mut f.elem {
                        *id = t;
                    }
                }
                unresolved.retain(|(c, p)| !(*c == callee && *p == pname));
            }
        }
        if let Some((callee, pname)) = unresolved.first() {
            bail!(
                "{}: parameter `{pname}` of type `struct`: its callers must all pass the same struct type",
                self.label(*callee)
            );
        }
        Ok(())
    }

    fn format_info(&self) -> FormatInfo {
        let root = &self.types[0];
        let meta = root.spec.meta.as_ref();
        let file_extensions = match meta.and_then(|m| m.extra.get("file-extension")) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Sequence(items)) => items.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            _ => Vec::new(),
        };
        // Leading `contents`, possibly in the first field's type (`header`).
        let (mut tid, mut signature) = (0, None);
        for _ in 0..8 {
            let Some(f) = self.types[tid].fields.iter().find(|f| !f.param) else { break };
            match &f.elem {
                _ if f.cond.is_some() || !matches!(f.repeat, Repeat::None) => break,
                ElemTy::Bytes(BytesSpec { source: BytesSource::Contents(v), .. }) => {
                    signature = Some(v.clone());
                    break;
                }
                ElemTy::User { id, .. } => tid = *id,
                _ => break,
            }
        }
        let standalone = !root.fields.iter().any(|f| f.param)
            && self.ctx_params.borrow()[0].is_empty()
            && !matches!(root.endian, TypeEndian::Inherited);
        FormatInfo { id: self.root_id.clone(), title: self.title.clone(), file_extensions, signature, standalone }
    }

    /// A type that contains itself through fields that are always present,
    /// unsized and not repeated can never be parsed (it would recurse
    /// forever). Returns the fields `(type, index)` entering such a cycle.
    fn infinite_fields(&self) -> Vec<(usize, usize)> {
        let edge = |f: &Field| match &f.elem {
            ElemTy::User { id, size: None, .. }
                if f.cond.is_none() && matches!(f.repeat, Repeat::None) && f.process.is_none() && !f.param =>
            {
                Some(*id)
            }
            _ => None,
        };
        let reaches = |from: usize, to: usize| {
            let mut seen = HashSet::new();
            let mut stack = vec![from];
            while let Some(x) = stack.pop() {
                if x == to {
                    return true;
                }
                if seen.insert(x) {
                    stack.extend(self.types[x].fields.iter().filter_map(edge));
                }
            }
            false
        };
        let mut out = Vec::new();
        for (t, ti) in self.types.iter().enumerate() {
            for (i, f) in ti.fields.iter().enumerate() {
                if edge(f).is_some_and(|u| reaches(u, t)) {
                    out.push((t, i));
                }
            }
        }
        out
    }

    fn box_recursion(&mut self) {
        let n = self.types.len();
        let closes_cycle = |c: &Self, from: usize, e: &ElemTy| match e {
            ElemTy::User { id, .. } => c.reaches(*id, from),
            _ => false,
        };
        let mut to_box = Vec::new();
        for t in 0..n {
            for (i, f) in self.types[t].fields.iter().enumerate() {
                if matches!(f.repeat, Repeat::None) && f.process.is_none() && closes_cycle(self, t, &f.elem) {
                    to_box.push((t, Some(i), 0));
                }
            }
        }
        for s in 0..self.switches.len() {
            for (v, (_, e)) in self.switches[s].variants.iter().enumerate() {
                if closes_cycle(self, n + s, e) {
                    to_box.push((s, None, v));
                }
            }
        }
        for (owner, field, variant) in to_box {
            let elem = match field {
                Some(i) => &mut self.types[owner].fields[i].elem,
                None => &mut self.switches[owner].variants[variant].1,
            };
            if let ElemTy::User { boxed, .. } = elem {
                *boxed = true;
            }
        }
    }

    /// Implicit parameters of `tid`, in their public order (sorted by name,
    /// after the explicit parameters).
    fn ctx_params_of(&self, tid: usize) -> Vec<CtxParam> {
        let mut ps = self.ctx_params.borrow()[tid].clone();
        ps.sort_by(|a, b| a.field.ks_id.cmp(&b.field.ks_id));
        ps
    }

    /// Context arguments of the instance method `inst` of `tid`, sorted by
    /// name.
    fn lazy_args_of(&self, tid: usize, inst: &str) -> Vec<CtxParam> {
        let uses = self.inst_uses.borrow();
        let Some(used) = uses.get(&(tid, inst.to_string())) else { return Vec::new() };
        let mut ps: Vec<CtxParam> =
            self.lazy_args.borrow()[tid].iter().filter(|p| used.contains(&p.key)).cloned().collect();
        ps.sort_by(|a, b| a.field.ks_id.cmp(&b.field.ks_id));
        ps
    }

    /// A stored parameter only used by instances could not be provided by a
    /// caller (not parsed yet): instance methods receive it instead.
    fn demote_ctx(&self, tid: usize, key: &str) {
        let mut ctx = self.ctx_params.borrow_mut();
        if let Some(i) = ctx[tid].iter().position(|p| p.key == key && !p.parse_use) {
            let mut p = ctx[tid].remove(i);
            p.kind = CtxKind::MethodArg;
            self.lazy_args.borrow_mut()[tid].push(p);
            self.retry.set(true);
        }
    }

    /// Root type of the file defining `tid` (what `_root` refers to).
    fn root_of(&self, tid: usize) -> usize {
        self.roots[&self.types[tid].ns]
    }

    fn compute_parents(&mut self) {
        let n = self.types.len();
        let mut parents: Vec<Vec<usize>> = vec![Vec::new(); n];
        // `parent: _parent` makes the owner's parents the child's parents,
        // so iterate until nothing changes.
        loop {
            let mut changed = false;
            for (t, ti) in self.types.iter().enumerate() {
                let inst_fields = ti.instances.iter().filter_map(|i| match &i.kind {
                    InstKind::Parse { field, .. } => Some(&**field),
                    InstKind::Value { .. } => None,
                });
                // Struct parameters are copies, not children.
                for f in ti.fields.iter().filter(|f| !f.param).chain(inst_fields) {
                    let owners: Vec<usize> = match &f.parent {
                        None => vec![t],
                        Some(Expr::Name(p)) if p == "_parent" => parents[t].clone(),
                        Some(e) => self.static_type(e, t).into_iter().collect(),
                    };
                    let mut children = Vec::new();
                    match &f.elem {
                        ElemTy::User { id, .. } => children.push(*id),
                        ElemTy::Switch(s) => {
                            for (_, e) in &self.switches[*s].variants {
                                if let ElemTy::User { id, .. } = e {
                                    children.push(*id);
                                }
                            }
                        }
                        _ => {}
                    }
                    for c in children {
                        for &o in &owners {
                            if !parents[c].contains(&o) {
                                parents[c].push(o);
                                changed = true;
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.parents = parents;
    }

    fn elem_needs_lt(&self, e: &ElemTy) -> bool {
        match e {
            ElemTy::Bytes(_) | ElemTy::Str(..) | ElemTy::Stream => true,
            ElemTy::User { id, .. } => self.types[*id].needs_lt,
            ElemTy::Switch(id) => self.switches[*id].needs_lt,
            ElemTy::Prim(_) | ElemTy::Bits(..) | ElemTy::Enum { .. } => false,
        }
    }

    // Phase 3: which types need the `'a` lifetime?
    fn compute_lifetimes(&mut self) {
        loop {
            let mut changed = false;
            for t in 0..self.types.len() {
                let ti = &self.types[t];
                let ctx_needs_lt = self.ctx_params.borrow()[t]
                    .iter()
                    .any(|p| p.kind == CtxKind::Stored && self.elem_needs_lt(&p.field.elem));
                if !ti.needs_lt
                    && (ti.has_io()
                        || ctx_needs_lt
                        || ti.fields.iter().any(|f| f.lazy || (f.process.is_none() && self.elem_needs_lt(&f.elem))))
                {
                    self.types[t].needs_lt = true;
                    changed = true;
                }
            }
            for s in 0..self.switches.len() {
                let sw = &self.switches[s];
                if !sw.needs_lt
                    && (matches!(sw.fallback, SwitchFallback::Raw)
                        || sw.variants.iter().any(|(_, e)| self.elem_needs_lt(e)))
                {
                    self.switches[s].needs_lt = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn run(mut self) -> Result<Output> {
        self.resolve_fields()?;
        self.resolve_struct_params()?;
        self.box_recursion();
        for (t, i) in self.infinite_fields() {
            let what = format!("{}: `{}`", self.label(t), self.types[t].fields[i].ks_id);
            self.warnings.push(format!(
                "{what}: the type contains itself unconditionally; parsing it always fails with InfiniteRecursion"
            ));
            self.infinite.insert((t, i));
        }
        self.compute_parents();
        if self.lazy {
            self.mark_lazy();
        }
        *self.ctx_params.borrow_mut() = vec![Vec::new(); self.types.len()];
        *self.lazy_args.borrow_mut() = vec![Vec::new(); self.types.len()];
        // Emitting discovers which types must keep their `_io` and which
        // implicit `_parent`/`_root` parameters they need. Both change
        // signatures and lifetimes, so emit again until nothing changes.
        let tokens = loop {
            self.compute_lifetimes();
            let count = |c: &Self| -> usize {
                c.ctx_params.borrow().iter().map(Vec::len).sum::<usize>()
                    + c.lazy_args.borrow().iter().map(Vec::len).sum::<usize>()
                    + c.inst_uses.borrow().values().map(BTreeSet::len).sum::<usize>()
                    + c.cached.borrow().len()
                    + c.io_values.borrow().len()
            };
            let before = count(&self);
            let tokens = self.emit()?;
            let needed = std::mem::take(&mut *self.io_needed.borrow_mut());
            let mut changed = count(&self) != before || self.retry.take();
            for t in needed {
                if !self.types[t].stores_io {
                    self.types[t].stores_io = true;
                    changed = true;
                }
            }
            if !changed {
                break tokens;
            }
        };
        let file: syn::File =
            syn::parse2(tokens).map_err(|e| Error(format!("internal bug: generated code is invalid: {e}")))?;
        let code = format!(
            "// Generated by kaitai-rs from `{}.ksy`. Do not edit.\n\n{}",
            self.root_id,
            prettyplease::unparse(&file)
        );
        let info = self.format_info();
        let mut warnings = self.warnings;
        LATE_WARNINGS.with(|w| warnings.append(&mut w.borrow_mut()));
        Ok(Output { code, warnings, dependencies: self.dependencies, root_type: self.types[0].rust_name.clone(), info })
    }
}
