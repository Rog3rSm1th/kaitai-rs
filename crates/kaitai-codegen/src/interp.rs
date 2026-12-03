//! A `.ksy` interpreter: parses data with a spec at run time, without
//! generating code (for live editing, e.g. in the web viewer).
//!
//! It reuses the compiler's resolved model (types, fields, switch-ons,
//! enums, imports) and evaluates expressions dynamically. Objects live in an
//! arena and know their parent, so `_parent` and `_root` are plain lookups.
//! The result is the same [`tree::Value`] as the `_tree` method of compiled
//! parsers, byte ranges included.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use kaitai_expr::{BinOp, Expr, FPart, UnOp};
use kaitai_rt::tree::{self, Ctx, FieldKind};
use kaitai_rt::Reader;

use crate::{
    check_encoding, parse_prim, BytesSource, BytesSpec, Compiler, ElemTy, Enc, Endian, Field, InstKind, Options,
    Process, Repeat, SwitchFallback, TypeEndian, UserSize, Valid,
};

/// The result of [`interpret`]: the tree (partial when parsing failed).
#[derive(Debug, Clone)]
pub struct Interpretation {
    pub tree: tree::Value,
    /// Why parsing stopped early.
    pub error: Option<String>,
    /// Offset in the data where it stopped, when known.
    pub error_at: Option<usize>,
    /// The innermost field whose reading failed: the name of its type (as
    /// in [`tree::Struct::type_name`]) and its id.
    pub error_field: Option<(String, String)>,
    /// Compiler warnings about the spec.
    pub warnings: Vec<String>,
}

/// Parses `data` with the `.ksy` source `src` (`path`: where it is, for
/// relative imports). `Err` means the spec itself is invalid.
pub fn interpret(
    src: &str,
    path: Option<&Path>,
    data: &[u8],
    opts: &Options,
    ctx: &mut Ctx,
) -> crate::Result<Interpretation> {
    run(src, path, data, opts, ctx, None)
}

/// The instance [`interpret_eval`] adds.
pub const EVAL: &str = "kaitai_rs_eval";

/// [`interpret`], with an expression evaluated in every struct of type
/// `type_name` (a name of `types:` or a `meta/id`, in the spec or its
/// imports): it is added to that type as the instance [`EVAL`] (`value:
/// expr`), whose value is in the tree when `ctx.instances` is set. `Err`
/// when no type has that name, or the expression is invalid.
pub fn interpret_eval(
    src: &str,
    path: Option<&Path>,
    data: &[u8],
    opts: &Options,
    ctx: &mut Ctx,
    type_name: &str,
    expr: &str,
) -> crate::Result<Interpretation> {
    run(src, path, data, opts, ctx, Some((type_name, expr)))
}

/// Adds the instance [`EVAL`] to the types named `ty` in `t` (named `name`);
/// whether any was.
fn add_eval(t: &mut kaitai_ksy::TypeSpec, name: &str, ty: &str, expr: &str) -> bool {
    let mut found = false;
    if name == ty {
        let value = Some(kaitai_ksy::Expr(expr.to_string()));
        t.instances.insert(EVAL.to_string(), kaitai_ksy::Attr { value, ..Default::default() });
        found = true;
    }
    for (n, sub) in t.types.iter_mut() {
        found |= add_eval(sub, n, ty, expr);
    }
    found
}

fn run(
    src: &str,
    path: Option<&Path>,
    data: &[u8],
    opts: &Options,
    ctx: &mut Ctx,
    eval: Option<(&str, &str)>,
) -> crate::Result<Interpretation> {
    let what = path.map(|p| format!("{}: ", p.display())).unwrap_or_default();
    let spec = kaitai_ksy::parse(src).map_err(|e| crate::Error(format!("{what}invalid YAML: {e}")))?;
    let mut loaded = crate::load_imports(spec, path, opts)?;
    if let Some((ty, expr)) = eval {
        let mut found = false;
        for l in &mut loaded {
            let id = l.spec.meta.as_ref().and_then(|m| m.id.clone()).unwrap_or_default();
            found |= add_eval(&mut l.spec, &id, ty, expr);
        }
        if !found {
            crate::bail!("no type named `{ty}`");
        }
    }
    let mut c = Compiler::new(&loaded)?;
    c.resolve_fields()?;
    // A `struct` parameter receiving different types is fine at run time.
    let _ = c.resolve_struct_params();
    if c.types[0].fields.iter().any(|f| f.param) {
        crate::bail!("the root type has parameters: it cannot be parsed on its own");
    }
    let mut it = Interp {
        c: &c,
        objs: Vec::new(),
        streams: vec![Stream::new(Rc::from(data), Some(0))],
        depth: 0,
        partial: None,
        error_at: None,
        error_field: None,
        building: Vec::new(),
    };
    let result = it.read_obj(0, 0, None, Vec::new());
    let error = result.err().map(|e| e.to_string());
    let tree = it.tree(0, ctx);
    // Only about the spec itself, not its imports.
    let mut warnings = c.warnings.clone();
    warnings.extend(crate::LATE_WARNINGS.with(|l| std::mem::take(&mut *l.borrow_mut())));
    let own = |w: &String| w.strip_prefix(c.root_id.as_str()).is_some_and(|r| r.starts_with(':'));
    warnings.retain(own);
    let (error_at, error_field) = if error.is_some() { (it.error_at, it.error_field) } else { (None, None) };
    Ok(Interpretation { tree, error_at, error_field, error, warnings })
}

/// A runtime error.
#[derive(Debug, Clone)]
enum E {
    Rt(kaitai_rt::Error),
    Msg(String),
}

impl fmt::Display for E {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            E::Rt(e) => e.fmt(f),
            E::Msg(m) => f.write_str(m),
        }
    }
}

impl From<kaitai_rt::Error> for E {
    fn from(e: kaitai_rt::Error) -> Self {
        E::Rt(e)
    }
}

impl From<crate::Error> for E {
    fn from(e: crate::Error) -> Self {
        E::Msg(e.0)
    }
}

type R<T> = Result<T, E>;

macro_rules! fail {
    ($($t:tt)*) => { return Err(E::Msg(format!($($t)*))) };
}

