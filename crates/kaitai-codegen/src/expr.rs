//! Translation of Kaitai expressions into Rust.
//!
//! Convention: integers are always evaluated as `i64`, floats as `f64`. Enum
//! values are handled as integers.

use kaitai_expr::{BinOp, Expr, UnOp};
use proc_macro2::{Literal, TokenStream};
use quote::quote;

use crate::emit::{int_lit, Cx};
use crate::names::{self, ident};
use crate::IoValue;
use crate::{
    bail, check_encoding, parse_prim, BytesSource, BytesSpec, Compiler, CtxKind, CtxParam, ElemTy, Enc, Field,
    InstKind, Instance, Repeat, Result,
};

/// An expression, its type, and whether it must be copied to be returned.
pub(crate) type Value = (TokenStream, ETy, Owned);

/// `a.b.c` where `a` is `_parent` or `_root` -> `["_parent", "b", "c"]`.
/// `_root._io...` is not a chain: the root stream is always available.
fn ctx_chain(base: &Expr, name: &str) -> Option<Vec<String>> {
    let mut chain = match base {
        Expr::Name(n) if n == "_parent" || n == "_root" => vec![n.clone()],
        Expr::Attr { e, name } => ctx_chain(e, name)?,
        _ => return None,
    };
    chain.push(name.to_string());
    if chain[0] == "_root" && chain[1] == "_io" {
        return None;
    }
    Some(chain)
}

/// Rust type of a literal array value (`[i64; 3]`, `[&'static [u8]; 2]`...).
fn lit_array_ty(ety: &ETy) -> TokenStream {
    match ety {
        ETy::Int => quote!(i64),
        ETy::Float => quote!(f64),
        ETy::Bytes => quote!(&'static [u8]),
        ETy::Str => quote!(&'static str),
        ETy::Io => quote!(::kaitai_rt::Reader<'_>),
        ETy::LitArray(e, n) => {
            let t = lit_array_ty(e);
            quote!([#t; #n])
        }
        _ => quote!(()),
    }
}

/// Whether generated tokens are a constant (no reference to the struct,
/// locals, streams or parameters).
fn is_constant(t: &TokenStream) -> bool {
    fn walk(t: TokenStream) -> bool {
        t.into_iter().all(|tt| match tt {
            proc_macro2::TokenTree::Ident(i) => {
                let s = i.to_string();
                !(s == "self" || s == "io" || s.starts_with("f_") || s.starts_with('_'))
            }
            proc_macro2::TokenTree::Group(g) => walk(g.stream()),
            _ => true,
        })
    }
    walk(t.clone())
}

/// A size in bits, as a byte (rounded up) or bit literal.
fn bits_to_lit(bits: u64, in_bits: bool) -> TokenStream {
    let v = if in_bits { bits } else { bits.div_ceil(8) };
    int_lit(v as i64)
}

/// `a.b` -> `["a", "b"]`.
fn chain_names(e: &Expr) -> Vec<String> {
    match e {
        Expr::Name(n) => vec![n.clone()],
        Expr::Attr { e, name } => {
            let mut v = chain_names(e);
            v.push(name.clone());
            v
        }
        other => unreachable!("context chains only contain names: {other:?}"),
    }
}

/// `["a", "b"]` -> `a.b`.
fn chain_from(names: &[String]) -> Expr {
    let mut e = Expr::Name(names[0].clone());
    for n in &names[1..] {
        e = Expr::Attr { e: Box::new(e), name: n.clone() };
    }
    e
}

/// `e` + `a.b` -> `e.a.b`, for any expression `e`.
pub(crate) fn prefix_expr(e: &Expr, rest: &Expr) -> Expr {
    match rest {
        Expr::Name(n) => Expr::Attr { e: Box::new(e.clone()), name: n.clone() },
        Expr::Attr { e: inner, name } => Expr::Attr { e: Box::new(prefix_expr(e, inner)), name: name.clone() },
        other => unreachable!("context chains only contain names: {other:?}"),
    }
}

/// `base` + `a.b` -> `base.a.b`.
pub(crate) fn chain_expr(base: &str, rest: &Expr) -> Expr {
    match rest {
        Expr::Name(n) => Expr::Attr { e: Box::new(Expr::Name(base.to_string())), name: n.clone() },
        Expr::Attr { e, name } => Expr::Attr { e: Box::new(chain_expr(base, e)), name: name.clone() },
        other => unreachable!("context chains only contain names: {other:?}"),
    }
}

/// Expansion limit for instances that reference each other.
const MAX_DEPTH: u8 = 32;

#[derive(Debug, Clone)]
pub(crate) enum ETy {
    Int,
    Float,
    Bool,
    Bytes,
    Str,
    /// Reference to a generated struct.
    User(usize),
    /// Reference to a `Vec` of elements.
    Array(Box<ElemTy>),
    Io,
    /// `_root` (only `_root._io` is supported).
    Root,
    /// Reference to a `switch-on` enum (opaque in expressions).
    Opaque(usize),
    /// A value of an enum (an `i64` in the generated expression): only
    /// comparable with the same enum, `.to_i` gives the integer.
    Enum(usize),
    /// A literal array (`[T; N]` value) of integers, floats, byte arrays or
    /// literal arrays.
    LitArray(Box<ETy>, usize),
}

impl ETy {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            ETy::Int => "integer",
            ETy::Float => "float",
            ETy::Bool => "boolean",
            ETy::Bytes => "bytes",
            ETy::Str => "string",
            ETy::User(_) => "user type",
            ETy::Array(_) => "array",
            ETy::Io => "stream",
            ETy::Root => "_root",
            ETy::Opaque(_) => "switch-on value",
            ETy::LitArray(..) => "literal array",
            ETy::Enum(_) => "enum value",
        }
    }
    fn is_num(&self) -> bool {
        matches!(self, ETy::Int | ETy::Float)
    }
}

type Typed = (TokenStream, ETy);
/// (Rust type, value) of a method result.
pub(crate) type Typed2 = (TokenStream, TokenStream);

/// How a `value` instance method returns its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owned {
    /// By value or as a borrow of `self` / the input.
    No,
    /// The value borrows a temporary: returned as an owned copy.
    Bytes,
    Str,
    Struct,
    /// A struct parsed from a buffer owned by `self`: returned by value,
    /// borrowing `self`.
    SelfStruct,
}

/// Where a processed user field lives.
enum PlaceOf {
    /// A local `Vec<u8>` of the type being parsed.
    Local,
    /// A struct value with a parsing method (`self`, `(&f_hdr)`...).
    Recv(TokenStream),
}

fn to_f64(t: TokenStream, ty: &ETy) -> TokenStream {
    match ty {
        ETy::Int => quote!((#t as f64)),
        _ => t,
    }
}

fn op_tokens(op: BinOp) -> TokenStream {
    match op {
        BinOp::Add => quote!(+),
        BinOp::Sub => quote!(-),
        BinOp::Mul => quote!(*),
        BinOp::Div => quote!(/),
        BinOp::Mod => quote!(%),
        BinOp::Shl => quote!(<<),
        BinOp::Shr => quote!(>>),
        BinOp::BitAnd => quote!(&),
        BinOp::BitOr => quote!(|),
        BinOp::BitXor => quote!(^),
        BinOp::Eq => quote!(==),
        BinOp::Ne => quote!(!=),
        BinOp::Lt => quote!(<),
        BinOp::Le => quote!(<=),
        BinOp::Gt => quote!(>),
        BinOp::Ge => quote!(>=),
        BinOp::And => quote!(&&),
        BinOp::Or => quote!(||),
    }
}

impl Compiler<'_> {
    /// Rust type returned by a `value:` instance method.
    pub(crate) fn ety_rust_ty(&self, ety: &ETy, what: &str) -> Result<TokenStream> {
        Ok(match ety {
            ETy::Int => quote!(i64),
            ETy::Float => quote!(f64),
            ETy::Bool => quote!(bool),
            ETy::Str => quote!(&str),
            ETy::Bytes => quote!(&[u8]),
            ETy::User(id) => {
                let n = ident(&self.types[*id].rust_name);
                if self.types[*id].needs_lt {
                    quote!(&#n<'a>)
                } else {
                    quote!(&#n)
                }
            }
            ETy::Array(el) => {
                let t = self.elem_rust_ty(el);
                quote!(&[#t])
            }
            ETy::Opaque(sid) => {
                let sw = &self.switches[*sid];
                let n = ident(&sw.rust_name);
                if sw.needs_lt {
                    quote!(&#n<'a>)
                } else {
                    quote!(&#n)
                }
            }
            ETy::LitArray(..) => lit_array_ty(ety),
            ETy::Enum(eid) => {
                let e = ident(&self.enums[*eid].rust_name);
                quote!(#e)
            }
            // A copy of the stream (cheap).
            ETy::Io => quote!(::kaitai_rt::Reader<'a>),
            ETy::Root => bail!("{what}: an instance cannot return a {}", ety.name()),
        })
    }

    /// Access to an instance of type `uid`.
    ///
    /// `recv` is the method receiver (`self`, `(&f_hdr)`...). `None` means
    /// that this type is currently being parsed: the instance is then
    /// inlined into the parsing code.
    /// Arguments of a call to an instance method of `uid`: its `_parent` /
    /// `_root` values, evaluated in the caller's context. `own` is true when
    /// the receiver is `self` (the caller forwards its own arguments).
    /// Records that the instance method being generated uses a context
    /// argument.
    fn use_lazy(&self, cx: &Cx, key: &str) {
        if let Some(inst) = cx.cur_inst {
            self.inst_uses.borrow_mut().entry((cx.tid, inst.to_string())).or_default().insert(key.to_string());
        }
    }

    /// Remembers that `value` (a struct or array) is a field of `owner`.
    fn set_owner(&self, cx: &Cx, value: &TokenStream, owner: TokenStream, owner_tid: usize) {
        self.owners.borrow_mut().insert((cx.tid, value.to_string()), (owner, owner_tid));
    }

    fn owner_of(&self, cx: &Cx, value: &TokenStream) -> Option<(TokenStream, usize)> {
        self.owners.borrow().get(&(cx.tid, value.to_string())).cloned()
    }

    pub(crate) fn method_args(&self, uid: usize, inst: &str, recv: &TokenStream, cx: &Cx) -> Result<Vec<TokenStream>> {
        let own = recv.to_string() == "self";
        let mut out = Vec::new();
        for p in self.lazy_args_of(uid, inst) {
            let owner = if p.root || own { None } else { self.owner_of(cx, recv) };
            let (t, aty) = if let Some((ot, otid)) = owner {
                // The receiver is a field of `ot`: that is its `_parent`.
                let mut v = (ot, ETy::User(otid));
                for name in chain_names(&p.rest) {
                    v = self.attr_of(v.0, v.1, &name, cx)?;
                }
                v
            } else {
                let arg = if p.root {
                    if self.root_of(uid) == cx.tid {
                        p.rest.clone()
                    } else {
                        chain_expr("_root", &p.rest)
                    }
                } else if own || !self.parents[uid].contains(&cx.tid) {
                    // The receiver's parent is not the caller: forward `_parent`.
                    chain_expr("_parent", &p.rest)
                } else {
                    p.rest.clone()
                };
                self.expr(&arg, cx)?
            };
            // Structs and arrays already are references; scalars are not.
            let t = match (&p.field.elem, &aty) {
                (ElemTy::Enum { id, .. }, ETy::Int | ETy::Enum(_)) => {
                    let e = ident(&self.enums[*id].rust_name);
                    quote!(#e::from_i64(#t))
                }
                _ => t,
            };
            out.push(if p.field.is_scalar() { quote!(&(#t)) } else { t });
        }
        Ok(out)
    }

    fn instance_value(&self, uid: usize, inst: &Instance, recv: Option<TokenStream>, cx: &Cx) -> Result<Typed> {
        // An instance that needs itself is a cycle: said at once, rather than
        // when the stack is deep.
        let key = (uid, inst.ks_id.clone());
        if self.evaluating.borrow().iter().filter(|k| **k == key).count() > 1 {
            bail!("{}: recursive instances (`{}`)", cx.what, inst.ks_id);
        }
        self.evaluating.borrow_mut().push(key);
        let r = self.instance_value_unguarded(uid, inst, recv, cx);
        self.evaluating.borrow_mut().pop();
        r
    }

    /// Value of instance `inst` of `uid`, in a method of `uid`: its type is
    /// needed wherever it is used. Evaluated once per pass: each use would
    /// evaluate again, several times, all the instances under it.
    fn own_value(&self, uid: usize, inst: &Instance, expr: &Expr, depth: u8) -> Result<Value> {
        let key = (uid, inst.ks_id.clone());
        if let Some(v) = self.values.borrow().get(&key) {
            return Ok(v.clone());
        }
        let label = format!("{}: instance `{}`", self.label(uid), inst.ks_id);
        let scx = Cx::for_self(uid, &self.types[uid].fields, &label, depth);
        let v = self.value_result(expr, &scx)?;
        self.values.borrow_mut().insert(key, v.clone());
        Ok(v)
    }

    fn instance_value_unguarded(
        &self,
        uid: usize,
        inst: &Instance,
        recv: Option<TokenStream>,
        cx: &Cx,
    ) -> Result<Typed> {
        let what = cx.what;
        if cx.depth >= MAX_DEPTH {
            bail!("{what}: recursive instances (`{}`)", inst.ks_id);
        }
        let name = names::method(&inst.ks_id);
        if recv.is_some() {
            self.instance_called.set(true);
        }
        let margs = match &recv {
            Some(r) => self.method_args(uid, &inst.ks_id, r, cx)?,
            None => Vec::new(),
        };
        if cx.writing && !margs.is_empty() {
            bail!("{what}: instance `{}` needs context values, not available when writing", inst.ks_id);
        }
        match (&inst.kind, recv) {
            (InstKind::Value { expr, cond, enum_id }, None) => {
                let icx = Cx { underscore: None, in_repeat: false, depth: cx.depth + 1, ..*cx };
                let (t, ety) = self.expr(expr, &icx)?;
                let ety = match enum_id {
                    Some(eid) => ETy::Enum(*eid),
                    None => ety,
                };
                let depends = self.depends_on_io(uid, expr) || cond.iter().any(|c| self.depends_on_io(uid, c));
                let t = match cond {
                    Some(c) => {
                        let c = self.bool_expr(c, &icx)?;
                        let id = &inst.ks_id;
                        quote!((if #c { #t } else { return Err(::kaitai_rt::Error::MissingField(#id)) }))
                    }
                    None => t,
                };
                // The stream moves: the value is that of the first
                // evaluation, as in Kaitai.
                let ty = match ety {
                    ETy::Int | ETy::Enum(_) => IoValue::Int,
                    ETy::Float => IoValue::Float,
                    ETy::Bool => IoValue::Bool,
                    _ => return Ok((t, ety)),
                };
                if !depends {
                    return Ok((t, ety));
                }
                self.io_values.borrow_mut().insert((uid, inst.ks_id.clone()), ty);
                let slot = ident(&format!("c_{}", inst.ks_id));
                Ok((quote!((*::kaitai_rt::cache(&mut #slot, || -> ::kaitai_rt::Result<_> { Ok(#t) })?)), ety))
            }
            (InstKind::Parse { field, pos, io }, None) => {
                // Evaluated while parsing: computed once (its value may depend
                // on `_io.pos` at that moment) and stored in the struct.
                let icx = Cx { underscore: None, in_repeat: false, depth: cx.depth + 1, ..*cx };
                let block = self.emit_positioned(field, pos.as_ref(), io.as_ref(), &icx)?;
                self.cached.borrow_mut().insert((cx.tid, inst.ks_id.clone()));
                let slot = ident(&format!("c_{}", inst.ks_id));
                self.place_value(
                    quote!((*::kaitai_rt::cache(&mut #slot, || -> ::kaitai_rt::Result<_> { Ok(#block) })?)),
                    field,
                )
            }
            // An own instance yielding a struct: inline its (pure) expression,
            // which keeps track of where the struct comes from.
            (InstKind::Value { expr, cond, enum_id: None }, Some(r))
                if r.to_string() == "self"
                    && matches!(self.own_value(uid, inst, expr, cx.depth + 1)?.1, ETy::User(_) | ETy::Array(_)) =>
            {
                let icx = Cx { underscore: None, in_repeat: false, depth: cx.depth + 1, ..*cx };
                let (t, ety) = self.expr(expr, &icx)?;
                match cond {
                    Some(c) => {
                        let c = self.bool_expr(c, &icx)?;
                        let id = &inst.ks_id;
                        let owner = self.owner_of(cx, &t);
                        let t = quote!((if #c { #t } else { return Err(::kaitai_rt::Error::MissingField(#id)) }));
                        if let Some((ot, otid)) = owner {
                            self.set_owner(cx, &t, ot, otid);
                        }
                        Ok((t, ety))
                    }
                    None => Ok((t, ety)),
                }
            }
            (InstKind::Value { expr, enum_id, cond }, Some(r)) => {
                // Value type: generate the expression in the context of `uid`.
                let (value, ety, owned) = self.own_value(uid, inst, expr, cx.depth + 1)?;
                // A constant (a lookup table...): use it directly.
                if cond.is_none() && enum_id.is_none() && owned == Owned::No && is_constant(&value) {
                    return Ok((value, ety));
                }
                let id = &inst.ks_id;
                let call = match cond {
                    Some(_) => quote!((#r).#name(#(#margs),*)?.ok_or(::kaitai_rt::Error::MissingField(#id))?),
                    None => quote!((#r).#name(#(#margs),*)?),
                };
                if let Some(eid) = enum_id {
                    return Ok((quote!(#call.to_i64()), ETy::Enum(*eid)));
                }
                // The method returns the Rust enum.
                if let ETy::Enum(eid) = ety {
                    return Ok((quote!(#call.to_i64()), ETy::Enum(eid)));
                }
                // An owned result is a temporary here: borrow it.
                Ok(match owned {
                    Owned::No => (call, ety),
                    Owned::Bytes => {
                        self.temp_bytes.set(true);
                        (quote!((&(#call)[..])), ety)
                    }
                    Owned::Str => {
                        self.temp_bytes.set(true);
                        (quote!((&*(#call))), ety)
                    }
                    Owned::Struct | Owned::SelfStruct => {
                        self.temp_struct.set(true);
                        (quote!((&(#call))), ety)
                    }
                })
            }
            (InstKind::Parse { field, .. }, Some(r)) if self.caches(uid, inst) => {
                // Cached: a reference into the receiver.
                self.place_value(quote!((*(#r).#name(#(#margs),*)?)), field)
            }
            (InstKind::Parse { field, .. }, Some(r)) => {
                self.mark_temp(field);
                self.place_value(quote!(((#r).#name(#(#margs),*)?)), field)
            }
        }
    }

    /// `_parent.a.b` / `_root.a.b`: an implicit parameter of the current type
    /// (or, for `_root` inside the root type, a plain field access).
    fn ctx_value(&self, chain: &[String], cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        // `_parent.x._io.size`: pass the stream down, apply `.size` here.
        if let Some(k) = chain.iter().position(|s| s == "_io").filter(|&k| k + 1 < chain.len()) {
            let mut v = self.ctx_value(&chain[..=k], cx)?;
            for name in &chain[k + 1..] {
                v = self.attr_of(v.0, v.1, name, cx)?;
            }
            return Ok(v);
        }
        let (base, rest) = chain.split_first().expect("non-empty chain");
        let rest_expr = chain_from(rest);
        let root = base == "_root";
        let target = if root {
            self.root_of(cx.tid)
        } else {
            // As with the official compiler, `_parent` is resolved within the
            // file defining the type.
            let ns = &self.types[cx.tid].ns;
            let same_file: Vec<usize> =
                self.parents[cx.tid].iter().copied().filter(|&p| self.types[p].ns == *ns).collect();
            match same_file.as_slice() {
                [p] => *p,
                [] if !self.parents[cx.tid].is_empty() => bail!(
                    "{what}: `_parent` of `{}` is unknown in its own file (it is only used from other files)",
                    self.label(cx.tid)
                ),
                [] => bail!("{what}: `{}` has no parent type", self.label(cx.tid)),
                many => {
                    let names: Vec<String> = many.iter().map(|&p| self.label(p)).collect();
                    bail!("{what}: `_parent` is ambiguous, `{}` is used by {}", self.label(cx.tid), names.join(", "))
                }
            }
        };
        // In `_tree`, `_root` values are read from the root it was given.
        if cx.tree_root && root && target != cx.tid {
            let mut v = (quote!((_tree_root.ok_or(::kaitai_rt::Error::MissingField("_root"))?)), ETy::User(target));
            for name in rest {
                v = self.attr_of(v.0, v.1, name, cx)?;
            }
            return Ok(v);
        }
        // `_root` is the current object for the root type, unless it is also
        // nested somewhere (recursion): then instances receive it.
        if root && target == cx.tid && (!cx.self_mode || self.parents[target].is_empty()) {
            return self.expr(&rest_expr, cx);
        }
        // `_root.a.b` seen from the type of `_root.a`, when it is the only
        // object of that type: `a` is the current object.
        if root && rest.len() > 1 && self.parents[cx.tid] == [target] {
            let holders: Vec<&Field> = self.types[target]
                .fields
                .iter()
                .filter(|f| matches!(f.elem, ElemTy::User { id, .. } if id == cx.tid))
                .collect();
            if let [f] = holders.as_slice() {
                if f.ks_id == rest[0] && matches!(f.repeat, Repeat::None) && f.process.is_none() {
                    return self.expr(&chain_from(&rest[1..]), cx);
                }
            }
        }
        if cx.depth >= MAX_DEPTH {
            bail!("{what}: recursive `{base}` references");
        }
        let key = chain.join(".");
        // Already known: a method argument (instances), or a parameter.
        if cx.self_mode {
            let lazy = self.lazy_args.borrow()[cx.tid].iter().find(|p| p.key == key).map(|p| p.field.clone());
            // `_tree` has no method arguments: such values are unavailable.
            if lazy.is_some() && cx.writing {
                bail!("{what}: `{key}` is not available when writing");
            }
            if lazy.is_some() && cx.tree_root {
                bail!("{what}: `{key}` is not available in a tree");
            }
            if let Some(f) = lazy {
                self.use_lazy(cx, &key);
                let arg = names::local(&f.ks_id);
                return self.place_value(quote!((*#arg)), &f);
            }
        }
        let existing = {
            let mut ctx = self.ctx_params.borrow_mut();
            // Methods only see stored values; `_read` sees stored and references.
            ctx[cx.tid]
                .iter_mut()
                .find(|p| p.key == key && (p.kind == CtxKind::Stored || (p.kind == CtxKind::Ref && !cx.self_mode)))
                .map(|p| {
                    p.parse_use |= !cx.self_mode && !cx.lazy_forward;
                    (p.field.clone(), p.kind)
                })
        };
        // Forwarding, while parsing, a value a callee only needs in its
        // instances, but which was found unavailable here: fail, so that the
        // callee receives it as a method argument instead.
        if existing.is_none()
            && !cx.self_mode
            && cx.lazy_forward
            && self.lazy_args.borrow()[cx.tid].iter().any(|p| p.key == key)
        {
            bail!("{what}: `{key}` is not available while parsing");
        }
        let (field, kind) = match existing {
            Some(fk) => fk,
            None => {
                let label = format!("{what} (via `{}`)", chain.join("."));
                let tcx = Cx::for_self(target, &self.types[target].fields, &label, cx.depth + 1);
                let called_before = self.instance_called.replace(false);
                let evaluated = self.expr(&rest_expr, &tcx);
                let through_instance = self.instance_called.replace(called_before);
                let (value, ety) = evaluated?;
                // Only streams read through an instance are deferred: they are
                // what lets a type reach back into a table being built.
                let through_instance = through_instance && matches!(ety, ETy::Io);
                // A constant (e.g. a lookup table instance): use it directly.
                if is_constant(&value) {
                    return Ok((value, ety));
                }
                let unsized_bytes =
                    || BytesSpec { source: BytesSource::Eos, pad_right: None, terminate: None, term_width: 1 };
                let (elem, repeat) = match ety {
                    ETy::Int => (ElemTy::num(false), Repeat::None),
                    ETy::Float => (ElemTy::num(true), Repeat::None),
                    ETy::Bool => (ElemTy::Bits(1, crate::Endian::Be), Repeat::None),
                    ETy::Str => (ElemTy::Str(unsized_bytes(), Enc::Utf8), Repeat::None),
                    ETy::Bytes => (ElemTy::Bytes(unsized_bytes()), Repeat::None),
                    ETy::Io => (ElemTy::Stream, Repeat::None),
                    ETy::Enum(id) => (ElemTy::Enum { src: Box::new(ElemTy::num(false)), id }, Repeat::None),
                    ETy::User(id) => (ElemTy::user(id), Repeat::None),
                    ETy::Array(el) => (*el, Repeat::Eos),
                    ETy::Opaque(sid) => (ElemTy::Switch(sid), Repeat::None),
                    other => bail!(
                        "{what}: `{}` is a {}, which cannot be read through `{base}`",
                        chain.join("."),
                        other.name()
                    ),
                };
                // `_parent.a._io.size` -> `ctx_parent_a_io_size`, made unique.
                let base_name: Vec<&str> = chain.iter().map(|s| s.trim_start_matches('_')).collect();
                let base_name = format!("ctx_{}", base_name.join("_"));
                let mut ks_id = base_name.clone();
                let mut n = 2;
                while self.types[cx.tid].fields.iter().any(|f| f.ks_id == ks_id)
                    || self.ctx_params.borrow()[cx.tid].iter().any(|p| p.field.ks_id == ks_id)
                    || self.lazy_args.borrow()[cx.tid].iter().any(|p| p.field.ks_id == ks_id)
                {
                    ks_id = format!("{base_name}_{n}");
                    n += 1;
                }
                let field = Field {
                    ks_id,
                    param: true,
                    process: None,
                    valid: Vec::new(),
                    parent: None,
                    doc: None,
                    elem,
                    repeat,
                    cond: None,
                    lazy: false,
                };
                // The root type nested in itself: its `_root` is not known
                // when it is parsed on its own, so instances receive it.
                let nested_root = root && target == cx.tid;
                // A value computed by instances of the target is only
                // evaluated when the instance needing it is read (as in
                // Kaitai): computing it eagerly may recurse forever.
                let kind = match (field.is_scalar(), cx.self_mode) {
                    (_, true) if nested_root || through_instance => CtxKind::MethodArg,
                    (true, _) => CtxKind::Stored,
                    (false, false) => CtxKind::Ref,
                    (false, true) => CtxKind::MethodArg,
                };
                let p = CtxParam {
                    key: key.clone(),
                    root,
                    rest: rest_expr,
                    field: field.clone(),
                    kind,
                    parse_use: !cx.self_mode && !cx.lazy_forward,
                };
                if kind == CtxKind::MethodArg && cx.writing {
                    bail!("{what}: `{key}` is not available when writing");
                }
                if kind == CtxKind::MethodArg && cx.tree_root {
                    bail!("{what}: `{key}` is not available in a tree");
                }
                if kind == CtxKind::MethodArg {
                    self.lazy_args.borrow_mut()[cx.tid].push(p);
                    self.use_lazy(cx, &key);
                } else {
                    self.ctx_params.borrow_mut()[cx.tid].push(p);
                }
                (field, kind)
            }
        };
        let place = match (kind, cx.self_mode) {
            (CtxKind::Stored, true) => {
                let fid = names::field(&field.ks_id);
                quote!(self.#fid)
            }
            (CtxKind::Stored, false) => {
                let l = names::local(&field.ks_id);
                quote!(#l)
            }
            // References: the local (or method argument) is `&T`.
            (CtxKind::Ref | CtxKind::MethodArg, _) => {
                let l = names::local(&field.ks_id);
                quote!((*#l))
            }
        };
        self.place_value(place, &field)
    }

    pub(crate) fn int_expr(&self, e: &Expr, cx: &Cx) -> Result<TokenStream> {
        match self.expr(e, cx)? {
            (t, ETy::Int) => Ok(t),
            (_, ty) => bail!("{}: expected an integer, found {}", cx.what, ty.name()),
        }
    }

    pub(crate) fn bool_expr(&self, e: &Expr, cx: &Cx) -> Result<TokenStream> {
        match self.expr(e, cx)? {
            (t, ETy::Bool) => Ok(t),
            (_, ty) => bail!("{}: expected a boolean, found {}", cx.what, ty.name()),
        }
    }

    /// Value of a field from its place (`f_x`, `(&f_x).y`...).
    fn place_value(&self, place: TokenStream, f: &Field) -> Result<Typed> {
        let id = &f.ks_id;
        let r = if f.cond.is_some() {
            quote!(#place.as_ref().ok_or(::kaitai_rt::Error::MissingField(#id))?)
        } else {
            quote!((&#place))
        };
        if !matches!(f.repeat, Repeat::None) {
            // Repeated processed bytes: each element is an owned `Vec<u8>`.
            let elem = if f.process.is_some() && matches!(f.elem, ElemTy::Bytes(_)) {
                ElemTy::Bytes(BytesSpec { source: BytesSource::Owned, pad_right: None, terminate: None, term_width: 1 })
            } else {
                f.elem.clone()
            };
            return Ok((r, ETy::Array(Box::new(elem))));
        }
        if f.process.is_some() {
            // The processed bytes; a processed user type is only reachable
            // through its parsing method.
            return Ok((quote!((&(#r)[..])), ETy::Bytes));
        }
        Ok(self.ref_value(r, &f.elem))
    }

    /// Value of an element from a `&T` reference.
    fn ref_value(&self, r: TokenStream, elem: &ElemTy) -> Typed {
        match elem {
            ElemTy::Prim(p) if p.float => (quote!((*#r as f64)), ETy::Float),
            ElemTy::Prim(_) => (quote!((*#r as i64)), ETy::Int),
            ElemTy::Bits(1, _) => (quote!((*#r)), ETy::Bool),
            ElemTy::Bits(..) => (quote!((*#r as i64)), ETy::Int),
            ElemTy::Bytes(BytesSpec { source: BytesSource::Owned, .. }) => (quote!((&(#r)[..])), ETy::Bytes),
            ElemTy::Bytes(_) => (quote!((*#r)), ETy::Bytes),
            ElemTy::Str(_, Enc::Utf8 | Enc::Ascii) => (quote!((*#r)), ETy::Str),
            ElemTy::Str(_, Enc::Decoded(_) | Enc::Label(_)) => (quote!((&**#r)), ETy::Str),
            ElemTy::User { id, .. } => (r, ETy::User(*id)),
            ElemTy::Enum { id, .. } => (quote!((#r).to_i64()), ETy::Enum(*id)),
            ElemTy::Switch(id) => (r, ETy::Opaque(*id)),
            ElemTy::Stream => (r, ETy::Io),
        }
    }

    /// Evaluates the expression of a `value` instance and tells whether its
    /// result borrows a temporary (then the method returns an owned copy).
    /// The temporary flags of the enclosing expression are left untouched.
    pub(crate) fn value_result(&self, expr: &Expr, cx: &Cx) -> Result<Value> {
        let saved = (self.temp_struct.get(), self.temp_bytes.get(), self.temp_self.get());
        self.temp_struct.set(false);
        self.temp_bytes.set(false);
        self.temp_self.set(false);
        let r = self.expr(expr, cx);
        let (ts, tb, tself) = (self.temp_struct.get(), self.temp_bytes.get(), self.temp_self.get());
        self.temp_struct.set(saved.0);
        self.temp_bytes.set(saved.1);
        self.temp_self.set(saved.2);
        let (t, ety) = r?;
        let struct_ref = matches!(ety, ETy::User(_) | ETy::Array(_) | ETy::Opaque(_));
        let owned = match &ety {
            ETy::Bytes if tb => Owned::Bytes,
            ETy::Str if tb => Owned::Str,
            _ if struct_ref && tself => Owned::SelfStruct,
            _ if struct_ref && ts => Owned::Struct,
            _ => Owned::No,
        };
        Ok((t, ety, owned))
    }

    /// Return type and value of a `value` instance method. A ternary is
    /// handled branch by branch, so that each branch makes its own owned
    /// copy before its temporaries are dropped.
    pub(crate) fn value_body(&self, expr: &Expr, cx: &Cx, what: &str) -> Result<(Typed2, ETy)> {
        if let Expr::Ternary { cond, then, else_ } = expr {
            let (_, tt, to) = self.value_result(then, cx)?;
            let (_, ft, fo) = self.value_result(else_, cx)?;
            let owned = if to != Owned::No { to } else { fo };
            let same = std::mem::discriminant(&tt) == std::mem::discriminant(&ft)
                && self.ety_rust_ty(&tt, what).map(|t| t.to_string()).ok()
                    == self.ety_rust_ty(&ft, what).map(|t| t.to_string()).ok();
            if owned != Owned::No && same {
                let c = self.bool_expr(cond, cx)?;
                let t = self.value_result(then, cx)?.0;
                let f = self.value_result(else_, cx)?.0;
                let (ret, t) = self.owned_return(t, &tt, owned, what)?;
                let (_, f) = self.owned_return(f, &ft, owned, what)?;
                return Ok(((ret, quote!((if #c { #t } else { #f }))), tt));
            }
        }
        let (val, ety, owned) = self.value_result(expr, cx)?;
        Ok((self.owned_return(val, &ety, owned, what)?, ety))
    }

    /// Return type and value of a `value` instance method.
    pub(crate) fn owned_return(&self, val: TokenStream, ety: &ETy, owned: Owned, what: &str) -> Result<Typed2> {
        Ok(match owned {
            // `&Vec<T>` or `&[T]`: return a slice either way.
            Owned::No if matches!(ety, ETy::Array(_)) => (self.ety_rust_ty(ety, what)?, quote!(&(#val)[..])),
            Owned::No if matches!(ety, ETy::Enum(_)) => {
                let ETy::Enum(eid) = ety else { unreachable!() };
                let e = ident(&self.enums[*eid].rust_name);
                (quote!(#e), quote!(#e::from_i64(#val)))
            }
            Owned::No if matches!(ety, ETy::Io) => {
                (self.ety_rust_ty(ety, what)?, quote!(::core::clone::Clone::clone(#val)))
            }
            Owned::No => (self.ety_rust_ty(ety, what)?, val),
            Owned::Bytes => (quote!(::kaitai_rt::__alloc::vec::Vec<u8>), quote!((#val).to_vec())),
            Owned::Str => (quote!(::kaitai_rt::__alloc::string::String), quote!((#val).to_string())),
            Owned::Struct | Owned::SelfStruct => {
                let ty = match ety {
                    ETy::User(id) => {
                        let n = ident(&self.types[*id].rust_name);
                        if self.types[*id].needs_lt {
                            quote!(#n<'a>)
                        } else {
                            quote!(#n)
                        }
                    }
                    ETy::Array(el) => {
                        let t = self.elem_rust_ty(el);
                        quote!(::kaitai_rt::__alloc::vec::Vec<#t>)
                    }
                    ETy::Opaque(sid) => {
                        let sw = &self.switches[*sid];
                        let n = ident(&sw.rust_name);
                        if sw.needs_lt {
                            quote!(#n<'a>)
                        } else {
                            quote!(#n)
                        }
                    }
                    _ => unreachable!("only structs are returned as clones"),
                };
                // Borrowing `self` rather than the input.
                let ty = if owned == Owned::SelfStruct {
                    ty.to_string().replace("'a", "'_").parse().expect("valid type")
                } else {
                    ty
                };
                let val = if matches!(ety, ETy::Array(_)) {
                    quote!((#val).to_vec())
                } else {
                    quote!(::core::clone::Clone::clone(#val))
                };
                (ty, val)
            }
        })
    }

    /// Records what kind of temporary a lazily parsed instance produces.
    fn mark_temp(&self, f: &Field) {
        if f.process.is_some() {
            self.temp_bytes.set(true);
        }
        if !matches!(f.repeat, Repeat::None) || matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_)) {
            self.temp_struct.set(true);
        }
    }

    /// A processed user type, parsed from its stored bytes: inline while
    /// parsing (`f_x` is a local `Vec<u8>`), through its method otherwise.
    fn processed_user(&self, f: &Field, owner: usize, place: PlaceOf, cx: &Cx) -> Result<Typed> {
        let method = names::method(&f.ks_id);
        let id_str = &f.ks_id;
        // The parsed struct is a temporary; its strings and byte arrays
        // borrow the processed buffer, which lives in the owner.
        self.temp_self.set(true);
        let missing = quote!(::kaitai_rt::Error::MissingField(#id_str));
        let repeated = !matches!(f.repeat, Repeat::None);
        let value = match place {
            PlaceOf::Recv(r) => {
                let margs = self.method_args(owner, &f.ks_id, &r, cx)?;
                if f.cond.is_some() && !repeated {
                    quote!((#r).#method(#(#margs),*)?.ok_or(#missing)?)
                } else {
                    quote!((#r).#method(#(#margs),*)?)
                }
            }
            PlaceOf::Local => {
                let l = names::local(&f.ks_id);
                let ocx = Cx { tid: owner, ..*cx };
                let p = self.parse_processed(&f.elem, quote!(_b), &ocx)?;
                if repeated {
                    quote!(#l.iter().map(|_b| -> ::kaitai_rt::Result<_> { Ok(#p) }).collect::<::kaitai_rt::Result<::kaitai_rt::__alloc::vec::Vec<_>>>()?)
                } else {
                    let bytes = if f.cond.is_some() { quote!(#l.as_ref().ok_or(#missing)?) } else { quote!(&#l) };
                    quote!({ let _b: &[u8] = #bytes; #p })
                }
            }
        };
        let ety = match (&f.elem, repeated) {
            (_, true) => ETy::Array(Box::new(f.elem.clone())),
            (ElemTy::User { id, .. }, false) => ETy::User(*id),
            (ElemTy::Switch(sid), false) => ETy::Opaque(*sid),
            _ => unreachable!("processed struct"),
        };
        Ok((quote!((&#value)), ety))
    }

    /// Translates an expression. A `switch-on` value whose cases are all
    /// numbers is usable as a number.
    pub(crate) fn expr(&self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let (t, ety) = self.expr_raw(e, cx)?;
        Ok(match ety {
            ETy::Opaque(sid) => self.numeric_switch(t.clone(), sid).unwrap_or((t, ETy::Opaque(sid))),
            other => (t, other),
        })
    }

    /// `match` turning a reference to a numeric switch-on enum into a number.
    fn numeric_switch(&self, t: TokenStream, sid: usize) -> Option<Typed> {
        let sw = &self.switches[sid];
        let mut float = false;
        for (_, e) in &sw.variants {
            match e {
                ElemTy::Prim(p) => float |= p.float,
                ElemTy::Bits(..) | ElemTy::Enum { .. } => {}
                _ => return None,
            }
        }
        let name = ident(&sw.rust_name);
        let arms = sw.variants.iter().map(|(v, e)| {
            let v = ident(v);
            let val = match e {
                ElemTy::Enum { .. } => quote!(x.to_i64()),
                _ => quote!(*x),
            };
            if float {
                quote!(#name::#v(x) => (#val as f64),)
            } else {
                quote!(#name::#v(x) => (#val as i64),)
            }
        });
        let fallback = match sw.fallback {
            crate::SwitchFallback::Default(_) => quote!(),
            _ => quote!(_ => return Err(::kaitai_rt::Error::CastFailed("number")),),
        };
        let ty = if float { ETy::Float } else { ETy::Int };
        Some((quote!((match #t { #(#arms)* #fallback })), ty))
    }

    fn expr_raw(&self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        // `(c ? a : b).x` -> `c ? a.x : b.x`: keeps temporaries out of `if`
        // branches whose value is borrowed (their drop point differs between
        // Rust editions).
        // An own value instance that is a ternary is seen through, so that
        // `obj._io` distributes even when `obj`'s branches have different
        // struct types.
        let own_ternary = |t: &Expr| -> Option<Expr> {
            let Expr::Name(n) = t else { return None };
            if cx.prior.iter().any(|f| f.ks_id == *n) {
                return None;
            }
            self.types[cx.tid].instances.iter().find(|i| i.ks_id == *n).and_then(|i| match &i.kind {
                InstKind::Value { expr: e @ Expr::Ternary { .. }, cond: None, enum_id: None } => Some(e.clone()),
                _ => None,
            })
        };
        let distribute = |t: &Expr, rebuild: &dyn Fn(Expr) -> Expr| -> Option<Expr> {
            let seen = own_ternary(t);
            let t = seen.as_ref().unwrap_or(t);
            match t {
                Expr::Ternary { cond, then, else_ } => Some(Expr::Ternary {
                    cond: cond.clone(),
                    then: Box::new(rebuild((**then).clone())),
                    else_: Box::new(rebuild((**else_).clone())),
                }),
                _ => None,
            }
        };
        let distributed = match e {
            Expr::Attr { e: t, name } => distribute(t, &|x| Expr::Attr { e: Box::new(x), name: name.clone() }),
            Expr::Index { e: t, idx } => distribute(t, &|x| Expr::Index { e: Box::new(x), idx: idx.clone() }),
            Expr::Cast { e: t, ty } => distribute(t, &|x| Expr::Cast { e: Box::new(x), ty: ty.clone() }),
            Expr::Call { e: t, name, args } => {
                distribute(t, &|x| Expr::Call { e: Box::new(x), name: name.clone(), args: args.clone() })
            }
            _ => None,
        };
        if let Some(d) = distributed {
            return self.expr(&d, cx);
        }
        Ok(match e {
            Expr::Int(v) => {
                if let Ok(v) = i64::try_from(*v) {
                    let l = Literal::i64_suffixed(v);
                    (quote!(#l), ETy::Int)
                } else if let Ok(v) = u64::try_from(*v) {
                    let l = Literal::u64_suffixed(v);
                    (quote!((#l as i64)), ETy::Int)
                } else {
                    bail!("{what}: integer {v} is too large")
                }
            }
            Expr::Float(v) => {
                let l = Literal::f64_suffixed(*v);
                (quote!(#l), ETy::Float)
            }
            Expr::Bool(b) => (quote!(#b), ETy::Bool),
            Expr::Str(s) => (quote!(#s), ETy::Str),
            Expr::Array(items) => {
                let bytes: Option<Vec<u8>> = items
                    .iter()
                    .map(|it| match it {
                        Expr::Int(v) if (0..=255).contains(v) => Some(*v as u8),
                        _ => None,
                    })
                    .collect();
                match bytes {
                    // Byte values only: a byte array, as in Kaitai.
                    Some(bytes) if !bytes.is_empty() => (quote!((&[#(#bytes),*] as &[u8])), ETy::Bytes),
                    _ => {
                        let mut vals = Vec::new();
                        for it in items {
                            vals.push(self.expr(it, cx)?);
                        }
                        let n = vals.len();
                        let same = |a: &ETy, b: &ETy| lit_array_ty(a).to_string() == lit_array_ty(b).to_string();
                        if vals.iter().all(|(_, t)| matches!(t, ETy::Int)) {
                            let ts = vals.into_iter().map(|(t, _)| t);
                            (quote!([#(#ts),*]), ETy::LitArray(Box::new(ETy::Int), n))
                        } else if vals.iter().all(|(_, t)| t.is_num()) {
                            let ts = vals.into_iter().map(|(t, ty)| to_f64(t, &ty));
                            (quote!([#(#ts),*]), ETy::LitArray(Box::new(ETy::Float), n))
                        } else if vals.iter().all(|(_, t)| matches!(t, ETy::Io)) {
                            // Streams: copies (cheap).
                            let ts = vals.into_iter().map(|(t, _)| quote!(::core::clone::Clone::clone(#t)));
                            (quote!([#(#ts),*]), ETy::LitArray(Box::new(ETy::Io), n))
                        } else if vals.iter().all(|(_, t)| matches!(t, ETy::Bytes | ETy::Str | ETy::LitArray(..)))
                            && vals.iter().all(|(_, t)| same(t, &vals[0].1))
                        {
                            let elem = vals[0].1.clone();
                            let ts = vals.into_iter().map(|(t, _)| t);
                            (quote!([#(#ts),*]), ETy::LitArray(Box::new(elem), n))
                        } else {
                            bail!("{what}: arrays must hold numbers, byte arrays or arrays of one shape")
                        }
                    }
                }
            }
            Expr::Name(n) => self.name(n, cx)?,
            Expr::EnumRef { path, value } => {
                let segs: Vec<&str> = path.iter().map(String::as_str).collect();
                let eid = self.resolve_enum(cx.tid, &segs, what)?;
                let info = &self.enums[eid];
                match info.variants.iter().find(|(_, _, _, id)| id == value) {
                    Some((v, _, _, _)) => (int_lit(*v), ETy::Enum(eid)),
                    None => bail!("{what}: value `{value}` is not in enum `{}`", info.doc_path),
                }
            }
            Expr::Unary { op, e } => {
                let (t, ty) = self.expr(e, cx)?;
                match (op, &ty) {
                    (UnOp::Neg, ETy::Int) => (quote!((#t).wrapping_neg()), ETy::Int),
                    (UnOp::Neg, ETy::Float) => (quote!((-#t)), ETy::Float),
                    (UnOp::BitNot, ETy::Int) => (quote!((!#t)), ETy::Int),
                    (UnOp::Not, ETy::Bool) => (quote!((!#t)), ETy::Bool),
                    _ => bail!("{what}: invalid operator {op:?} on {}", ty.name()),
                }
            }
            Expr::Binary { op, l, r } => self.binary(*op, l, r, cx)?,
            Expr::Ternary { cond, then, else_ } => {
                let c = self.bool_expr(cond, cx)?;
                // A branch borrowing a temporary (a computed string...) would
                // outlive it: such ternaries produce an owned value instead.
                let before = self.temp_bytes.replace(false);
                let before_s = (self.temp_struct.replace(false), self.temp_self.replace(false));
                let (t, tt) = self.expr(then, cx)?;
                let (f, ft) = self.expr(else_, cx)?;
                let temp = self.temp_bytes.get();
                self.temp_bytes.set(before || temp);
                let temp_s = self.temp_struct.get() || self.temp_self.get();
                self.temp_struct.set(before_s.0 || self.temp_struct.get());
                self.temp_self.set(before_s.1 || self.temp_self.get());
                match (&tt, &ft) {
                    (ETy::Str, ETy::Str) if temp => (
                        quote!((&*(if #c {
                            ::kaitai_rt::__alloc::string::String::from(#t)
                        } else {
                            ::kaitai_rt::__alloc::string::String::from(#f)
                        }))),
                        tt,
                    ),
                    (ETy::Bytes, ETy::Bytes) if temp => {
                        (quote!((&(if #c { (#t).to_vec() } else { (#f).to_vec() })[..])), tt)
                    }
                    (ETy::Int, ETy::Int)
                    | (ETy::Float, ETy::Float)
                    | (ETy::Bool, ETy::Bool)
                    | (ETy::Str, ETy::Str)
                    | (ETy::Bytes, ETy::Bytes) => (quote!((if #c { #t } else { #f })), tt),
                    // A branch borrowing a temporary struct: clone both.
                    (ETy::User(a), ETy::User(b)) | (ETy::Opaque(a), ETy::Opaque(b)) if a == b && temp_s => {
                        let clone = quote!(::core::clone::Clone::clone);
                        (quote!((&(if #c { #clone(#t) } else { #clone(#f) }))), tt)
                    }
                    (ETy::Enum(a), ETy::Enum(b)) | (ETy::User(a), ETy::User(b)) | (ETy::Opaque(a), ETy::Opaque(b))
                        if a == b =>
                    {
                        (quote!((if #c { #t } else { #f })), tt)
                    }
                    // Integer arrays of different element types: as `i64`.
                    (ETy::Array(a), ETy::Array(b))
                        if std::mem::discriminant(&**a) != std::mem::discriminant(&**b)
                            || self.elem_rust_ty(a).to_string() != self.elem_rust_ty(b).to_string() =>
                    {
                        let int =
                            |e: &ElemTy| matches!(e, ElemTy::Prim(p) if !p.float) || matches!(e, ElemTy::Bits(..));
                        if !(int(a) && int(b)) {
                            bail!("{what}: ternary branches are arrays of different types");
                        }
                        self.temp_struct.set(true);
                        let elem = ElemTy::num(false);
                        let conv = |v: &TokenStream| quote!((#v).iter().map(|x| *x as i64).collect::<::kaitai_rt::__alloc::vec::Vec<i64>>());
                        let (tc, fc) = (conv(&t), conv(&f));
                        (quote!((&(if #c { #tc } else { #fc }))), ETy::Array(Box::new(elem)))
                    }
                    // An empty literal array: an empty slice.
                    (ETy::Array(el), ETy::LitArray(_, 0)) | (ETy::LitArray(_, 0), ETy::Array(el)) => {
                        let el = el.clone();
                        let empty = quote!(&[]);
                        let (t, f) = if matches!(tt, ETy::LitArray(..)) {
                            (empty, quote!(&(#f)[..]))
                        } else {
                            (quote!(&(#t)[..]), empty)
                        };
                        (quote!((if #c { #t } else { #f })), ETy::Array(el))
                    }
                    // An array read from the input and a literal table of
                    // byte arrays: both become `&[&[u8]]`.
                    (ETy::Array(el), ETy::LitArray(inner, _)) | (ETy::LitArray(inner, _), ETy::Array(el))
                        if matches!(**el, ElemTy::Bytes(_)) && matches!(**inner, ETy::Bytes) =>
                    {
                        let el = el.clone();
                        // A literal is promoted to a constant by `&lit as &[_]`.
                        let slice =
                            |v: &TokenStream, lit: bool| if lit { quote!((&#v as &[_])) } else { quote!(&(#v)[..]) };
                        let (t, f) =
                            (slice(&t, matches!(tt, ETy::LitArray(..))), slice(&f, matches!(ft, ETy::LitArray(..))));
                        (quote!((if #c { #t } else { #f })), ETy::Array(el))
                    }
                    // Streams may be `&mut Reader` or `&Reader`: reborrow both as shared.
                    (ETy::Io, ETy::Io) => (quote!((if #c { &*#t } else { &*#f })), ETy::Io),
                    (a, b) if a.is_num() && b.is_num() => {
                        let t = to_f64(t, a);
                        let f = to_f64(f, b);
                        (quote!((if #c { #t } else { #f })), ETy::Float)
                    }
                    _ => bail!("{what}: ternary branches have different types ({} / {})", tt.name(), ft.name()),
                }
            }
            Expr::Attr { e, name } if name == "_sizeof" && ctx_chain(e, name).is_none() => {
                let size = self.sizeof_of(e, cx)?;
                (bits_to_lit(size, false), ETy::Int)
            }
            Expr::Attr { e, name } => match ctx_chain(e, name) {
                Some(chain) => self.ctx_value(&chain, cx)?,
                None => self.attr(e, name, cx)?,
            },
            Expr::Call { e, name, args } => {
                let (b, bty) = self.expr(e, cx)?;
                match (&bty, name.as_str(), args.as_slice()) {
                    (ETy::Str, "to_i", []) => (quote!(::kaitai_rt::str_to_i(#b, 10)?), ETy::Int),
                    (ETy::Str, "to_i", [radix]) => {
                        let r = self.int_expr(radix, cx)?;
                        (quote!(::kaitai_rt::str_to_i(#b, (#r) as u32)?), ETy::Int)
                    }
                    (ETy::Str, "substring", [from, to]) => {
                        let (from, to) = (self.int_expr(from, cx)?, self.int_expr(to, cx)?);
                        (quote!(::kaitai_rt::substring(#b, #from, #to)?), ETy::Str)
                    }
                    (ETy::Bytes, "to_s", [Expr::Str(enc)]) => match check_encoding(enc, what)? {
                        Enc::Utf8 | Enc::Ascii => (quote!(::kaitai_rt::bytes_to_str(#b)?), ETy::Str),
                        Enc::Label(l) => {
                            self.temp_bytes.set(true);
                            (quote!((&*::kaitai_rt::decode_label(#b, #l)?)), ETy::Str)
                        }
                        Enc::Decoded(e) => {
                            self.temp_bytes.set(true);
                            let e = ident(e);
                            (quote!((&*::kaitai_rt::decode(#b, ::kaitai_rt::Encoding::#e)?)), ETy::Str)
                        }
                    },
                    _ => bail!("{what}: method `.{name}(...)` is not supported on {}", bty.name()),
                }
            }
            Expr::Cast { e, ty } => self.cast(e, ty, cx)?,
            Expr::FString(parts) => {
                let mut fmt = String::new();
                let mut args = Vec::new();
                for p in parts {
                    match p {
                        kaitai_expr::FPart::Lit(s) => fmt.push_str(&s.replace('{', "{{").replace('}', "}}")),
                        kaitai_expr::FPart::Expr(e) => match self.expr(e, cx)? {
                            (t, ETy::Int | ETy::Float | ETy::Bool | ETy::Str) => {
                                fmt.push_str("{}");
                                args.push(t);
                            }
                            (_, ty) => bail!("{what}: cannot interpolate a {} in an f-string", ty.name()),
                        },
                    }
                }
                // A temporary `String`, borrowed for the rest of the expression.
                self.temp_bytes.set(true);
                (quote!((&*::kaitai_rt::__alloc::format!(#fmt #(, #args)*))), ETy::Str)
            }
            Expr::SizeOf { ty, bits } => {
                let size = match parse_prim(ty, &crate::TypeEndian::Fixed(crate::Endian::Le), crate::Endian::Be, what)?
                {
                    Some(elem) => self.elem_bits(&elem, what)?,
                    None => {
                        let id = self.resolve_type(cx.tid, ty, what)?;
                        self.type_bits(id, what, 0)?
                    }
                };
                (bits_to_lit(size, *bits), ETy::Int)
            }
            Expr::Index { e, idx } => {
                let (b, bty) = self.expr(e, cx)?;
                let i = self.int_expr(idx, cx)?;
                match bty {
                    ETy::Array(el) => {
                        let v = self.ref_value(quote!(::kaitai_rt::index(#b, #i)?), &el);
                        if let Some((ot, otid)) = self.owner_of(cx, &b) {
                            self.set_owner(cx, &v.0, ot, otid);
                        }
                        v
                    }
                    ETy::Bytes => (quote!((*::kaitai_rt::index(#b, #i)? as i64)), ETy::Int),
                    ETy::LitArray(elem, _) => (quote!((*::kaitai_rt::index(&#b, #i)?)), *elem),
                    other => bail!("{what}: cannot index {}", other.name()),
                }
            }
        })
    }

    /// Static size of `e` for `e._sizeof`, in bits.
    fn sizeof_of(&self, e: &Expr, cx: &Cx) -> Result<u64> {
        let what = cx.what;
        let field = match e {
            Expr::Name(n) => self.member(cx.tid, n),
            Expr::Attr { e: base, name } => match self.static_type(base, cx.tid) {
                Some(uid) => self.member(uid, name),
                None => bail!("{what}: cannot take `._sizeof` through `{base}`"),
            },
            _ => None,
        };
        match field {
            Some(f) => self.field_bits(f, what),
            None => bail!("{what}: `._sizeof` is only supported on fields"),
        }
    }

    /// The Kaitai name of a type (its id, or the file id for a root type).
    fn ks_name(&self, id: usize) -> &str {
        self.types[id].path.last().map_or(self.types[id].ns.as_str(), String::as_str)
    }

    /// `.name` on a switch-on value: the field shared by every case.
    fn switch_attr(&self, t: TokenStream, sid: usize, name: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        let sw = &self.switches[sid];
        let sname = ident(&sw.rust_name);
        let mut arms = Vec::new();
        let mut ety: Option<ETy> = None;
        for (v, e) in &sw.variants {
            let ElemTy::User { id, .. } = e else { continue };
            let Some(f) = self.types[*id].fields.iter().find(|f| f.ks_id == name) else { continue };
            let fid = names::field(name);
            let (val, ty) = self.place_value(quote!(x.#fid), f)?;
            match &ety {
                Some(prev) if std::mem::discriminant(prev) != std::mem::discriminant(&ty) => {
                    bail!("{what}: `.{name}` has different types in the cases of the switch-on")
                }
                _ => ety = Some(ty),
            }
            let v = ident(v);
            arms.push(quote!(#sname::#v(x) => #val,));
        }
        let Some(ety) = ety else { bail!("{what}: no case of the switch-on has a field `{name}`") };
        if !matches!(ety, ETy::Int | ETy::Float | ETy::Bool | ETy::Str | ETy::Bytes) {
            bail!("{what}: `.{name}` on a switch-on value must be a scalar");
        }
        Ok((
            quote!((match #t {
                #(#arms)*
                _ => return Err(::kaitai_rt::Error::CastFailed(#name)),
            })),
            ety,
        ))
    }

    /// A field (or the field of a `pos:` instance) of type `tid`.
    fn member(&self, tid: usize, name: &str) -> Option<&Field> {
        let ti = &self.types[tid];
        ti.fields.iter().find(|f| f.ks_id == name).or_else(|| {
            ti.instances.iter().find_map(|i| match &i.kind {
                InstKind::Parse { field, .. } if i.ks_id == name => Some(&**field),
                _ => None,
            })
        })
    }

    /// The user type of a field path (`a.b.c`), resolved from the
    /// definitions only: no code is generated, so instances are not expanded.
    pub(crate) fn static_type(&self, e: &Expr, tid: usize) -> Option<usize> {
        let f = match e {
            Expr::Name(n) => self.member(tid, n)?,
            Expr::Attr { e, name } => self.member(self.static_type(e, tid)?, name)?,
            _ => return None,
        };
        match &f.elem {
            ElemTy::User { id, .. } if matches!(f.repeat, Repeat::None) => Some(*id),
            _ => None,
        }
    }

    /// Static size of a field, in bits.
    fn field_bits(&self, f: &Field, what: &str) -> Result<u64> {
        let elem = self.elem_bits(&f.elem, what)?;
        // A conditional field only has a static size when it is empty.
        if f.cond.is_some() && elem != 0 {
            bail!("{what}: `{}` is conditional, its size is not static", f.ks_id);
        }
        match &f.repeat {
            Repeat::None => Ok(elem),
            Repeat::Expr(Expr::Int(n)) if *n >= 0 => Ok(elem * *n as u64),
            _ => bail!("{what}: `{}` has a dynamic repeat count, its size is not static", f.ks_id),
        }
    }

    /// Static size of an element, in bits.
    pub(crate) fn elem_bits(&self, e: &ElemTy, what: &str) -> Result<u64> {
        let literal = |e: &Expr| match e {
            Expr::Int(n) if *n >= 0 => Some(*n as u64 * 8),
            _ => None,
        };
        let dynamic = || -> Result<u64> { bail!("{what}: size is not static") };
        Ok(match e {
            ElemTy::Prim(p) => match p.rust {
                "u8" | "i8" => 8,
                "u16" | "i16" => 16,
                "u32" | "i32" | "f32" => 32,
                _ => 64,
            },
            ElemTy::Bits(n, _) => *n as u64,
            ElemTy::Bytes(b) | ElemTy::Str(b, _) => match &b.source {
                BytesSource::Contents(v) => v.len() as u64 * 8,
                BytesSource::Size(s) => match literal(s) {
                    Some(n) => n,
                    None => return dynamic(),
                },
                _ => return dynamic(),
            },
            ElemTy::User { id, size, .. } => match size {
                None => self.type_bits(*id, what, 0)?,
                Some(crate::UserSize::Size(s)) => match literal(s) {
                    Some(n) => n,
                    None => return dynamic(),
                },
                Some(crate::UserSize::Eos) => return dynamic(),
                Some(crate::UserSize::Bytes(b)) => return self.elem_bits(&ElemTy::Bytes(b.clone()), what),
            },
            ElemTy::Enum { src, .. } => self.elem_bits(src, what)?,
            ElemTy::Switch(sid) => match &self.switches[*sid].size {
                Some(crate::UserSize::Size(s)) => match literal(s) {
                    Some(n) => n,
                    None => return dynamic(),
                },
                _ => return dynamic(),
            },
            ElemTy::Stream => return dynamic(),
        })
    }

    /// Static size of a type (sum of its fields), in bits.
    pub(crate) fn type_bits(&self, tid: usize, what: &str, depth: u8) -> Result<u64> {
        if depth >= MAX_DEPTH {
            bail!("{what}: recursive type, its size is not static");
        }
        let mut total = 0;
        for f in self.types[tid].fields.iter().filter(|f| !f.param) {
            total += match &f.elem {
                ElemTy::User { id, size: None, .. } if f.cond.is_none() => {
                    let n = match &f.repeat {
                        Repeat::None => 1,
                        Repeat::Expr(Expr::Int(n)) if *n >= 0 => *n as u64,
                        _ => bail!("{what}: `{}` has a dynamic size", f.ks_id),
                    };
                    self.type_bits(*id, what, depth + 1)? * n
                }
                _ => self.field_bits(f, what)?,
            };
        }
        Ok(total)
    }

    /// `e.as<ty>`: integer conversion, switch-on variant extraction, or a
    /// no-op on a value that already has that type.
    fn cast(&self, e: &Expr, ty: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        // `[a, b + 1].as<bytes>`: computed bytes, in a temporary array.
        if let (Expr::Array(items), "bytes") = (e, ty) {
            let mut bytes = Vec::new();
            for it in items {
                let t = self.int_expr(it, cx)?;
                bytes.push(quote!(((#t) as u8)));
            }
            self.temp_bytes.set(true);
            return Ok((quote!((&[#(#bytes),*][..])), ETy::Bytes));
        }
        let (t, ety) = self.expr(e, cx)?;
        // `.as<u2[]>`: arrays keep their values.
        if ty.ends_with("[]") && matches!(ety, ETy::Array(_) | ETy::LitArray(..) | ETy::Bytes) {
            return Ok((t, ety));
        }
        let int_rust = match ty {
            "u1" => Some("u8"),
            "u2" => Some("u16"),
            "u4" => Some("u32"),
            "u8" => Some("u64"),
            "s1" => Some("i8"),
            "s2" => Some("i16"),
            "s4" => Some("i32"),
            "s8" => Some("i64"),
            _ => None,
        };
        Ok(match (&ety, int_rust) {
            (ETy::Int | ETy::Float | ETy::Enum(_), Some(r)) => {
                let r = ident(r);
                (quote!(((#t) as #r as i64)), ETy::Int)
            }
            (ETy::Int | ETy::Float, None) if matches!(ty, "f4" | "f8") => (quote!(((#t) as f64)), ETy::Float),
            (ETy::Opaque(sid), _) => {
                let sw = &self.switches[*sid];
                let sname = ident(&sw.rust_name);
                let wanted = ty.rsplit("::").next().unwrap_or(ty);
                // Variants whose case type has that name.
                let matching: Vec<_> = sw
                    .variants
                    .iter()
                    .filter(|(_, e)| match e {
                        ElemTy::User { id, .. } => self.ks_name(*id) == wanted,
                        _ => false,
                    })
                    .collect();
                // `.as<bytes>`: the raw bytes of an unmatched case.
                if matching.is_empty() && ty == "bytes" && matches!(sw.fallback, crate::SwitchFallback::Raw) {
                    let r = quote!((match #t {
                        #sname::Raw(b) => *b,
                        _ => return Err(::kaitai_rt::Error::CastFailed(#ty)),
                    }));
                    return Ok((r, ETy::Bytes));
                }
                let Some((vname, elem)) = matching.first() else {
                    bail!("{what}: no case of the switch-on has type `{ty}`")
                };
                let v = ident(vname);
                let r = quote!((match #t {
                    #sname::#v(x) => x,
                    _ => return Err(::kaitai_rt::Error::CastFailed(#ty)),
                }));
                self.ref_value(r, elem)
            }
            (ETy::User(uid), _) if Some(self.ks_name(*uid)) == ty.rsplit("::").next() => (t, ety),
            _ => bail!("{what}: cannot cast {} to `{ty}`", ety.name()),
        })
    }

    fn name(&self, n: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        Ok(match n {
            "_io" if cx.writing => bail!("{what}: `_io` is not available when writing"),
            "_io" if cx.type_io => (quote!(_tio), ETy::Io),
            "_io" => (quote!(io), ETy::Io),
            // `_it` is always a reference to the current element.
            "_" => match cx.underscore {
                Some(el) => self.ref_value(quote!(_it), el),
                None => bail!("{what}: `_` can only be used in `repeat-until` and `valid`"),
            },
            "_index" if cx.in_repeat => (quote!((_v.len() as i64)), ETy::Int),
            "_index" => bail!("{what}: `_index` can only be used inside a repeat"),
            // In an instance of the root type (never nested), `_root` is `self`.
            "_root" if cx.self_mode && self.root_of(cx.tid) == cx.tid && self.parents[cx.tid].is_empty() => {
                (quote!(self), ETy::User(cx.tid))
            }
            "_root" => (quote!(), ETy::Root),
            "_sizeof" => (bits_to_lit(self.type_bits(cx.tid, what, 0)?, false), ETy::Int),
            "_parent" => bail!("{what}: `{n}` is not supported yet"),
            _ if cx.building.is_some_and(|f| f.ks_id == n) => {
                let f = cx.building.expect("checked");
                (quote!((&_v)), ETy::Array(Box::new(f.elem.clone())))
            }
            _ => {
                if let Some(f) = cx.prior.iter().find(|f| f.ks_id == n) {
                    if f.process.is_some() && matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_)) {
                        let place = if cx.self_mode { PlaceOf::Recv(quote!(self)) } else { PlaceOf::Local };
                        self.processed_user(f, cx.tid, place, cx)?
                    } else if cx.self_mode {
                        let fid = names::field(n);
                        let v = self.place_value(quote!(self.#fid), f)?;
                        // A struct parameter keeps the parent it was read in.
                        if !f.param && matches!(v.1, ETy::User(_) | ETy::Array(_)) {
                            self.set_owner(cx, &v.0, quote!(self), cx.tid);
                        }
                        v
                    } else {
                        let l = names::local(n);
                        self.place_value(quote!(#l), f)?
                    }
                } else if let Some(inst) = self.types[cx.tid].instances.iter().find(|i| i.ks_id == n) {
                    let recv = if cx.self_mode { Some(quote!(self)) } else { None };
                    self.instance_value(cx.tid, inst, recv, cx)?
                } else if cx.all.iter().any(|f| f.ks_id == n) {
                    bail!("{what}: `{n}` is used before being read")
                } else {
                    bail!("{what}: unknown field `{n}`")
                }
            }
        })
    }

    fn attr(&self, e: &Expr, name: &str, cx: &Cx) -> Result<Typed> {
        let (b, bty) = self.expr(e, cx)?;
        self.attr_of(b, bty, name, cx)
    }

    /// `.name` on an already evaluated value.
    fn attr_of(&self, b: TokenStream, bty: ETy, name: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        Ok(match (&bty, name) {
            (ETy::Opaque(sid), _) if !name.starts_with('_') => self.switch_attr(b, *sid, name, cx)?,
            (ETy::Io, "size") => (quote!(((#b).size() as i64)), ETy::Int),
            (ETy::Io, "pos") => (quote!(((#b).pos() as i64)), ETy::Int),
            (ETy::Io, "eof") => (quote!((#b).is_eof()), ETy::Bool),
            (ETy::Root, "_io") if cx.writing => bail!("{what}: `_root._io` is not available when writing"),
            // `_root_io` is a parameter of `_read` and a local of instance methods.
            (ETy::Root, "_io") => (quote!(_root_io), ETy::Io),
            (ETy::Root, _) => bail!("{what}: `_root.{name}` is not supported yet (only `_root._io`)"),
            (ETy::User(uid), "_io") => {
                self.io_needed.borrow_mut().insert(*uid);
                (quote!((&(#b)._io)), ETy::Io)
            }
            (ETy::User(uid), _) => {
                if let Some(f) = self.types[*uid].fields.iter().find(|f| f.ks_id == name) {
                    if f.process.is_some() && matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_)) {
                        self.processed_user(f, *uid, PlaceOf::Recv(b), cx)?
                    } else {
                        let fid = names::field(name);
                        let v = self.place_value(quote!((#b).#fid), f)?;
                        if matches!(v.1, ETy::User(_) | ETy::Array(_)) {
                            self.set_owner(cx, &v.0, b.clone(), *uid);
                        }
                        v
                    }
                } else if let Some(inst) = self.types[*uid].instances.iter().find(|i| i.ks_id == name) {
                    self.instance_value(*uid, inst, Some(b), cx)?
                } else {
                    bail!("{what}: `{}` has no field or instance `{name}`", self.label(*uid))
                }
            }
            (ETy::Array(_), "size" | "length") | (ETy::Bytes, "size" | "length") => {
                (quote!((#b.len() as i64)), ETy::Int)
            }
            (ETy::Array(el), "min" | "max") if matches!(**el, ElemTy::Str(..)) => {
                let s = match &**el {
                    ElemTy::Str(_, Enc::Utf8 | Enc::Ascii) => quote!(*x),
                    _ => quote!(&**x),
                };
                let f = if name == "min" { quote!(min) } else { quote!(max) };
                (
                    quote!((#b).iter().map(|x| -> &str { #s }).#f().ok_or(::kaitai_rt::Error::IndexOutOfBounds { index: 0, len: 0 })?),
                    ETy::Str,
                )
            }
            (ETy::Array(el), "min" | "max") => {
                let (elem, float) = match &**el {
                    ElemTy::Prim(p) if p.float => (quote!(*x as f64), true),
                    ElemTy::Prim(_) | ElemTy::Bits(..) => (quote!(*x as i64), false),
                    ElemTy::Enum { .. } => (quote!(x.to_i64()), false),
                    _ => bail!("{what}: `.{name}` needs an array of numbers"),
                };
                let f = match (name, float) {
                    ("min", false) => quote!(min_of),
                    ("max", false) => quote!(max_of),
                    ("min", true) => quote!(min_f),
                    _ => quote!(max_f),
                };
                (quote!(::kaitai_rt::#f((#b).iter().map(|x| #elem))?), if float { ETy::Float } else { ETy::Int })
            }
            (ETy::LitArray(e, _), "min" | "max") if matches!(**e, ETy::Str) => {
                let f = if name == "min" { quote!(min) } else { quote!(max) };
                (
                    quote!((#b).into_iter().#f().ok_or(::kaitai_rt::Error::IndexOutOfBounds { index: 0, len: 0 })?),
                    ETy::Str,
                )
            }
            (ETy::Bytes, "min") => (quote!(::kaitai_rt::min_of((#b).iter().map(|x| *x as i64))?), ETy::Int),
            (ETy::Bytes, "max") => (quote!(::kaitai_rt::max_of((#b).iter().map(|x| *x as i64))?), ETy::Int),
            (ETy::LitArray(e, _), "first") => (quote!((*::kaitai_rt::first(&#b)?)), (**e).clone()),
            (ETy::LitArray(e, _), "last") => (quote!((*::kaitai_rt::last(&#b)?)), (**e).clone()),
            (ETy::LitArray(e, _), "min") if matches!(**e, ETy::Float) => {
                (quote!(::kaitai_rt::min_f((#b).into_iter())?), ETy::Float)
            }
            (ETy::LitArray(e, _), "max") if matches!(**e, ETy::Float) => {
                (quote!(::kaitai_rt::max_f((#b).into_iter())?), ETy::Float)
            }
            (ETy::LitArray(_, n), "size" | "length") => (int_lit(*n as i64), ETy::Int),
            (ETy::LitArray(e, _), "min") if matches!(**e, ETy::Int) => {
                (quote!(::kaitai_rt::min_of((#b).into_iter())?), ETy::Int)
            }
            (ETy::LitArray(e, _), "max") if matches!(**e, ETy::Int) => {
                (quote!(::kaitai_rt::max_of((#b).into_iter())?), ETy::Int)
            }
            (ETy::Array(el), "first") => self.ref_value(quote!(::kaitai_rt::first(#b)?), el),
            (ETy::Array(el), "last") => self.ref_value(quote!(::kaitai_rt::last(#b)?), el),
            (ETy::Bytes, "first") => (quote!((*::kaitai_rt::first(#b)? as i64)), ETy::Int),
            (ETy::Bytes, "last") => (quote!((*::kaitai_rt::last(#b)? as i64)), ETy::Int),
            (ETy::Str, "length") => (quote!((#b.chars().count() as i64)), ETy::Int),
            (ETy::Str, "to_i") => (quote!(::kaitai_rt::str_to_i(#b, 10)?), ETy::Int),
            (ETy::Str, "reverse") => {
                self.temp_bytes.set(true);
                (quote!((&*(#b).chars().rev().collect::<::kaitai_rt::__alloc::string::String>())), ETy::Str)
            }
            (ETy::Int | ETy::Float, "to_s") => {
                self.temp_bytes.set(true);
                (quote!((&*::kaitai_rt::__alloc::string::ToString::to_string(&#b))), ETy::Str)
            }
            // Integers and enum values already are `i64`.
            (ETy::Int | ETy::Enum(_), "to_i") => (b, ETy::Int),
            (ETy::Bool | ETy::Float, "to_i") => (quote!(((#b) as i64)), ETy::Int),
            _ => bail!("{what}: property `.{name}` is not supported on {}", bty.name()),
        })
    }

    fn binary(&self, op: BinOp, l: &Expr, r: &Expr, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        let (lt, lty) = self.expr(l, cx)?;
        let (rt, rty) = self.expr(r, cx)?;
        let o = op_tokens(op);
        let mismatch =
            || -> Result<Typed> { bail!("{what}: invalid operator {op:?} between {} and {}", lty.name(), rty.name()) };
        Ok(match op {
            BinOp::And | BinOp::Or => match (&lty, &rty) {
                (ETy::Bool, ETy::Bool) => (quote!((#lt #o #rt)), ETy::Bool),
                _ => return mismatch(),
            },
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => match (&lty, &rty) {
                (ETy::Int, ETy::Int) => {
                    let t = match op {
                        BinOp::Add => quote!((#lt).wrapping_add(#rt)),
                        BinOp::Sub => quote!((#lt).wrapping_sub(#rt)),
                        BinOp::Mul => quote!((#lt).wrapping_mul(#rt)),
                        BinOp::Div => quote!(::kaitai_rt::ops::div(#lt, #rt)?),
                        _ => quote!(::kaitai_rt::ops::modulo(#lt, #rt)?),
                    };
                    (t, ETy::Int)
                }
                (a, b) if a.is_num() && b.is_num() => {
                    let l = to_f64(lt, a);
                    let r = to_f64(rt, b);
                    (quote!((#l #o #r)), ETy::Float)
                }
                (ETy::Str, ETy::Str) if op == BinOp::Add => {
                    // The concatenation is a temporary `String`, borrowed for
                    // the rest of the expression.
                    self.temp_bytes.set(true);
                    (quote!((&*::kaitai_rt::__alloc::format!("{}{}", #lt, #rt))), ETy::Str)
                }
                _ => return mismatch(),
            },
            BinOp::Shl | BinOp::Shr | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => match (&lty, &rty) {
                (ETy::Int, ETy::Int) => {
                    let t = match op {
                        BinOp::Shl => quote!((#lt).wrapping_shl((#rt) as u32)),
                        BinOp::Shr => quote!((#lt).wrapping_shr((#rt) as u32)),
                        _ => quote!((#lt #o #rt)),
                    };
                    (t, ETy::Int)
                }
                _ => return mismatch(),
            },
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                match (&lty, &rty) {
                    (ETy::Int, ETy::Int) | (ETy::Str, ETy::Str) | (ETy::Bytes, ETy::Bytes) => {
                        (quote!((#lt #o #rt)), ETy::Bool)
                    }
                    (ETy::Bool, ETy::Bool) if matches!(op, BinOp::Eq | BinOp::Ne) => (quote!((#lt #o #rt)), ETy::Bool),
                    // Enums: only equality, and only with the same enum.
                    (ETy::Enum(a), ETy::Enum(b)) if a == b && matches!(op, BinOp::Eq | BinOp::Ne) => {
                        (quote!((#lt #o #rt)), ETy::Bool)
                    }
                    (a, b) if a.is_num() && b.is_num() => {
                        let l = to_f64(lt, a);
                        let r = to_f64(rt, b);
                        (quote!((#l #o #r)), ETy::Bool)
                    }
                    _ => return mismatch(),
                }
            }
        })
    }
}