/// A value.
#[derive(Debug, Clone)]
enum V {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(Rc<str>),
    Bytes(Rc<[u8]>),
    /// Enum id and value.
    Enum(usize, i64),
    Obj(usize),
    Arr(Rc<Vec<V>>),
    Io(usize),
    /// Absent (`if:` false, unmatched switch-on, no parent).
    Null,
}

impl V {
    fn int(&self) -> R<i64> {
        match self {
            V::Int(i) => Ok(*i as i64),
            V::Enum(_, v) => Ok(*v),
            other => fail!("expected an integer, found {}", other.kind()),
        }
    }

    fn float(&self) -> R<f64> {
        match self {
            V::Int(i) => Ok(*i as i64 as f64),
            V::Float(f) => Ok(*f),
            other => fail!("expected a number, found {}", other.kind()),
        }
    }

    fn bool(&self) -> R<bool> {
        match self {
            V::Bool(b) => Ok(*b),
            other => fail!("expected a boolean, found {}", other.kind()),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            V::Int(_) => "integer",
            V::Float(_) => "float",
            V::Bool(_) => "boolean",
            V::Str(_) => "string",
            V::Bytes(_) => "byte array",
            V::Enum(..) => "enum",
            V::Obj(_) => "struct",
            V::Arr(_) => "array",
            V::Io(_) => "stream",
            V::Null => "null",
        }
    }
}

/// A stream: a window on a buffer (the data, or processed bytes).
#[derive(Debug, Clone)]
struct Stream {
    buf: Rc<[u8]>,
    /// Offset of `buf` in the parsed data (`None` for processed bytes).
    base: Option<usize>,
    start: usize,
    end: usize,
    state: (usize, u8, u8),
}

impl Stream {
    fn new(buf: Rc<[u8]>, base: Option<usize>) -> Self {
        let end = buf.len();
        Stream { buf, base, start: 0, end, state: (0, 0, 0) }
    }

    /// Offset of the current position in the parsed data.
    fn abs(&self) -> Option<usize> {
        self.base.map(|b| b + self.start + self.state.0)
    }

    /// Offset of the byte the next bit comes from (see `Reader::bit_addr`).
    fn bit_abs(&self) -> Option<usize> {
        self.abs().map(|a| a - usize::from(self.state.2 > 0))
    }

    /// Runs a read on a `Reader` over the window, keeping its state.
    fn with<T>(&mut self, f: impl FnOnce(&mut Reader<'_>) -> kaitai_rt::Result<T>) -> R<T> {
        let buf = self.buf.clone();
        let mut r = Reader::from_state(&buf[self.start..self.end], self.state);
        let out = f(&mut r);
        self.state = r.state();
        Ok(out?)
    }

    /// Like `with` for a read returning bytes: their range in `buf`.
    fn take(&mut self, f: impl for<'r> FnOnce(&mut Reader<'r>) -> kaitai_rt::Result<&'r [u8]>) -> R<(usize, usize)> {
        let buf = self.buf.clone();
        let mut r = Reader::from_state(&buf[self.start..self.end], self.state);
        let out = f(&mut r).map(|s| {
            let a = s.as_ptr() as usize - buf.as_ptr() as usize;
            (a, a + s.len())
        });
        self.state = r.state();
        Ok(out?)
    }

    /// A stream over `buf[a..b]`.
    fn sub(&self, (a, b): (usize, usize)) -> Stream {
        Stream { buf: self.buf.clone(), base: self.base, start: a, end: b, state: (0, 0, 0) }
    }
}

/// A field value, with the bytes it was read from.
#[derive(Debug, Clone)]
struct Slot {
    v: V,
    /// Processed bytes (`process:`), parsed into `v` for a user type.
    raw: Option<V>,
    span: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
enum Inst {
    Todo,
    Busy,
    Done(R<Slot>),
}

struct Obj {
    ty: usize,
    parent: Option<usize>,
    /// `None` for a type of another file read from here (as in Kaitai,
    /// `_root` and `_parent` do not cross files).
    root: Option<usize>,
    io: usize,
    is_le: Option<bool>,
    fields: Vec<Option<Slot>>,
    insts: Vec<Inst>,
    span: (Option<usize>, Option<usize>),
    /// The stream's state once the object is read: where lazy instances
    /// without `pos:` read (as compiled parsers do).
    end: Option<(usize, u8, u8)>,
    /// The field being read, and the object it is creating: visible to its
    /// children (`_root.a.b` while `a` is being read).
    reading: Option<(usize, Option<usize>)>,
}

/// Where an expression is evaluated.
#[derive(Clone)]
struct Scope {
    obj: usize,
    /// The stream read from.
    io: usize,
    /// `_io` in expressions: the object's own stream (they differ for an
    /// instance with `io:`).
    own_io: usize,
    /// `_` in `repeat-until` and `valid`.
    it: Option<V>,
    index: Option<i64>,
    /// What user types read here see as `_parent` (`parent:`).
    child_parent: Option<usize>,
}

/// Nested types read at most (a recursive spec would overflow the stack).
const MAX_DEPTH: u32 = 256;

struct Interp<'c> {
    c: &'c Compiler<'c>,
    objs: Vec<Obj>,
    streams: Vec<Stream>,
    depth: u32,
    /// What was read of a field whose reading failed (shown in the tree).
    partial: Option<V>,
    error_at: Option<usize>,
    /// (type, field) of the innermost field that failed.
    error_field: Option<(String, String)>,
    /// Repeated fields being read: (object, name, elements so far); inside
    /// the loop, the field's name means these elements.
    building: Vec<(usize, &'c str, Vec<V>)>,
}

thread_local! {
    static NAMES: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

/// A `&'static str` for a name of the spec: trees hold static names. Each
/// distinct name is kept once.
fn intern(s: &str) -> &'static str {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        match n.get(s) {
            Some(x) => x,
            None => {
                let x: &'static str = Box::leak(s.to_string().into_boxed_str());
                n.insert(x);
                x
            }
        }
    })
}

impl<'c> Interp<'c> {
    // -- reading ------------------------------------------------------------

    /// Reads an object of type `ty` from stream `io`; on failure the object
    /// keeps what was read.
    fn read_obj(&mut self, ty: usize, io: usize, parent: Option<usize>, args: Vec<V>) -> R<usize> {
        let c = self.c;
        let t = &c.types[ty];
        // `_root`: the root object of the file defining the type.
        let file_root = c.root_of(ty);
        let ancestor = |mut a: Option<usize>| {
            while let Some(x) = a {
                if self.objs[x].ty == file_root {
                    return Some(x);
                }
                a = self.objs[x].parent;
            }
            None
        };
        let root = ancestor(parent.and_then(|p| self.objs[p].root)).or_else(|| ancestor(parent));
        let id = self.objs.len();
        let root = root.or((ty == file_root).then_some(id));
        self.objs.push(Obj {
            ty,
            parent,
            root,
            io,
            is_le: None,
            fields: vec![None; t.fields.len()],
            insts: vec![Inst::Todo; t.instances.len()],
            span: (self.streams[io].abs(), None),
            end: None,
            reading: None,
        });
        if let Some(p) = parent {
            if let Some((_, child @ None)) = &mut self.objs[p].reading {
                *child = Some(id);
            }
        }
        let r = self.read_body(id, args);
        self.objs[id].span.1 = self.streams[io].abs();
        self.objs[id].end = Some(self.streams[io].state);
        if r.is_err() {
            self.partial = Some(V::Obj(id));
        }
        r.map(|()| id)
    }

    fn read_body(&mut self, id: usize, args: Vec<V>) -> R<()> {
        let c = self.c;
        let t = &c.types[self.objs[id].ty];
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            fail!("types nested more than {MAX_DEPTH} levels deep");
        }
        let mut args = args.into_iter();
        for (i, f) in t.fields.iter().enumerate().filter(|(_, f)| f.param) {
            let v = args.next().ok_or_else(|| E::Msg(format!("missing argument `{}`", f.ks_id)))?;
            self.objs[id].fields[i] = Some(Slot { v, raw: None, span: None });
        }
        let scope = self.scope(id);
        self.objs[id].is_le = match &t.endian {
            TypeEndian::Fixed(e) => Some(*e == Endian::Le),
            TypeEndian::None => None,
            TypeEndian::Inherited => self.objs[id].parent.and_then(|p| self.objs[p].is_le),
            TypeEndian::Computed { on, cases } => {
                let on = self.eval(&scope, on)?;
                let mut le = None;
                for (key, e) in cases {
                    let default = matches!(key, Expr::Name(n) if n == "_");
                    let hit = default || {
                        let k = self.eval(&scope, key)?;
                        self.equal(&on, &k)?
                    };
                    if hit {
                        le = Some(*e == Endian::Le);
                        break;
                    }
                }
                Some(le.ok_or(kaitai_rt::Error::UndecidedEndianness)?)
            }
        };
        for (i, f) in t.fields.iter().enumerate().filter(|(_, f)| !f.param) {
            let io = self.objs[id].io;
            // Bit fields may start in a byte already begun.
            let start = match f.elem {
                ElemTy::Bits(..) => self.streams[io].bit_abs(),
                _ => self.streams[io].abs(),
            };
            self.partial = None;
            self.objs[id].reading = Some((i, None));
            let r = self.read_field(&scope, f);
            self.objs[id].reading = None;
            let span = start.zip(self.streams[io].abs());
            match r {
                Ok(mut slot) => {
                    slot.span = span;
                    self.objs[id].fields[i] = Some(slot);
                }
                Err(e) => {
                    // The start of the innermost field that failed.
                    if self.error_at.is_none() {
                        self.error_at = start.or_else(|| self.streams[io].abs());
                    }
                    if self.error_field.is_none() {
                        self.error_field = Some((t.path.last().unwrap_or(&t.ns).to_string(), f.ks_id.clone()));
                    }
                    if let Some(v) = self.partial.take() {
                        self.objs[id].fields[i] = Some(Slot { v, raw: None, span });
                    }
                    self.depth -= 1;
                    return Err(e);
                }
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn scope(&self, obj: usize) -> Scope {
        let io = self.objs[obj].io;
        Scope { obj, io, own_io: io, it: None, index: None, child_parent: Some(obj) }
    }

    /// Reads a field (condition, repetition, processing, validation).
    fn read_field(&mut self, scope: &Scope, f: &'c Field) -> R<Slot> {
        let mut s = scope.clone();
        if let Some(cond) = &f.cond {
            if !self.eval(&s, cond)?.bool()? {
                return Ok(Slot { v: V::Null, raw: None, span: None });
            }
        }
        if let Some(p) = &f.parent {
            s.child_parent = match self.eval(&s, p)? {
                V::Obj(o) => Some(o),
                V::Bool(false) | V::Null => None,
                other => fail!("`parent` must be a struct, found {}", other.kind()),
            };
        }
        if matches!(f.repeat, Repeat::None) {
            let (v, raw) = self.read_one(&s, f)?;
            return Ok(Slot { v, raw, span: None });
        }
        let mut raws = Vec::new();
        let n = match &f.repeat {
            Repeat::Expr(e) => Some(kaitai_rt::to_usize(self.eval(&s, e)?.int()?)?),
            _ => None,
        };
        self.building.push((s.obj, &f.ks_id, Vec::new()));
        let r = self.repeat(&mut s, f, n, &mut raws);
        let (_, _, mut items) = self.building.pop().expect("pushed above");
        if let Err(e) = r {
            items.extend(self.partial.take());
            self.partial = Some(V::Arr(Rc::new(items)));
            return Err(e);
        }
        let raw = (!raws.is_empty()).then(|| V::Arr(Rc::new(raws)));
        Ok(Slot { v: V::Arr(Rc::new(items)), raw, span: None })
    }

    /// The loop of a repeated field; elements go to `building`.
    fn repeat(&mut self, s: &mut Scope, f: &'c Field, n: Option<usize>, raws: &mut Vec<V>) -> R<()> {
        loop {
            let count = self.building.last().map_or(0, |b| b.2.len());
            let eof = self.streams[s.io].with(|r| Ok(r.is_eof()))?;
            match (&f.repeat, n) {
                (_, Some(n)) if count >= n => return Ok(()),
                (Repeat::Eos, _) if eof => return Ok(()),
                _ => {}
            }
            s.index = Some(count as i64);
            let mark = self.streams[s.io].state;
            self.partial = None;
            let (v, raw) = self.read_one(s, f)?;
            if matches!(f.repeat, Repeat::Eos) && self.streams[s.io].state == mark {
                return Err(kaitai_rt::Error::NoProgress { pos: mark.0 }.into());
            }
            self.building.last_mut().expect("building").2.push(v.clone());
            raws.extend(raw);
            if let Repeat::Until(e) = &f.repeat {
                s.it = Some(v);
                if self.eval(s, e)?.bool()? {
                    return Ok(());
                }
            }
        }
    }

    /// One element of a field, processed and validated.
    fn read_one(&mut self, s: &Scope, f: &'c Field) -> R<(V, Option<V>)> {
        let (v, raw) = match &f.process {
            None => (self.read_elem(s, &f.elem, false)?, None),
            Some(p) => {
                let bytes = self.read_raw(s, &f.elem)?;
                let out: Rc<[u8]> = Rc::from(self.process(s, p, &bytes)?);
                let v = match &f.elem {
                    ElemTy::User { .. } | ElemTy::Switch(_) => {
                        self.streams.push(Stream::new(out.clone(), None));
                        let io = self.streams.len() - 1;
                        let sub = Scope { io, own_io: io, ..s.clone() };
                        self.read_elem(&sub, &f.elem, true)?
                    }
                    ElemTy::Str(_, enc) => V::Str(decode(&out, enc)?.into()),
                    _ => V::Bytes(out.clone()),
                };
                (v, Some(V::Bytes(out)))
            }
        };
        let vs = Scope { it: Some(v.clone()), ..s.clone() };
        for check in &f.valid {
            let ok = match check {
                Valid::Expr(e) => self.eval(&vs, e)?.bool()?,
                Valid::InEnum => matches!(v, V::Enum(id, x) if self.c.enums[id].variants.iter().any(|m| m.0 == x)),
            };
            if !ok {
                // Shown in the partial tree.
                self.partial = Some(v.clone());
                let field = intern(&f.ks_id);
                return Err(kaitai_rt::Error::ValidationFailed { field }.into());
            }
        }
        Ok((v, raw))
    }

    /// The bytes a processed field is read from.
    fn read_raw(&mut self, s: &Scope, elem: &'c ElemTy) -> R<Rc<[u8]>> {
        let (a, b) = match elem {
            ElemTy::User { size: Some(size), .. } => self.sized(s, size)?,
            ElemTy::Switch(sid) => match &self.c.switches[*sid].size {
                Some(size) => self.sized(s, size)?,
                None => fail!("a processed switch-on needs a size"),
            },
            ElemTy::Bytes(spec) | ElemTy::Str(spec, _) => self.read_bytes(s, spec)?,
            _ => fail!("`process` needs a size"),
        };
        Ok(Rc::from(&self.streams[s.io].buf[a..b]))
    }

    fn process(&mut self, s: &Scope, p: &'c Process, b: &[u8]) -> R<Vec<u8>> {
        Ok(match p {
            Process::Zlib => kaitai_rt::process_zlib(b)?,
            Process::Xor(k) => match self.eval(s, k)? {
                V::Bytes(k) => kaitai_rt::process_xor_many(b, &k),
                k => kaitai_rt::process_xor_one(b, k.int()? as u8),
            },
            Process::Rol { amount, right } => {
                let n = self.eval(s, amount)?.int()?;
                kaitai_rt::process_rotate_left(b, if *right { -n } else { n })
            }
            Process::Custom { path, .. } => fail!("custom processor `{}` is not available here", path.join(".")),
        })
    }

    /// Range of the bytes of a sized element in the current stream.
    fn sized(&mut self, s: &Scope, size: &'c UserSize) -> R<(usize, usize)> {
        match size {
            UserSize::Size(e) => {
                let n = kaitai_rt::to_usize(self.eval(s, e)?.int()?)?;
                self.streams[s.io].take(|r| r.read_bytes(n))
            }
            UserSize::Eos => self.streams[s.io].take(|r| Ok(r.read_bytes_full())),
            UserSize::Bytes(spec) => self.read_bytes(s, spec),
        }
    }

    fn read_bytes(&mut self, s: &Scope, spec: &'c BytesSpec) -> R<(usize, usize)> {
        let io = &mut self.streams[s.io];
        let (a, b) = match &spec.source {
            BytesSource::Owned => fail!("owned bytes are never read"),
            BytesSource::Contents(v) => {
                let pos = io.state.0;
                let (a, b) = io.take(|r| r.read_bytes(v.len()))?;
                if io.buf[a..b] != v[..] {
                    let got = &io.buf[a..b];
                    fail!("invalid fixed contents at position {pos}: expected {v:02x?}, got {got:02x?}");
                }
                (a, b)
            }
            BytesSource::Size(e) => {
                let n = kaitai_rt::to_usize(self.eval(s, e)?.int()?)?;
                self.streams[s.io].take(|r| r.read_bytes(n))?
            }
            BytesSource::Eos => io.take(|r| Ok(r.read_bytes_full()))?,
            &BytesSource::Term { term, include, consume, eos_error } => {
                io.take(|r| r.read_bytes_term(term, include, consume, eos_error))?
            }
            BytesSource::TermMulti { term, include, consume, eos_error } => {
                io.take(|r| r.read_bytes_term_multi(term, *include, *consume, *eos_error))?
            }
        };
        let buf = &self.streams[s.io].buf[a..b];
        let len = match (spec.terminate, spec.pad_right) {
            (Some((t, inc)), pad) if spec.term_width == 2 => {
                kaitai_rt::bytes_terminate_or_strip_units(buf, &[t, t], inc, pad).len()
            }
            (Some((t, inc)), pad) => kaitai_rt::bytes_terminate_or_strip(buf, t, inc, pad).len(),
            (None, Some(p)) => kaitai_rt::bytes_strip_right(buf, p).len(),
            (None, None) => buf.len(),
        };
        Ok((a, a + len))
    }

    /// Reads an element; `in_sub`: the stream is already the element's own
    /// (processed bytes), so its size is not applied again.
    fn read_elem(&mut self, s: &Scope, elem: &'c ElemTy, in_sub: bool) -> R<V> {
        let c = self.c;
        Ok(match elem {
            ElemTy::Prim(p) => {
                let m = match &p.dyn_methods {
                    Some((le, be)) => match self.objs[s.obj].is_le {
                        Some(true) => le,
                        Some(false) => be,
                        None => fail!("undecided endianness"),
                    },
                    None => &p.method,
                };
                read_prim(&mut self.streams[s.io], m)?
            }
            &ElemTy::Bits(n, e) => {
                let v = self.streams[s.io].with(|r| match e {
                    Endian::Be => r.read_bits_int_be(n),
                    Endian::Le => r.read_bits_int_le(n),
                })?;
                if n == 1 {
                    V::Bool(v != 0)
                } else {
                    V::Int(v.into())
                }
            }
            ElemTy::Bytes(spec) => {
                let (a, b) = self.read_bytes(s, spec)?;
                V::Bytes(Rc::from(&self.streams[s.io].buf[a..b]))
            }
            ElemTy::Str(spec, enc) => {
                let (a, b) = self.read_bytes(s, spec)?;
                V::Str(decode(&self.streams[s.io].buf[a..b], enc)?.into())
            }
            ElemTy::Enum { src, id } => V::Enum(
                *id,
                match self.read_elem(s, src, in_sub)? {
                    V::Bool(b) => i64::from(b),
                    v => v.int()?,
                },
            ),
            ElemTy::User { id, size, args, .. } => {
                let args = args.iter().map(|a| self.eval(s, a)).collect::<R<Vec<_>>>()?;
                let io = match size {
                    Some(size) if !in_sub => {
                        let range = self.sized(s, size)?;
                        let sub = self.streams[s.io].sub(range);
                        self.streams.push(sub);
                        self.streams.len() - 1
                    }
                    _ => s.io,
                };
                // `_parent` does not cross files either.
                let same_file = c.types[*id].ns == c.types[self.objs[s.obj].ty].ns;
                V::Obj(self.read_obj(*id, io, s.child_parent.filter(|_| same_file), args)?)
            }
            ElemTy::Switch(sid) => {
                let sw = &c.switches[*sid];
                let on = self.eval(s, &sw.on)?;
                let mut chosen = None;
                for (key, vi) in &sw.arms {
                    let k = self.eval(s, key)?;
                    if self.equal(&on, &k)? {
                        chosen = Some(*vi);
                        break;
                    }
                }
                if chosen.is_none() {
                    if let SwitchFallback::Default(vi) = sw.fallback {
                        chosen = Some(vi);
                    }
                }
                let mut sub = s.clone();
                if let (Some(size), false) = (&sw.size, in_sub) {
                    let range = self.sized(s, size)?;
                    let st = self.streams[s.io].sub(range);
                    self.streams.push(st);
                    sub.io = self.streams.len() - 1;
                }
                match chosen {
                    Some(vi) => self.read_elem(&sub, &sw.variants[vi].1, false)?,
                    None if matches!(sw.fallback, SwitchFallback::Raw) => {
                        let (a, b) = self.streams[sub.io].take(|r| Ok(r.read_bytes_full()))?;
                        V::Bytes(Rc::from(&self.streams[sub.io].buf[a..b]))
                    }
                    None => V::Null,
                }
            }
            ElemTy::Stream => fail!("a stream is never read"),
        })
    }

    // -- instances ------------------------------------------------------------

    fn instance(&mut self, obj: usize, k: usize) -> R<Slot> {
        match &self.objs[obj].insts[k] {
            Inst::Done(r) => return r.clone(),
            Inst::Busy => {
                let name = &self.c.types[self.objs[obj].ty].instances[k].ks_id;
                fail!("instance `{name}` depends on itself")
            }
            Inst::Todo => {}
        }
        self.objs[obj].insts[k] = Inst::Busy;
        // Once the object is read, its stream is where it ends, wherever the
        // objects sharing that stream left it (compiled code does the same).
        let o = &self.objs[obj];
        let (io, end) = (o.io, o.end);
        let back = self.streams[io].state;
        self.streams[io].state = end.unwrap_or(back);
        let r = self.eval_instance(obj, k);
        if end.is_some() {
            self.streams[io].state = back;
        }
        self.objs[obj].insts[k] = Inst::Done(r.clone());
        r
    }

    fn eval_instance(&mut self, obj: usize, k: usize) -> R<Slot> {
        let c = self.c;
        let inst = &c.types[self.objs[obj].ty].instances[k];
        let s = self.scope(obj);
        match &inst.kind {
            InstKind::Value { expr, enum_id, cond } => {
                if let Some(cond) = cond {
                    if !self.eval(&s, cond)?.bool()? {
                        return Ok(Slot { v: V::Null, raw: None, span: None });
                    }
                }
                let v = self.eval(&s, expr)?;
                let v = match enum_id {
                    Some(id) => V::Enum(*id, v.int()?),
                    None => v,
                };
                Ok(Slot { v, raw: None, span: None })
            }
            InstKind::Parse { field, pos, io } => {
                if let Some(cond) = &field.cond {
                    if !self.eval(&s, cond)?.bool()? {
                        return Ok(Slot { v: V::Null, raw: None, span: None });
                    }
                }
                let io = match io {
                    Some(e) => match self.eval(&s, e)? {
                        V::Io(i) => i,
                        other => fail!("`io` must be a stream, found {}", other.kind()),
                    },
                    None => s.io,
                };
                let pos = pos.as_ref().map(|p| self.eval(&s, p).and_then(|v| v.int())).transpose()?;
                // Read from a copy: the stream itself does not move.
                let mut st = self.streams[io].clone();
                if io == self.objs[obj].io {
                    st.state = self.objs[obj].end.unwrap_or(st.state);
                }
                if let Some(p) = pos {
                    st.with(|r| r.seek(kaitai_rt::to_usize(p)?))?;
                }
                self.streams.push(st);
                let io = self.streams.len() - 1;
                let start = self.streams[io].abs();
                let mut slot = self.read_field(&Scope { io, ..s }, field)?;
                slot.span = start.zip(self.streams[io].abs());
                Ok(slot)
            }
        }
    }

    // -- expressions ----------------------------------------------------------

    fn eval(&mut self, s: &Scope, e: &Expr) -> R<V> {
        let c = self.c;
        Ok(match e {
            Expr::Int(v) => V::Int(*v),
            Expr::Float(f) => V::Float(*f),
            Expr::Bool(b) => V::Bool(*b),
            Expr::Str(x) => V::Str(x.as_str().into()),
            Expr::Array(items) => {
                let vs = items.iter().map(|i| self.eval(s, i)).collect::<R<Vec<_>>>()?;
                let byte = |v: &V| matches!(v, V::Int(i) if (0..=255).contains(i));
                if !vs.is_empty() && vs.iter().all(byte) {
                    V::Bytes(vs.iter().map(|v| v.int().map(|i| i as u8)).collect::<R<Vec<u8>>>()?.into())
                } else {
                    V::Arr(Rc::new(vs))
                }
            }
            Expr::Name(n) => self.name(s, n)?,
            Expr::EnumRef { path, value } => {
                let segs: Vec<&str> = path.iter().map(String::as_str).collect();
                let id = c.resolve_enum(self.objs[s.obj].ty, &segs, "")?;
                match c.enums[id].variants.iter().find(|m| m.3 == *value) {
                    Some(m) => V::Enum(id, m.0),
                    None => fail!("`{value}` is not in enum `{}`", c.enums[id].doc_path),
                }
            }
            Expr::Unary { op, e } => match (op, self.eval(s, e)?) {
                (UnOp::Neg, V::Int(i)) => V::Int((i as i64).wrapping_neg().into()),
                (UnOp::Neg, V::Float(f)) => V::Float(-f),
                (UnOp::BitNot, V::Int(i)) => V::Int((!(i as i64)).into()),
                (UnOp::Not, V::Bool(b)) => V::Bool(!b),
                (op, v) => fail!("invalid operator {op:?} on {}", v.kind()),
            },
            Expr::Binary { op, l, r } => self.binary(s, *op, l, r)?,
            Expr::Ternary { cond, then, else_ } => {
                let branch = if self.eval(s, cond)?.bool()? { then } else { else_ };
                self.eval(s, branch)?
            }
            Expr::Attr { e, name } if name == "_sizeof" => V::Int(self.sizeof(s, e)? as i128),
            Expr::Attr { e, name } => {
                let base = self.eval(s, e)?;
                self.attr(base, name)?
            }
            Expr::Call { e, name, args } => {
                let base = self.eval(s, e)?;
                let args = args.iter().map(|a| self.eval(s, a)).collect::<R<Vec<_>>>()?;
                match (&base, name.as_str(), args.as_slice()) {
                    (V::Str(x), "to_i", [radix]) => V::Int(kaitai_rt::str_to_i(x, radix.int()? as u32)?.into()),
                    (V::Str(x), "substring", [a, b]) => V::Str(kaitai_rt::substring(x, a.int()?, b.int()?)?.into()),
                    (V::Bytes(b), "to_s", [V::Str(enc)]) => V::Str(decode(b, &check_encoding(enc, "")?)?.into()),
                    _ => fail!("method `.{name}(...)` is not supported on {}", base.kind()),
                }
            }
            Expr::Index { e, idx } => {
                let (base, i) = (self.eval(s, e)?, self.eval(s, idx)?.int()?);
                match base {
                    V::Arr(a) => kaitai_rt::index(&a, i)?.clone(),
                    V::Bytes(b) => V::Int((*kaitai_rt::index(&b, i)?).into()),
                    other => fail!("cannot index {}", other.kind()),
                }
            }
            Expr::Cast { e, .. } => self.eval(s, e)?,
            Expr::SizeOf { ty, bits } => {
                let bit_endian = Endian::Be;
                let size = match parse_prim(ty, &TypeEndian::Fixed(Endian::Le), bit_endian, "")? {
                    Some(elem) => c.elem_bits(&elem, "")?,
                    None => c.type_bits(c.resolve_type(self.objs[s.obj].ty, ty, "")?, "", 0)?,
                };
                V::Int(if *bits { size } else { size.div_ceil(8) }.into())
            }
            Expr::FString(parts) => {
                let mut out = String::new();
                for p in parts {
                    match p {
                        FPart::Lit(l) => out.push_str(l),
                        FPart::Expr(e) => match self.eval(s, e)? {
                            V::Int(i) => out.push_str(&(i as i64).to_string()),
                            V::Float(f) => out.push_str(&f.to_string()),
                            V::Bool(b) => out.push_str(&b.to_string()),
                            V::Str(x) => out.push_str(&x),
                            other => fail!("cannot interpolate a {} in an f-string", other.kind()),
                        },
                    }
                }
                V::Str(out.into())
            }
        })
    }

    fn name(&mut self, s: &Scope, n: &str) -> R<V> {
        Ok(match n {
            "_" => s.it.clone().ok_or_else(|| E::Msg("`_` is only defined in `repeat-until` and `valid`".into()))?,
            "_index" => V::Int(s.index.ok_or_else(|| E::Msg("`_index` is only defined in a repeat".into()))?.into()),
            "_io" => V::Io(s.own_io),
            _ => self.member(s.obj, n)?,
        })
    }

    /// A field, instance or special member of an object.
    fn member(&mut self, obj: usize, n: &str) -> R<V> {
        let o = &self.objs[obj];
        let t = &self.c.types[o.ty];
        Ok(match n {
            "_io" => V::Io(o.io),
            "_root" => o.root.map_or(V::Null, V::Obj),
            "_sizeof" => match o.span {
                (Some(a), Some(b)) => V::Int((b - a) as i128),
                _ => fail!("the size of this object is unknown"),
            },
            "_parent" => o.parent.map_or(V::Null, V::Obj),
            _ => {
                if let Some((.., items)) = self.building.iter().rev().find(|b| b.0 == obj && b.1 == n) {
                    V::Arr(Rc::new(items.clone()))
                } else if let Some(i) = t.fields.iter().position(|f| f.ks_id == n) {
                    match (&o.fields[i], o.reading) {
                        (Some(slot), _) => slot.v.clone(),
                        (None, Some((r, Some(child)))) if r == i => V::Obj(child),
                        (None, _) => fail!("`{n}` is used before being read"),
                    }
                } else if let Some(k) = t.instances.iter().position(|i| i.ks_id == n) {
                    self.instance(obj, k)?.v
                } else {
                    fail!("`{}` has no field or instance `{n}`", self.c.label(o.ty))
                }
            }
        })
    }

    fn attr(&mut self, base: V, name: &str) -> R<V> {
        let int = |i: i64| V::Int(i.into());
        Ok(match (&base, name) {
            (V::Obj(o), _) => self.member(*o, name)?,
            (V::Io(i), "pos" | "size" | "eof") => {
                let st = &mut self.streams[*i];
                match name {
                    "pos" => int(st.state.0 as i64),
                    "size" => int((st.end - st.start) as i64),
                    _ => V::Bool(st.with(|r| Ok(r.is_eof()))?),
                }
            }
            (V::Int(i), "to_s") => V::Str((*i as i64).to_string().into()),
            (V::Float(f), "to_i") => int(*f as i64),
            (V::Bool(b), "to_i") => int(*b as i64),
            (V::Enum(_, v), "to_i") => int(*v),
            (V::Str(x), "length") => int(x.chars().count() as i64),
            (V::Str(x), "reverse") => V::Str(x.chars().rev().collect::<String>().into()),
            (V::Str(x), "to_i") => int(kaitai_rt::str_to_i(x, 10)?),
            (V::Bytes(b), "size" | "length") => int(b.len() as i64),
            (V::Bytes(b), "first" | "last" | "min" | "max") => {
                let v = match name {
                    "first" => b.first(),
                    "last" => b.last(),
                    "min" => b.iter().min(),
                    _ => b.iter().max(),
                };
                int(i64::from(*v.ok_or(kaitai_rt::Error::IndexOutOfBounds { index: 0, len: 0 })?))
            }
            (V::Arr(a), "size" | "length") => int(a.len() as i64),
            (V::Arr(a), "first" | "last") => {
                let v = if name == "first" { a.first() } else { a.last() };
                v.cloned().ok_or(kaitai_rt::Error::IndexOutOfBounds { index: 0, len: 0 })?
            }
            (V::Arr(a), "min" | "max") => {
                let mut best: Option<V> = None;
                for v in a.iter() {
                    let better = match &best {
                        None => true,
                        Some(b) => {
                            let o = self.compare(v, b)?;
                            if name == "min" {
                                o == Ordering::Less
                            } else {
                                o == Ordering::Greater
                            }
                        }
                    };
                    if better {
                        best = Some(v.clone());
                    }
                }
                best.ok_or(kaitai_rt::Error::IndexOutOfBounds { index: 0, len: 0 })?
            }
            _ => fail!("`.{name}` is not supported on {}", base.kind()),
        })
    }

    /// `x._sizeof`: the bytes a field or an object was read from.
    fn sizeof(&mut self, s: &Scope, e: &Expr) -> R<usize> {
        let (obj, field) = match e {
            Expr::Name(n) => (s.obj, Some(n.as_str())),
            Expr::Attr { e, name } => match self.eval(s, e)? {
                V::Obj(o) => (o, Some(name.as_str())),
                _ => (s.obj, None),
            },
            _ => (s.obj, None),
        };
        let o = &self.objs[obj];
        if let Some(i) = field.and_then(|n| self.c.types[o.ty].fields.iter().position(|f| f.ks_id == n)) {
            if let Some(Some((a, b))) = o.fields[i].as_ref().map(|s| s.span) {
                return Ok(b - a);
            }
        }
        match self.eval(s, e)? {
            V::Obj(o) => match self.objs[o].span {
                (Some(a), Some(b)) => Ok(b - a),
                _ => fail!("the size of this object is unknown"),
            },
            V::Bytes(b) => Ok(b.len()),
            other => fail!("cannot take `._sizeof` of a {}", other.kind()),
        }
    }

    fn binary(&mut self, s: &Scope, op: BinOp, l: &Expr, r: &Expr) -> R<V> {
        if matches!(op, BinOp::And | BinOp::Or) {
            let a = self.eval(s, l)?.bool()?;
            if a == (op == BinOp::Or) {
                return Ok(V::Bool(a));
            }
            return Ok(V::Bool(self.eval(s, r)?.bool()?));
        }
        let (a, b) = (self.eval(s, l)?, self.eval(s, r)?);
        if op.is_comparison() {
            let res = if matches!(op, BinOp::Eq | BinOp::Ne) {
                let eq = self.equal(&a, &b)?;
                if op == BinOp::Eq {
                    eq
                } else {
                    !eq
                }
            } else {
                let o = self.compare(&a, &b)?;
                match op {
                    BinOp::Lt => o == Ordering::Less,
                    BinOp::Le => o != Ordering::Greater,
                    BinOp::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }
            };
            return Ok(V::Bool(res));
        }
        Ok(match (&a, &b) {
            (V::Str(x), V::Str(y)) if op == BinOp::Add => V::Str(format!("{x}{y}").into()),
            (V::Int(_), V::Int(_)) => {
                let (x, y) = (a.int()?, b.int()?);
                V::Int(
                    match op {
                        BinOp::Add => x.wrapping_add(y),
                        BinOp::Sub => x.wrapping_sub(y),
                        BinOp::Mul => x.wrapping_mul(y),
                        BinOp::Div => kaitai_rt::ops::div(x, y)?,
                        BinOp::Mod => kaitai_rt::ops::modulo(x, y)?,
                        BinOp::Shl => x.wrapping_shl(y as u32),
                        BinOp::Shr => x.wrapping_shr(y as u32),
                        BinOp::BitAnd => x & y,
                        BinOp::BitOr => x | y,
                        _ => x ^ y,
                    }
                    .into(),
                )
            }
            (V::Bool(x), V::Bool(y)) if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) => {
                V::Bool(match op {
                    BinOp::BitAnd => x & y,
                    BinOp::BitOr => x | y,
                    _ => x ^ y,
                })
            }
            (V::Int(_) | V::Float(_), V::Int(_) | V::Float(_))
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod) =>
            {
                let (x, y) = (a.float()?, b.float()?);
                V::Float(match op {
                    BinOp::Add => x + y,
                    BinOp::Sub => x - y,
                    BinOp::Mul => x * y,
                    BinOp::Div => x / y,
                    _ => x % y,
                })
            }
            _ => fail!("invalid operator {op:?} between {} and {}", a.kind(), b.kind()),
        })
    }

    fn equal(&mut self, a: &V, b: &V) -> R<bool> {
        Ok(match (a, b) {
            (V::Bool(x), V::Bool(y)) => x == y,
            (V::Obj(x), V::Obj(y)) => x == y,
            (V::Null, V::Null) => true,
            (V::Null, _) | (_, V::Null) => false,
            _ => self.compare(a, b)? == Ordering::Equal,
        })
    }

    fn compare(&mut self, a: &V, b: &V) -> R<Ordering> {
        Ok(match (a, b) {
            (V::Int(_) | V::Enum(..), V::Int(_) | V::Enum(..)) => a.int()?.cmp(&b.int()?),
            (V::Int(_) | V::Float(_), V::Int(_) | V::Float(_)) => {
                a.float()?.partial_cmp(&b.float()?).unwrap_or(Ordering::Equal)
            }
            (V::Str(x), V::Str(y)) => x.cmp(y),
            (V::Bytes(x), V::Bytes(y)) => x.cmp(y),
            (V::Bool(x), V::Bool(y)) => x.cmp(y),
            _ => fail!("cannot compare {} and {}", a.kind(), b.kind()),
        })
    }

    // -- tree -----------------------------------------------------------------

    fn tree(&mut self, obj: usize, ctx: &mut Ctx) -> tree::Value {
        if ctx.depth == 0 || ctx.max_nodes == 0 {
            return tree::Value::Truncated;
        }
        ctx.depth -= 1;
        ctx.max_nodes -= 1;
        let c = self.c;
        let t = &c.types[self.objs[obj].ty];
        let mut fields = Vec::new();
        for (i, f) in t.fields.iter().enumerate() {
            let Some(slot) = self.objs[obj].fields[i].clone() else { continue };
            let kind = if f.param { FieldKind::Param } else { FieldKind::Seq };
            let name = intern(&f.ks_id);
            let parsed = f.process.is_some() && matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_));
            match &slot.raw {
                // Processed into a user type: the bytes, then the parsed value
                // (both null when absent), as in compiled trees.
                raw if parsed => {
                    let value = raw.as_ref().map_or(tree::Value::Null, |r| self.value(r, ctx));
                    fields.push(tree::Field { name, kind, value, span: slot.span, ty: "" });
                    let value = self.value(&slot.v, ctx);
                    fields.push(tree::Field { name, kind: FieldKind::Processed, value, span: None, ty: "" });
                }
                Some(raw) => {
                    let value = self.value(raw, ctx);
                    fields.push(tree::Field { name, kind, value, span: slot.span, ty: "" });
                }
                None => {
                    let value = self.value(&slot.v, ctx);
                    let ty = intern(&c.edit_type(f));
                    fields.push(tree::Field { name, kind, value, span: slot.span, ty });
                }
            }
        }
        if ctx.instances {
            for (k, inst) in t.instances.iter().enumerate() {
                let (value, span) = match self.instance(obj, k) {
                    Ok(slot) => (self.value(&slot.v, ctx), slot.span),
                    Err(e) => (tree::Value::Error(e.to_string()), None),
                };
                // How it is encoded, when it is read from the data.
                let ty = match &inst.kind {
                    InstKind::Parse { field, .. } => intern(&c.edit_type(field)),
                    _ => "",
                };
                fields.push(tree::Field { name: intern(&inst.ks_id), kind: FieldKind::Instance, value, span, ty });
            }
        }
        ctx.depth += 1;
        let type_name = intern(t.path.last().unwrap_or(&t.ns));
        let span = match self.objs[obj].span {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        tree::Value::Struct(tree::Struct { type_name, fields, span })
    }

    fn value(&mut self, v: &V, ctx: &mut Ctx) -> tree::Value {
        match v {
            V::Int(i) => tree::Value::Int(*i),
            V::Float(f) => tree::Value::Float(*f),
            V::Bool(b) => tree::Value::Bool(*b),
            V::Str(s) => tree::Value::Str(s.to_string()),
            V::Bytes(b) => tree::Value::bytes(b, ctx),
            V::Enum(id, x) => {
                let name = self.c.enums[*id].variants.iter().find(|m| m.0 == *x).map(|m| intern(&m.3));
                tree::Value::Enum { name, value: *x }
            }
            V::Obj(o) => self.tree(*o, ctx),
            V::Arr(items) => {
                let mut out: Vec<_> = items.iter().take(ctx.max_items).map(|i| self.value(i, ctx)).collect();
                if items.len() > ctx.max_items {
                    out.push(tree::Value::More(items.len() - ctx.max_items));
                }
                tree::Value::List(out)
            }
            V::Io(_) | V::Null => tree::Value::Null,
        }
    }
}

/// Reads a number with a `Reader` method (`read_u4le`...).
fn read_prim(st: &mut Stream, m: &str) -> R<V> {
    macro_rules! prims {
        ($($name:literal => $f:ident, $kind:ident;)*) => {
            match m {
                $($name => st.with(|r| r.$f()).map(|v| V::$kind(v.into())),)*
                _ => fail!("unknown read method {m}"),
            }
        };
    }
    prims! {
        "read_u1" => read_u1, Int; "read_s1" => read_s1, Int;
        "read_u2le" => read_u2le, Int; "read_u2be" => read_u2be, Int;
        "read_u4le" => read_u4le, Int; "read_u4be" => read_u4be, Int;
        "read_u8le" => read_u8le, Int; "read_u8be" => read_u8be, Int;
        "read_s2le" => read_s2le, Int; "read_s2be" => read_s2be, Int;
        "read_s4le" => read_s4le, Int; "read_s4be" => read_s4be, Int;
        "read_s8le" => read_s8le, Int; "read_s8be" => read_s8be, Int;
        "read_f4le" => read_f4le, Float; "read_f4be" => read_f4be, Float;
        "read_f8le" => read_f8le, Float; "read_f8be" => read_f8be, Float;
    }
}

fn decode(b: &[u8], enc: &Enc) -> R<String> {
    use kaitai_rt::Encoding as K;
    Ok(match enc {
        Enc::Utf8 | Enc::Ascii => kaitai_rt::bytes_to_str(b)?.to_string(),
        Enc::Label(l) => kaitai_rt::decode_label(b, l)?.into_owned(),
        Enc::Decoded(name) => {
            let e = match *name {
                "Latin1" => K::Latin1,
                "Windows1252" => K::Windows1252,
                "Windows1251" => K::Windows1251,
                "Cp437" => K::Cp437,
                "Utf16Le" => K::Utf16Le,
                "Utf16Be" => K::Utf16Be,
                other => fail!("unknown encoding {other}"),
            };
            kaitai_rt::decode(b, e)?.into_owned()
        }
    })
}
