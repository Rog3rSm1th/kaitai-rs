//! Generation of structs, enums and parsing functions.

use proc_macro2::{Literal, TokenStream};
use quote::quote;

use crate::names::{self, ident};
use crate::{
    bail, BytesSource, BytesSpec, Compiler, CtxKind, ElemTy, Enc, Endian, EnumInfo, Field, InstKind, Process, Repeat,
    Result, SwitchFallback, TypeEndian, UserSize, Valid,
};
use kaitai_expr::{Expr, UnOp};

use crate::expr::{chain_expr, prefix_expr, ETy};

/// Context used to generate an expression.
#[derive(Clone, Copy)]
pub(crate) struct Cx<'f> {
    /// Type being generated.
    pub tid: usize,
    /// Fields already read (usable in expressions).
    pub prior: &'f [Field],
    /// All fields of the type (for error messages).
    pub all: &'f [Field],
    /// Current element for `_` in `repeat-until`.
    pub underscore: Option<&'f ElemTy>,
    /// True inside a repeat loop (`_index` is available).
    pub in_repeat: bool,
    /// Context for error messages.
    pub what: &'f str,
    /// True inside an instance method: fields are read from `self`.
    pub self_mode: bool,
    /// Instance expansion depth (cycle detection).
    pub depth: u8,
    /// `parent:` of the field being read: what its type sees as `_parent`.
    pub parent_override: Option<&'f Expr>,
    /// The repeated field being read: inside its loop, its own name means the
    /// elements read so far (`_v`).
    pub building: Option<&'f Field>,
    /// Evaluating, for a callee, a value it only needs in its instances.
    pub lazy_forward: bool,
    /// The instance method being generated (records its context arguments).
    pub cur_inst: Option<&'f str>,
    /// Inside a lazily read instance: `io` is the instance's stream, and
    /// `_io` in expressions means the type's own stream (`_tio`).
    pub type_io: bool,
    /// In `_tree`: `_root` values come from `_tree_root` (an
    /// `Option<&Root>`), not from method arguments.
    pub tree_root: bool,
    /// Reading a switch-on from processed bytes: `io` is already its
    /// substream.
    pub no_switch_size: bool,
    /// In `write`: only the struct's own fields are available (no stream,
    /// no context arguments).
    pub writing: bool,
}

impl<'f> Cx<'f> {
    /// Context of an instance method of type `tid`.
    pub fn for_self(tid: usize, all: &'f [Field], what: &'f str, depth: u8) -> Self {
        Cx {
            tid,
            prior: all,
            all,
            underscore: None,
            in_repeat: false,
            what,
            self_mode: true,
            depth,
            parent_override: None,
            building: None,
            lazy_forward: false,
            cur_inst: None,
            type_io: false,
            tree_root: false,
            no_switch_size: false,
            writing: false,
        }
    }
}

/// Whether generated tokens use the identifier `name`.
pub(crate) fn mentions(t: &TokenStream, name: &str) -> bool {
    t.clone().into_iter().any(|tt| match tt {
        proc_macro2::TokenTree::Ident(i) => i == name,
        proc_macro2::TokenTree::Group(g) => mentions(&g.stream(), name),
        _ => false,
    })
}

pub(crate) fn int_lit(v: i64) -> TokenStream {
    if v >= 0 {
        let l = Literal::i64_suffixed(v);
        quote!(#l)
    } else {
        let l: Literal = format!("{}i64", (v as i128).unsigned_abs()).parse().expect("valid literal");
        quote!(- #l)
    }
}

/// With a named method lifetime (`<'s>`), spell it in the return type too
/// instead of eliding it.
fn name_lifetimes(ret: TokenStream, generics: &TokenStream) -> TokenStream {
    if generics.is_empty() {
        return ret;
    }
    let s = ret.to_string().replace("'_", "'s");
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '&' && chars.peek().is_some_and(|n| *n != '\'') {
            let rest: String = chars.clone().collect();
            if !rest.trim_start().starts_with('\'') {
                out.push_str("'s ");
            }
        }
    }
    out.parse().expect("valid type")
}

pub(crate) fn doc_attr(s: Option<&str>) -> TokenStream {
    let Some(s) = s else { return quote!() };
    let lines = text_code_blocks(s.trim_end()).into_iter().map(|l| format!(" {l}"));
    quote!(#(#[doc = #lines])*)
}

/// Code blocks in `.ksy` docs are not Rust: mark them `text` so rustdoc
/// does not run them as doctests. Indented blocks become fenced blocks.
fn text_code_blocks(doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut in_indented = false;
    let mut prev_blank = true;
    for line in doc.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if in_fence {
                in_fence = false;
                out.push(line.to_string());
            } else {
                in_fence = true;
                let fence = &trimmed[..3];
                let lang = trimmed[3..].trim();
                let indent = &line[..line.len() - trimmed.len()];
                if lang.is_empty() || lang != "rust" {
                    out.push(format!("{indent}{fence}text"));
                } else {
                    out.push(format!("{indent}{fence}rust,ignore"));
                }
            }
            prev_blank = false;
            continue;
        }
        if in_fence {
            out.push(line.to_string());
            continue;
        }
        let blank = trimmed.is_empty();
        let indented = line.starts_with("    ") || line.starts_with('\t');
        if in_indented && !indented && !blank {
            out.push("```".into());
            in_indented = false;
        }
        if !in_indented && indented && !blank && prev_blank {
            out.push("```text".into());
            in_indented = true;
        }
        out.push(if in_indented { line.strip_prefix("    ").unwrap_or(line).to_string() } else { line.to_string() });
        prev_blank = blank;
    }
    if in_indented || in_fence {
        out.push("```".into());
    }
    out
}

fn bits_ty(n: u32) -> TokenStream {
    match n {
        1..=8 => quote!(u8),
        9..=16 => quote!(u16),
        17..=32 => quote!(u32),
        _ => quote!(u64),
    }
}

impl Compiler<'_> {
    pub(crate) fn emit(&self) -> Result<TokenStream> {
        self.values.borrow_mut().clear();
        let mut items = Vec::new();
        for tid in 0..self.types.len() {
            items.push(self.emit_type(tid)?);
        }
        for sid in 0..self.switches.len() {
            items.push(self.emit_switch_enum(sid));
        }
        for e in &self.enums {
            items.push(emit_enum(e, self.serde));
        }
        Ok(quote!(#(#items)*))
    }

    fn type_ref(&self, tid: usize) -> TokenStream {
        let n = ident(&self.types[tid].rust_name);
        if self.types[tid].needs_lt {
            quote!(#n<'a>)
        } else {
            quote!(#n)
        }
    }

    pub(crate) fn elem_rust_ty(&self, e: &ElemTy) -> TokenStream {
        match e {
            ElemTy::Prim(p) => {
                let t = ident(p.rust);
                quote!(#t)
            }
            ElemTy::Bits(1, _) => quote!(bool),
            ElemTy::Bits(n, _) => bits_ty(*n),
            ElemTy::Bytes(BytesSpec { source: BytesSource::Owned, .. }) => quote!(::kaitai_rt::__alloc::vec::Vec<u8>),
            ElemTy::Bytes(_) => quote!(&'a [u8]),
            ElemTy::Str(_, Enc::Utf8 | Enc::Ascii) => quote!(&'a str),
            ElemTy::Str(_, Enc::Decoded(_) | Enc::Label(_)) => quote!(::kaitai_rt::__alloc::borrow::Cow<'a, str>),
            ElemTy::User { id, boxed: true, .. } => {
                let t = self.type_ref(*id);
                quote!(::kaitai_rt::__alloc::boxed::Box<#t>)
            }
            ElemTy::User { id, .. } => self.type_ref(*id),
            ElemTy::Enum { id, .. } => {
                let n = ident(&self.enums[*id].rust_name);
                quote!(#n)
            }
            ElemTy::Stream => quote!(::kaitai_rt::Reader<'a>),
            ElemTy::Switch(id) => {
                let sw = &self.switches[*id];
                let n = ident(&sw.rust_name);
                if sw.needs_lt {
                    quote!(#n<'a>)
                } else {
                    quote!(#n)
                }
            }
        }
    }

    /// Where a value (`x`, a reference) is in the data, for trees: bytes and
    /// strings by their address, structs and switches by theirs; `None` for
    /// numbers and the like.
    fn span_of_elem(&self, x: TokenStream, e: &ElemTy) -> Option<TokenStream> {
        match e {
            ElemTy::Bytes(_) => Some(quote!(o.span_of(&(#x)[..]))),
            ElemTy::Str(..) => Some(quote!(o.span_of((#x).as_bytes()))),
            ElemTy::User { .. } => Some(quote!(o.span((#x)._span))),
            ElemTy::Switch(_) => Some(quote!((#x)._span(o))),
            _ => None,
        }
    }

    fn emit_switch_enum(&self, sid: usize) -> TokenStream {
        let sw = &self.switches[sid];
        let name = ident(&sw.rust_name);
        let lt = if sw.needs_lt { quote!(<'a>) } else { quote!() };
        let tree_impl = if self.tree {
            let root_ty = self.tree_root_ty(sw.owner, sw.needs_lt);
            let arms = sw.variants.iter().map(|(v, e)| {
                let v = ident(v);
                let conv = self.tree_elem(quote!(x), e, sw.owner);
                quote!(#name::#v(x) => #conv,)
            });
            let extra = match sw.fallback {
                SwitchFallback::Default(_) => quote!(),
                SwitchFallback::Raw => quote!(#name::Raw(b) => ::kaitai_rt::tree::Value::bytes(b, o),),
                SwitchFallback::Unmatched => quote!(#name::Unmatched => ::kaitai_rt::tree::Value::Null,),
            };
            let span_arms = sw.variants.iter().map(|(v, e)| {
                let v = ident(v);
                match self.span_of_elem(quote!(x), e) {
                    Some(span) => quote!(#name::#v(x) => #span,),
                    None => quote!(#name::#v(_) => ::core::option::Option::None,),
                }
            });
            let span_extra = match sw.fallback {
                SwitchFallback::Default(_) => quote!(),
                SwitchFallback::Raw => quote!(#name::Raw(b) => o.span_of(b),),
                SwitchFallback::Unmatched => quote!(#name::Unmatched => ::core::option::Option::None,),
            };
            quote! {
                #[allow(dead_code, unused_variables, clippy::all)]
                impl #lt #name #lt {
                    #[doc(hidden)]
                    pub fn _tree(
                        &self,
                        o: &mut ::kaitai_rt::tree::Ctx,
                        root: ::core::option::Option<&#root_ty>,
                    ) -> ::kaitai_rt::tree::Value {
                        let _tree_root = root;
                        match self {
                            #(#arms)*
                            #extra
                        }
                    }

                    /// Where the value is in the data, when it was read from it.
                    #[doc(hidden)]
                    pub fn _span(&self, o: &::kaitai_rt::tree::Ctx) -> ::core::option::Option<(usize, usize)> {
                        match self {
                            #(#span_arms)*
                            #span_extra
                        }
                    }
                }
            }
        } else {
            quote!()
        };
        let doc = format!(" Possible values of {}.", sw.label);
        let vars = sw.variants.iter().map(|(v, e)| {
            let v = ident(v);
            let t = self.elem_rust_ty(e);
            quote!(#v(#t),)
        });
        let extra = match sw.fallback {
            SwitchFallback::Default(_) => quote!(),
            SwitchFallback::Raw => quote! {
                /// No case matched: raw bytes.
                Raw(&'a [u8]),
            },
            SwitchFallback::Unmatched => quote! {
                /// No case matched: nothing was read.
                Unmatched,
            },
        };
        // Canonical value for the conformance harness: unmatched is null.
        let kv_arms = sw.variants.iter().map(|(v, e)| {
            let v = ident(v);
            match e {
                ElemTy::Prim(_) | ElemTy::Bits(..) | ElemTy::Bytes(_) | ElemTy::Str(..) => {
                    quote!(#name::#v(x) => ::kaitai_rt::kst::ToKv::to_kv(x),)
                }
                ElemTy::Enum { .. } => quote!(#name::#v(x) => ::kaitai_rt::kst::Kv::Int(x.to_i64() as i128),),
                _ => quote!(#name::#v(_) => ::kaitai_rt::kst::Kv::Str(::kaitai_rt::__alloc::string::String::from("<struct>")),),
            }
        });
        let kv_extra = match sw.fallback {
            SwitchFallback::Default(_) => quote!(),
            SwitchFallback::Raw => quote!(#name::Raw(b) => ::kaitai_rt::kst::ToKv::to_kv(b),),
            SwitchFallback::Unmatched => quote!(#name::Unmatched => ::kaitai_rt::kst::Kv::Null,),
        };
        // `Options::serde`: a switch-on is serialized as its value.
        let (serde_derive, serde_untagged) =
            if self.serde { (quote!(, ::serde::Serialize), quote!(#[serde(untagged)])) } else { (quote!(), quote!()) };
        let kst = quote! {
            #[doc(hidden)]
            impl #lt ::kaitai_rt::kst::ToKv for #name #lt {
                fn to_kv(&self) -> ::kaitai_rt::kst::Kv {
                    match self {
                        #(#kv_arms)*
                        #kv_extra
                    }
                }
            }

            #[doc(hidden)]
            impl #lt ::kaitai_rt::kst::ToKv for &#name #lt {
                fn to_kv(&self) -> ::kaitai_rt::kst::Kv {
                    ::kaitai_rt::kst::ToKv::to_kv(*self)
                }
            }
        };
        let kst = if self.kst { kst } else { quote!() };
        quote! {
            #[doc = #doc]
            #[derive(Debug, Clone, PartialEq #serde_derive)]
            #serde_untagged
            #[allow(dead_code, clippy::all)]
            pub enum #name #lt {
                #(#vars)*
                #extra
            }

            #tree_impl

            #kst
        }
    }

    /// `switch-on` case key -> `match` pattern.
    fn case_pattern(&self, key: &Expr, on: &ETy, cx: &Cx) -> Result<TokenStream> {
        let what = cx.what;
        let int = |v: i128| -> Result<TokenStream> {
            match i64::try_from(v).ok().or_else(|| u64::try_from(v).ok().map(|u| u as i64)) {
                Some(v) => Ok(int_lit(v)),
                None => bail!("{what}: case key {v} is out of range"),
            }
        };
        Ok(match (key, on) {
            (Expr::Int(v), ETy::Int | ETy::Enum(_)) => int(*v)?,
            (Expr::Unary { op: UnOp::Neg, e }, ETy::Int | ETy::Enum(_)) => match &**e {
                Expr::Int(v) => int(-*v)?,
                _ => bail!("{what}: case key is not a constant"),
            },
            (Expr::EnumRef { .. }, ETy::Int | ETy::Enum(_)) => self.expr(key, cx)?.0,
            (Expr::Str(s), ETy::Str) => quote!(#s),
            (Expr::Array(items), ETy::Bytes) => {
                let mut bytes = Vec::new();
                for it in items {
                    match it {
                        Expr::Int(v) if (0..=255).contains(v) => bytes.push(*v as u8),
                        _ => bail!("{what}: case key `{key}` is not a byte array"),
                    }
                }
                quote!(&[#(#bytes),*])
            }
            (Expr::Bool(b), ETy::Bool) => quote!(#b),
            _ => bail!("{what}: case key `{key}` does not match the `switch-on` type ({})", on.name()),
        })
    }

    pub(crate) fn field_rust_ty(&self, f: &Field) -> TokenStream {
        if f.lazy {
            let t = self.elem_rust_ty(&f.elem);
            return quote!(::kaitai_rt::LazyArray<'a, #t>);
        }
        let mut t =
            if f.process.is_some() { quote!(::kaitai_rt::__alloc::vec::Vec<u8>) } else { self.elem_rust_ty(&f.elem) };
        if !matches!(f.repeat, Repeat::None) {
            t = quote!(::kaitai_rt::__alloc::vec::Vec<#t>);
        }
        if f.cond.is_some() {
            t = quote!(::core::option::Option<#t>);
        }
        t
    }

    fn emit_type(&self, tid: usize) -> Result<TokenStream> {
        let ti = &self.types[tid];
        let name = ident(&ti.rust_name);
        let lt = if ti.needs_lt { quote!(<'a>) } else { quote!() };
        let doc = if tid == 0 {
            let parts: Vec<&str> = [self.title.as_deref(), ti.spec.doc.as_deref()].into_iter().flatten().collect();
            let joined = parts.join("\n\n");
            doc_attr(Some(joined.as_str()).filter(|s| !s.is_empty()))
        } else {
            doc_attr(ti.spec.doc.as_deref())
        };

        let fields = &ti.fields;
        // `Options::serde`: internal fields are not serialized.
        let skip = if self.serde { quote!(#[serde(skip)]) } else { quote!() };
        let serde_derive = if self.serde { quote!(, ::serde::Serialize) } else { quote!() };
        // `to-string` must be a string (only checked: Rust has `Debug`).
        if let Some(v) = ti.spec.extra.get("to-string") {
            let what = format!("{}: to-string", self.label(tid));
            let e = crate::value_expr(v, &what).and_then(|e| crate::parse_expr(&e, &what))?;
            let cx = Cx::for_self(tid, fields, &what, 0);
            match self.expr(&e, &cx)? {
                (_, ETy::Str) => {}
                (_, ty) => bail!("{what}: invalid type: expected a string, found {}", ty.name()),
            }
        }
        let mut decls = Vec::new();
        let mut reads = Vec::new();
        let mut inits = Vec::new();
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            let what = format!("{}: `{}`", self.label(tid), f.ks_id);
            let cx = Cx { prior: &fields[..i], self_mode: false, ..Cx::for_self(tid, fields, &what, 0) };
            let fid = names::field(&f.ks_id);
            let local = names::local(&f.ks_id);
            let ty = self.field_rust_ty(f);
            if f.param {
                params.push(quote!(#local: #ty));
                param_names.push(local.clone());
            } else if self.infinite.contains(&(tid, i)) {
                let tname = self.label(tid);
                reads.push(quote! {
                    let #local: #ty = return Err(::kaitai_rt::Error::InfiniteRecursion { type_name: #tname });
                });
            } else if self.tree {
                // Byte range of each field, for `_tree`.
                let read = self.emit_field_read(f, &cx)?;
                // Bit fields may start in a byte already begun.
                let start = if matches!(f.elem, ElemTy::Bits(..)) { quote!(io.bit_addr()) } else { quote!(io.addr()) };
                reads.push(quote! {
                    _spans[#i].0 = #start;
                    #read
                    _spans[#i].1 = io.addr();
                });
            } else {
                reads.push(self.emit_field_read(f, &cx)?);
            }
            let fdoc = doc_attr(f.doc.as_deref());
            decls.push(quote!(#fdoc pub #fid: #ty,));
            inits.push(quote!(#fid: #local));
        }

        // Instances computed while parsing (see `cache`).
        let mut cache_slots = Vec::new();
        for inst in &ti.instances {
            let key = (tid, inst.ks_id.clone());
            let ty = match &inst.kind {
                InstKind::Parse { field, .. } if self.cached.borrow().contains(&key) => self.field_rust_ty(field),
                InstKind::Value { .. } => match self.io_values.borrow().get(&key) {
                    Some(ty) => ty.rust(),
                    None => continue,
                },
                _ => continue,
            };
            let slot = ident(&format!("c_{}", inst.ks_id));
            let fid = ident(&format!("_c_{}", inst.ks_id));
            cache_slots.push(quote!(let mut #slot: ::core::option::Option<#ty> = ::core::option::Option::None;));
            decls.push(quote!(#skip #fid: ::core::option::Option<#ty>,));
            inits.push(quote!(#fid: #slot));
        }
        // Instances cached on first use (`Options::cache`).
        for inst in ti.instances.iter().filter(|i| self.caches(tid, i)) {
            let InstKind::Parse { field, .. } = &inst.kind else { continue };
            let ty = self.field_rust_ty(field);
            let fid = ident(&format!("_k_{}", inst.ks_id));
            decls.push(quote!(#skip #fid: ::kaitai_rt::InstanceCache<#ty>,));
            inits.push(quote!(#fid: ::core::default::Default::default()));
        }
        if ti.has_io() {
            decls.push(quote!(#skip _io: ::kaitai_rt::Reader<'a>, #skip _root_io: ::kaitai_rt::Reader<'a>,));
            inits.push(quote!(_io: io.clone()));
            inits.push(quote!(_root_io: _root_io.clone()));
        }
        let mut methods = Vec::new();
        for inst in &ti.instances {
            match self.emit_instance_method(tid, inst) {
                Ok(m) => methods.push(m),
                // A ternary over different struct types has no Rust type: no
                // method, but its uses see through it (see `expr`).
                Err(e)
                    if matches!(&inst.kind, InstKind::Value { expr: Expr::Ternary { .. }, .. })
                        && e.0.contains("ternary branches have different types") =>
                {
                    self.no_method.borrow_mut().insert((tid, inst.ks_id.clone()));
                    self.late_warning(format!(
                        "{}: instance `{}` mixes different types: no method is generated ({e})",
                        self.label(tid),
                        inst.ks_id
                    ));
                }
                Err(e) => return Err(e),
            }
        }
        for f in fields.iter().filter(|f| f.process.is_some()) {
            if matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_)) {
                methods.push(self.emit_processed_method(tid, f)?);
            }
        }
        // Computed endianness: evaluated on entry, or received from the caller.
        let mut prelude = quote!();
        match &ti.endian {
            TypeEndian::Computed { on, cases } => {
                let what = format!("{}: meta/endian", self.label(tid));
                let n_params = fields.iter().take_while(|f| f.param).count();
                let cx = Cx { prior: &fields[..n_params], self_mode: false, ..Cx::for_self(tid, fields, &what, 0) };
                let (on, on_ty) = self.expr(on, &cx)?;
                let mut arms = Vec::new();
                let mut default = quote!(_ => return Err(::kaitai_rt::Error::UndecidedEndianness),);
                for (key, e) in cases {
                    let le = *e == Endian::Le;
                    if matches!(key, Expr::Name(n) if n == "_") {
                        default = quote!(_ => #le,);
                        continue;
                    }
                    let pat = self.case_pattern(key, &on_ty, &cx)?;
                    arms.push(quote!(#pat => #le,));
                }
                prelude = quote! {
                    let _is_le: bool = match #on {
                        #(#arms)*
                        #default
                    };
                };
            }
            TypeEndian::None | TypeEndian::Fixed(_) | TypeEndian::Inherited => {}
        }
        if ti.endian.is_dynamic() {
            decls.push(quote!(#skip _is_le: bool,));
            inits.push(quote!(_is_le));
        }
        // Implicit `_parent`/`_root` parameters, discovered while emitting the
        // expressions above.
        for p in &self.ctx_params_of(tid) {
            let fid = names::field(&p.field.ks_id);
            let local = names::local(&p.field.ks_id);
            if p.kind == CtxKind::Ref {
                // Borrowed while parsing only: not stored.
                let ty = self.ref_ty(&p.field, tid);
                params.push(quote!(#local: #ty));
                param_names.push(local.clone());
                continue;
            }
            let ty = self.field_rust_ty(&p.field);
            params.push(quote!(#local: #ty));
            param_names.push(local.clone());
            decls.push(quote!(#[doc(hidden)] #skip pub #fid: #ty,));
            inits.push(quote!(#fid: #local));
        }
        // An inherited computed endianness comes last (see `emit_args`).
        if matches!(ti.endian, TypeEndian::Inherited) {
            params.push(quote!(_is_le: bool));
            param_names.push(ident("_is_le"));
        }

        let (span_start, span_end) = if self.tree {
            let n = fields.len();
            decls.push(
                quote!(#[doc(hidden)] #skip pub _spans: [(usize, usize); #n], #[doc(hidden)] #skip pub _span: (usize, usize),),
            );
            inits.push(quote!(_spans));
            inits.push(quote!(_span: (_start, io.addr())));
            (quote!(let _start = io.addr(); let mut _spans = [(0usize, 0usize); #n];), quote!())
        } else {
            (quote!(), quote!())
        };
        let origin = if self.write {
            decls.push(quote!(#[doc(hidden)] #skip pub _origin: ::kaitai_rt::Origin,));
            inits.push(quote!(_origin: _origin.end(io)));
            quote!(let _origin = ::kaitai_rt::Origin::start(io);)
        } else {
            quote!()
        };
        let tree = if self.tree { self.emit_tree(tid)? } else { quote!() };
        let write = if self.write { self.emit_write(tid) } else { quote!() };
        // The stream the struct was read from (`x._io` in Kaitai), e.g. to
        // pass to an instance method expecting `_root.x._io`.
        let io_accessor = if ti.has_io() {
            quote! {
                /// The stream this struct was read from.
                pub fn _io(&self) -> &::kaitai_rt::Reader<'a> {
                    &self._io
                }
            }
        } else {
            quote!()
        };

        let (parse_sig, io_ty) = if ti.needs_lt {
            (quote!(data: &'a [u8]), quote!(::kaitai_rt::Reader<'a>))
        } else {
            (quote!(data: &[u8]), quote!(::kaitai_rt::Reader<'_>))
        };

        Ok(quote! {
            #doc
            #[derive(Debug, Clone, PartialEq #serde_derive)]
            #[allow(dead_code, clippy::all)]
            pub struct #name #lt {
                #(#decls)*
            }

            #[allow(dead_code, unused_parens, unused_variables, unused_mut, unreachable_patterns, unreachable_code, clippy::all)]
            impl #lt #name #lt {
                /// Parses from an in-memory buffer (zero-copy).
                pub fn parse(#parse_sig #(, #params)*) -> ::kaitai_rt::Result<Self> {
                    Self::read(&mut ::kaitai_rt::Reader::new(data) #(, #param_names)*)
                }

                /// Parses from a stream, starting at its current position. The
                /// stream is also used as `_root._io`.
                pub fn read(io: &mut #io_ty #(, #params)*) -> ::kaitai_rt::Result<Self> {
                    let _root_io = io.clone();
                    Self::_read(io, &_root_io #(, #param_names)*)
                }

                #[doc(hidden)]
                pub fn _read(io: &mut #io_ty, _root_io: &#io_ty #(, #params)*) -> ::kaitai_rt::Result<Self> {
                    #span_start
                    #origin
                    #prelude
                    #(#cache_slots)*
                    #(#reads)*
                    #span_end
                    Ok(Self { #(#inits),* })
                }

                #(#methods)*

                #io_accessor

                #tree

                #write
            }
        })
    }

    /// The `root` argument for the `_tree` of `child`, called from a type of
    /// file `from`: the same root within a file, none across files.
    pub(crate) fn tree_root_arg(&self, from: usize, child: usize) -> TokenStream {
        if self.types[from].ns == self.types[child].ns {
            quote!(_tree_root)
        } else {
            quote!(::core::option::Option::None)
        }
    }

    /// Type of the `root` parameter of `_tree` in an item of type `owner`
    /// (`needs_lt`: the item has a lifetime parameter).
    pub(crate) fn tree_root_ty(&self, owner: usize, needs_lt: bool) -> TokenStream {
        let root = self.root_of(owner);
        let n = ident(&self.types[root].rust_name);
        match (self.types[root].needs_lt, needs_lt) {
            (false, _) => quote!(#n),
            (true, true) => quote!(#n<'a>),
            (true, false) => quote!(#n<'_>),
        }
    }

    /// `tree::Value` of an element, from a reference `x` to it.
    pub(crate) fn tree_elem(&self, x: TokenStream, elem: &ElemTy, from: usize) -> TokenStream {
        let v = quote!(::kaitai_rt::tree::Value);
        match elem {
            ElemTy::Prim(p) if p.float => quote!(#v::Float(*#x as f64)),
            ElemTy::Prim(_) => quote!(#v::Int(*#x as i128)),
            ElemTy::Bits(1, _) => quote!(#v::Bool(*#x)),
            ElemTy::Bits(..) => quote!(#v::Int(*#x as i128)),
            ElemTy::Bytes(_) => quote!(#v::bytes(&(#x)[..], o)),
            ElemTy::Str(..) => quote!(#v::Str(::kaitai_rt::__alloc::string::ToString::to_string(#x))),
            ElemTy::Enum { .. } => quote!(#v::Enum { name: (#x).ks_name(), value: (#x).to_i64() }),
            ElemTy::User { id, .. } => {
                let r = self.tree_root_arg(from, *id);
                quote!((#x)._tree(o, #r))
            }
            ElemTy::Switch(sid) => {
                let r = self.tree_root_arg(from, self.switches[*sid].owner);
                quote!((#x)._tree(o, #r))
            }
            ElemTy::Stream => quote!(#v::Null),
        }
    }

    /// `tree::Value` of a field-like value, from a reference `x` to it.
    fn tree_field(&self, x: TokenStream, elem: &ElemTy, repeat: &Repeat, cond: bool, from: usize) -> TokenStream {
        let v = quote!(::kaitai_rt::tree::Value);
        let body = |y: TokenStream| -> TokenStream {
            if matches!(repeat, Repeat::None) {
                self.tree_elem(y, elem, from)
            } else {
                let one = self.tree_elem(quote!(e), elem, from);
                quote!(#v::list(&(#y)[..], o, |e, o| #one))
            }
        };
        if cond {
            let inner = body(quote!(x));
            quote!(match #x {
                ::core::option::Option::Some(x) => #inner,
                ::core::option::Option::None => #v::Null,
            })
        } else {
            body(x)
        }
    }

    /// `tree::Value` of a `value` instance result (`v` is a reference).
    fn tree_ety(&self, ety: &ETy, from: usize) -> TokenStream {
        let v = quote!(::kaitai_rt::tree::Value);
        match ety {
            ETy::Int => quote!(#v::Int(*v as i128)),
            ETy::Float => quote!(#v::Float(*v)),
            ETy::Bool => quote!(#v::Bool(*v)),
            ETy::Str => quote!(#v::Str(::kaitai_rt::__alloc::string::ToString::to_string(v))),
            ETy::Bytes => quote!(#v::bytes(&v[..], o)),
            ETy::Enum(_) => quote!(#v::Enum { name: v.ks_name(), value: v.to_i64() }),
            ETy::User(id) => {
                let r = self.tree_root_arg(from, *id);
                quote!(v._tree(o, #r))
            }
            ETy::Opaque(sid) => {
                let r = self.tree_root_arg(from, self.switches[*sid].owner);
                quote!(v._tree(o, #r))
            }
            ETy::Array(el) => {
                let one = self.tree_elem(quote!(e), el, from);
                quote!(#v::list(&v[..], o, |e, o| #one))
            }
            ETy::LitArray(..) => quote!(#v::Str(::kaitai_rt::__alloc::format!("{:?}", v))),
            ETy::Io | ETy::Root => quote!(#v::Null),
        }
    }

    /// Arguments of instance `inst` of `tid` called from its own `_tree`, or
    /// `None` when they need values the tree cannot provide (`_parent`).
    pub(crate) fn tree_method_args(&self, tid: usize, inst: &str) -> Option<Vec<TokenStream>> {
        let args = self.root_method_args(tid, inst)?;
        // A reference into the result of another instance call would borrow
        // a temporary: not supported in a tree.
        let borrows_call = |a: &TokenStream| {
            let s = a.to_string();
            s.matches('?').count() > 1 && s.contains('&')
        };
        if args.iter().any(borrows_call) {
            return None;
        }
        Some(args)
    }

    /// Arguments of instance `inst` of `tid` (its context values), computed
    /// from `self` and the root (`_tree_root`), if they can be. They may
    /// borrow temporaries: use them within one statement.
    pub(crate) fn root_method_args(&self, tid: usize, inst: &str) -> Option<Vec<TokenStream>> {
        let what = format!("{}: tree of `{inst}`", self.label(tid));
        let cx = Cx { tree_root: true, ..Cx::for_self(tid, &self.types[tid].fields, &what, 0) };
        // Evaluating them must not require new parameters of `tid`.
        let before = (self.lazy_args.borrow()[tid].len(), self.ctx_params.borrow()[tid].len());
        let r = self.method_args(tid, inst, &quote!(self), &cx);
        let after = (self.lazy_args.borrow()[tid].len(), self.ctx_params.borrow()[tid].len());
        if after != before {
            self.lazy_args.borrow_mut()[tid].truncate(before.0);
            self.ctx_params.borrow_mut()[tid].truncate(before.1);
            return None;
        }
        r.ok()
    }

    /// `_tree`: the struct as a generic `tree::Value`.
    fn emit_tree(&self, tid: usize) -> Result<TokenStream> {
        let ti = &self.types[tid];
        let v = quote!(::kaitai_rt::tree::Value);
        let kind = |k: &str| {
            let k = ident(k);
            quote!(::kaitai_rt::tree::FieldKind::#k)
        };
        let mut pushes = Vec::new();
        let field_ty = |name: &str, k: TokenStream, value: TokenStream, span: TokenStream, ty: &str| quote!(_f.push(::kaitai_rt::tree::Field { name: #name, kind: #k, value: #value, span: #span, ty: #ty }););
        let field_at =
            |name: &str, k: TokenStream, value: TokenStream, span: TokenStream| field_ty(name, k, value, span, "");
        let field = |name: &str, k: TokenStream, value: TokenStream| {
            field_at(name, k, value, quote!(::core::option::Option::None))
        };
        for (i, f) in ti.fields.iter().enumerate() {
            let fid = names::field(&f.ks_id);
            let k = if f.param { kind("Param") } else { kind("Seq") };
            // Processed fields hold bytes.
            let elem = if f.process.is_some() {
                ElemTy::Bytes(BytesSpec { source: BytesSource::Owned, pad_right: None, terminate: None, term_width: 1 })
            } else {
                f.elem.clone()
            };
            let value = if f.lazy {
                // Parsed here, up to `max_items`.
                let one = self.tree_elem(quote!((&e)), &f.elem, tid);
                quote!({
                    let _l = &self.#fid;
                    let mut _v = ::kaitai_rt::__alloc::vec::Vec::new();
                    for _i in 0.._l.len().min(o.max_items) {
                        _v.push(match _l.get(_i) {
                            ::core::result::Result::Ok(e) => #one,
                            ::core::result::Result::Err(e) => #v::Error(::kaitai_rt::__alloc::string::ToString::to_string(&e)),
                        });
                    }
                    if _l.len() > o.max_items {
                        _v.push(#v::More(_l.len() - o.max_items));
                    }
                    #v::List(_v)
                })
            } else {
                self.tree_field(quote!((&self.#fid)), &elem, &f.repeat, f.cond.is_some(), tid)
            };
            let span = if f.param { quote!(::core::option::Option::None) } else { quote!(o.span(self._spans[#i])) };
            pushes.push(field_ty(&f.ks_id, k, value, span, &self.edit_type(f)));
            // ... and their parsed form.
            if f.process.is_some()
                && matches!(f.elem, ElemTy::User { .. } | ElemTy::Switch(_))
                && self.lazy_args_of(tid, &f.ks_id).is_empty()
            {
                let m = names::method(&f.ks_id);
                let repeat = !matches!(f.repeat, Repeat::None);
                let conv = self.tree_field(quote!((&r)), &f.elem, &f.repeat, f.cond.is_some() && !repeat, tid);
                let value = quote!(#v::or_error(self.#m().map(|r| #conv)));
                pushes.push(field(&f.ks_id, kind("Processed"), value));
            }
        }
        let mut instances = Vec::new();
        for inst in &ti.instances {
            if self.no_method.borrow().contains(&(tid, inst.ks_id.clone())) {
                continue;
            }
            let m = names::method(&inst.ks_id);
            // Context arguments: `_root` values come from the root passed to
            // `_tree`; others cannot be provided here.
            let margs = if self.lazy_args_of(tid, &inst.ks_id).is_empty() {
                Vec::new()
            } else {
                match self.tree_method_args(tid, &inst.ks_id) {
                    Some(a) => a,
                    None => {
                        instances.push(field(&inst.ks_id, kind("Instance"), quote!(#v::NeedsContext)));
                        continue;
                    }
                }
            };
            let conv = match &inst.kind {
                InstKind::Parse { field, .. } => {
                    let r = if self.caches(tid, inst) { quote!((r)) } else { quote!((&r)) };
                    self.tree_field(r, &field.elem, &field.repeat, field.cond.is_some(), tid)
                }
                InstKind::Value { expr, enum_id, cond } => {
                    let what = format!("{}: instance `{}`", self.label(tid), inst.ks_id);
                    let cx = Cx::for_self(tid, &ti.fields, &what, 0);
                    let ety = match enum_id {
                        Some(e) => ETy::Enum(*e),
                        None => match self.value_result(expr, &cx) {
                            Ok((_, ety, _)) => ety,
                            Err(_) => continue,
                        },
                    };
                    let one = self.tree_ety(&ety, tid);
                    if cond.is_some() {
                        quote!(match &r {
                            ::core::option::Option::Some(v) => #one,
                            ::core::option::Option::None => #v::Null,
                        })
                    } else {
                        quote!({ let v = &r; #one })
                    }
                }
            };
            // Values read from the data (bytes, strings, structs, switches):
            // where they are.
            let span = match &inst.kind {
                InstKind::Parse { field, .. } if matches!(field.repeat, Repeat::None) => {
                    let r = if self.caches(tid, inst) { quote!((r)) } else { quote!((&r)) };
                    match (&field.cond, self.span_of_elem(quote!(x), &field.elem)) {
                        (_, None) => None,
                        (None, Some(span)) => Some(quote!({ let x = #r; #span })),
                        (Some(_), Some(span)) => Some(quote!(match #r {
                            ::core::option::Option::Some(x) => #span,
                            ::core::option::Option::None => ::core::option::Option::None,
                        })),
                    }
                }
                _ => None,
            };
            // Arguments bound first: temporaries live as long as the result.
            let names: Vec<_> = (0..margs.len()).map(|i| ident(&format!("_a{i}"))).collect();
            // How it is encoded, when it is read from the data.
            let ty = match &inst.kind {
                InstKind::Parse { field, .. } => self.edit_type(field),
                _ => String::new(),
            };
            match span {
                None => {
                    let value = quote!(#v::or_error((|| -> ::kaitai_rt::Result<#v> {
                        #(let #names = #margs;)*
                        let r = self.#m(#(#names),*)?;
                        Ok(#conv)
                    })()));
                    instances.push(field_ty(
                        &inst.ks_id,
                        kind("Instance"),
                        value,
                        quote!(::core::option::Option::None),
                        &ty,
                    ));
                }
                Some(span) => {
                    let inst_name = &inst.ks_id;
                    let value = quote!(#v::or_error((|| -> ::kaitai_rt::Result<#v> {
                        #(let #names = #margs;)*
                        let r = self.#m(#(#names),*)?;
                        _s = #span;
                        Ok(#conv)
                    })()));
                    instances.push(quote!({
                        let mut _s = ::core::option::Option::None;
                        let _v = #value;
                        _f.push(::kaitai_rt::tree::Field { name: #inst_name, kind: ::kaitai_rt::tree::FieldKind::Instance, value: _v, span: _s, ty: #ty });
                    }));
                }
            }
        }
        let type_name = self.types[tid].path.last().cloned().unwrap_or_else(|| self.types[tid].ns.clone());
        let root_ty = self.tree_root_ty(tid, self.types[tid].needs_lt);
        // The root of the file: given by the caller, or `self` for the root.
        let root_binding = if self.root_of(tid) == tid {
            quote!(let _tree_root: ::core::option::Option<&#root_ty> = ::core::option::Option::Some(root.unwrap_or(self));)
        } else {
            quote!(let _tree_root = root;)
        };
        Ok(quote! {
            #[doc(hidden)]
            #[allow(dead_code, unused_mut, unused_variables, clippy::all)]
            pub fn _tree(
                &self,
                o: &mut ::kaitai_rt::tree::Ctx,
                root: ::core::option::Option<&#root_ty>,
            ) -> ::kaitai_rt::tree::Value {
                #root_binding
                if o.depth == 0 || o.max_nodes == 0 {
                    return #v::Truncated;
                }
                o.depth -= 1;
                o.max_nodes -= 1;
                let mut _f = ::kaitai_rt::__alloc::vec::Vec::new();
                #(#pushes)*
                if o.instances {
                    #(#instances)*
                }
                o.depth += 1;
                #v::Struct(::kaitai_rt::tree::Struct { type_name: #type_name, fields: _f, span: o.span(self._span) })
            }
        })
    }

    /// `&T` for a context value passed by reference; `'a` becomes `'_` when
    /// `tid` itself has no lifetime parameter.
    pub(crate) fn ref_ty(&self, f: &Field, tid: usize) -> TokenStream {
        let ty = if f.is_scalar() {
            self.field_rust_ty(f)
        } else {
            let t = self.elem_rust_ty(&f.elem);
            // Arrays as slices: callers may pass a `Vec` or a slice.
            if matches!(f.repeat, Repeat::None) {
                t
            } else {
                quote!([#t])
            }
        };
        let ty = quote!(&#ty);
        if self.types[tid].needs_lt {
            ty
        } else {
            ty.to_string().replace("'a", "'_").parse().expect("valid type")
        }
    }

    /// `, name: &T` for each context argument of the instance methods of `tid`.
    /// Signature parts of an instance method of `tid`: generics, receiver
    /// and context arguments. With context arguments, `self` and the
    /// arguments share one lifetime `'s`, so the result may borrow either.
    fn method_sig(&self, tid: usize, inst: &str) -> (TokenStream, TokenStream, Vec<TokenStream>) {
        let args = self.lazy_args_of(tid, inst);
        if args.is_empty() {
            return (quote!(), quote!(&self), Vec::new());
        }
        let params = args
            .iter()
            .map(|p| {
                let name = names::local(&p.field.ks_id);
                let ty = self.ref_ty(&p.field, tid);
                // `&T` -> `&'s T`; without a lifetime of its own, the type
                // ties borrowed arguments to `'s` too (see `method_ret`).
                let mut ty = ty.to_string().replacen('&', "&'s ", 1);
                if !self.types[tid].needs_lt {
                    ty = ty.replace("'_", "'s");
                }
                let ty: TokenStream = ty.parse().expect("valid type");
                quote!(#name: #ty)
            })
            .collect();
        (quote!(<'s>), quote!(&'s self), params)
    }

    /// Return type of a method of `tid` with generics `sl`: elided lifetimes
    /// become `'s`, and so does `'a` when the type has no lifetime (the
    /// result then borrows from the arguments).
    fn method_ret(&self, tid: usize, ret: TokenStream, sl: &TokenStream) -> TokenStream {
        let ret = name_lifetimes(ret, sl);
        if sl.is_empty() || self.types[tid].needs_lt {
            return ret;
        }
        ret.to_string().replace("'a", "'s").parse().expect("valid type")
    }

    /// Whether instance `inst` of `tid` is cached (`Options::cache`). Only
    /// values that do not borrow the input: a cell is invariant in its type,
    /// and caching `'a` data would make the struct invariant in `'a`.
    pub(crate) fn caches(&self, tid: usize, inst: &crate::Instance) -> bool {
        let InstKind::Parse { field, .. } = &inst.kind else { return false };
        self.cache
            && self.lazy_args_of(tid, &inst.ks_id).is_empty()
            && !self.cached.borrow().contains(&(tid, inst.ks_id.clone()))
            && !self.field_rust_ty(field).to_string().contains("'a")
    }

    fn emit_instance_method(&self, tid: usize, inst: &crate::Instance) -> Result<TokenStream> {
        let name = names::method(&inst.ks_id);
        let doc = crate::emit::doc_attr(inst.doc.as_deref());
        let what = format!("{}: instance `{}`", self.label(tid), inst.ks_id);
        let cx = Cx { cur_inst: Some(&inst.ks_id), ..Cx::for_self(tid, &self.types[tid].fields, &what, 0) };
        let is_le = if self.types[tid].endian.is_dynamic() { quote!(let _is_le = self._is_le;) } else { quote!() };
        let (ret, body) = match &inst.kind {
            InstKind::Value { expr, enum_id, cond } => {
                let (ret, val) = match enum_id {
                    Some(eid) => {
                        let val = match self.expr(expr, &cx)? {
                            (t, ETy::Int | ETy::Enum(_)) => t,
                            (_, ty) => bail!("{what}: `enum` on a {}", ty.name()),
                        };
                        let e = ident(&self.enums[*eid].rust_name);
                        (quote!(#e), quote!(#e::from_i64(#val)))
                    }
                    None => self.value_body(expr, &cx, &what)?.0,
                };
                match cond {
                    Some(c) => {
                        let c = self.bool_expr(c, &cx)?;
                        (
                            quote!(::core::option::Option<#ret>),
                            quote!(if #c { ::core::option::Option::Some(#val) } else { ::core::option::Option::None }),
                        )
                    }
                    None => (ret, val),
                }
            }
            InstKind::Parse { field, pos, io } if self.caches(tid, inst) => {
                let body = self.emit_positioned(field, pos.as_ref(), io.as_ref(), &cx)?;
                let fid = ident(&format!("_k_{}", inst.ks_id));
                let ty = self.field_rust_ty(field);
                (quote!(&#ty), quote!(self.#fid.get_or_try_init(|| ::kaitai_rt::Result::Ok(#body))?))
            }
            InstKind::Parse { field, pos, io } => {
                let body = self.emit_positioned(field, pos.as_ref(), io.as_ref(), &cx)?;
                let body = if self.cached.borrow().contains(&(tid, inst.ks_id.clone())) {
                    let fid = ident(&format!("_c_{}", inst.ks_id));
                    quote!(match &self.#fid {
                        ::core::option::Option::Some(v) => ::core::clone::Clone::clone(v),
                        ::core::option::Option::None => #body,
                    })
                } else {
                    body
                };
                (self.field_rust_ty(field), body)
            }
        };
        // Evaluated while parsing: that value (`io_values`).
        let body = match self.io_values.borrow().contains_key(&(tid, inst.ks_id.clone())) {
            true => {
                let fid = ident(&format!("_c_{}", inst.ks_id));
                let v = match &inst.kind {
                    InstKind::Value { enum_id: Some(e), .. } => {
                        let e = ident(&self.enums[*e].rust_name);
                        quote!(#e::from_i64(v))
                    }
                    _ => quote!(v),
                };
                let v = match &inst.kind {
                    InstKind::Value { cond: Some(_), .. } => quote!(::core::option::Option::Some(#v)),
                    _ => v,
                };
                quote!(match self.#fid {
                    ::core::option::Option::Some(v) => #v,
                    ::core::option::Option::None => #body,
                })
            }
            false => body,
        };
        let (sl, self_ref, mp) = self.method_sig(tid, &inst.ks_id);
        let ret = self.method_ret(tid, ret, &sl);
        let streams = self.stream_prelude(tid, &body);
        Ok(quote! {
            #doc
            pub fn #name #sl (#self_ref #(, #mp)*) -> ::kaitai_rt::Result<#ret> {
                #streams
                #is_le
                Ok(#body)
            }
        })
    }

    /// The streams a method body uses, bound from the struct. A type only
    /// stores its streams when one of its methods uses them (another
    /// emission pass follows when that changes).
    fn stream_prelude(&self, tid: usize, body: &TokenStream) -> TokenStream {
        let (io, rio) = (mentions(body, "io"), mentions(body, "_root_io"));
        if (io || rio) && !self.types[tid].has_io() {
            self.io_needed.borrow_mut().insert(tid);
        }
        let io = io.then(|| quote!(let io = &self._io;));
        let rio = rio.then(|| quote!(let _root_io = &self._root_io;));
        quote!(#io #rio)
    }

    /// `fn x(&self)` parsing a processed user type from its stored bytes.
    /// Parses a user type or switch-on value from processed bytes.
    pub(crate) fn parse_processed(&self, elem: &ElemTy, bytes: TokenStream, cx: &Cx) -> Result<TokenStream> {
        Ok(match elem {
            ElemTy::User { id, args, .. } => {
                let n = ident(&self.types[*id].rust_name);
                let args = self.emit_args(*id, args, cx)?;
                let (pre, r) = if self.types[*id].parent.is_none() && self.types[*id].ns != self.types[cx.tid].ns {
                    (quote!(let _rio = ::core::clone::Clone::clone(&_sub);), quote!(&_rio))
                } else {
                    (quote!(), quote!(_root_io))
                };
                quote!({
                    let mut _sub = ::kaitai_rt::Reader::new(#bytes);
                    #pre
                    #n::_read(&mut _sub, #r #(, #args)*)?
                })
            }
            ElemTy::Switch(_) => {
                let read = self.emit_elem(elem, &Cx { no_switch_size: true, ..*cx })?;
                quote!({
                    let mut _sub = ::kaitai_rt::Reader::new(#bytes);
                    let io = &mut _sub;
                    #read
                })
            }
            _ => bail!("{}: internal error: not a processed struct", cx.what),
        })
    }

    /// Rust type of a struct parsed from processed bytes (borrowing them).
    pub(crate) fn processed_ty(&self, elem: &ElemTy) -> TokenStream {
        let (n, lt) = match elem {
            ElemTy::User { id, .. } => (ident(&self.types[*id].rust_name), self.types[*id].needs_lt),
            ElemTy::Switch(sid) => (ident(&self.switches[*sid].rust_name), self.switches[*sid].needs_lt),
            _ => unreachable!("processed struct"),
        };
        if lt {
            quote!(#n<'_>)
        } else {
            quote!(#n)
        }
    }

    fn emit_processed_method(&self, tid: usize, f: &Field) -> Result<TokenStream> {
        let what = format!("{}: `{}`", self.label(tid), f.ks_id);
        let cx = Cx { cur_inst: Some(&f.ks_id), ..Cx::for_self(tid, &self.types[tid].fields, &what, 0) };
        let fid = names::field(&f.ks_id);
        let method = names::method(&f.ks_id);
        let ty = self.processed_ty(&f.elem);
        let p = self.parse_processed(&f.elem, quote!(_b), &cx)?;
        let parse = |bytes: TokenStream| quote!({ let _b: &[u8] = #bytes; #p });
        let (ret, body) = if !matches!(f.repeat, Repeat::None) {
            (
                quote!(::kaitai_rt::__alloc::vec::Vec<#ty>),
                quote!(self.#fid.iter().map(|_b| -> ::kaitai_rt::Result<_> { Ok(#p) }).collect::<::kaitai_rt::Result<::kaitai_rt::__alloc::vec::Vec<_>>>()?),
            )
        } else if f.cond.is_some() {
            let p = parse(quote!(_b));
            (
                quote!(::core::option::Option<#ty>),
                quote!(match &self.#fid {
                    ::core::option::Option::Some(_b) => ::core::option::Option::Some(#p),
                    ::core::option::Option::None => ::core::option::Option::None,
                }),
            )
        } else {
            (ty, parse(quote!(&self.#fid)))
        };
        let is_le = if self.types[tid].endian.is_dynamic() { quote!(let _is_le = self._is_le;) } else { quote!() };
        let doc = format!(" Parses `{}` from its processed bytes.", f.ks_id);
        let (sl, self_ref, mp) = self.method_sig(tid, &f.ks_id);
        let ret = self.method_ret(tid, ret, &sl);
        let streams = self.stream_prelude(tid, &body);
        Ok(quote! {
            #[doc = #doc]
            pub fn #method #sl (#self_ref #(, #mp)*) -> ::kaitai_rt::Result<#ret> {
                #streams
                #is_le
                Ok(#body)
            }
        })
    }

    /// Reads a lazy instance from a copy of its stream (the current `io`, or
    /// the `io:` expression), at `pos:` if given.
    pub(crate) fn emit_positioned(
        &self,
        field: &Field,
        pos: Option<&Expr>,
        io: Option<&Expr>,
        cx: &Cx,
    ) -> Result<TokenStream> {
        let src = match io {
            Some(e) => match self.expr(e, cx)? {
                (t, ETy::Io) => t,
                (_, ty) => bail!("{}: `io` must be a stream, found {}", cx.what, ty.name()),
            },
            None => quote!(io),
        };
        let seek = match pos {
            Some(p) => {
                let p = self.int_expr(p, cx)?;
                quote! {
                    let _pos = ::kaitai_rt::to_usize(#p)?;
                    _pio.seek(_pos)?;
                }
            }
            None => quote!(),
        };
        // `if:` is checked before seeking (the position may be invalid).
        let unconditional = Field { cond: None, ..field.clone() };
        let value = self.emit_field_value(&unconditional, &Cx { type_io: true, ..*cx })?;
        let block = quote!({
            let mut _pio = (#src).clone();
            #seek
            let _tio: &::kaitai_rt::Reader<'_> = &*io;
            let io = &mut _pio;
            #value
        });
        Ok(match &field.cond {
            Some(c) => {
                let c = self.bool_expr(c, cx)?;
                quote!(if #c { ::core::option::Option::Some(#block) } else { ::core::option::Option::None })
            }
            None => block,
        })
    }

    fn emit_field_read(&self, f: &Field, cx: &Cx) -> Result<TokenStream> {
        let local = names::local(&f.ks_id);
        let value = self.emit_field_value_unchecked(f, cx)?;
        if f.valid.is_empty() {
            return Ok(quote!(let #local = #value;));
        }
        // `valid:` runs once the field is assigned: its expression may use
        // the field itself (or instances depending on it).
        let idx = cx.all.iter().position(|x| x.ks_id == f.ks_id).expect("field of its own type");
        let vcx = Cx { prior: &cx.all[..=idx], ..*cx };
        let checks = self.emit_valid(f, quote!(&#local), &vcx)?;
        Ok(quote! {
            let #local = #value;
            #checks
        })
    }

    /// Checks of `f.valid` on the value referenced by `value`.
    fn emit_valid(&self, f: &Field, value: TokenStream, cx: &Cx) -> Result<TokenStream> {
        let vcx = Cx { underscore: Some(&f.elem), in_repeat: false, ..*cx };
        let id = &f.ks_id;
        let mut checks = Vec::new();
        for v in &f.valid {
            let ok = match v {
                Valid::Expr(e) => self.bool_expr(e, &vcx)?,
                Valid::InEnum => {
                    let ElemTy::Enum { id, .. } = &f.elem else { unreachable!("checked at resolution") };
                    let n = ident(&self.enums[*id].rust_name);
                    quote!(!::core::matches!(*_it, #n::Unknown(_)))
                }
            };
            checks.push(quote! {
                if !(#ok) {
                    return Err(::kaitai_rt::Error::ValidationFailed { field: #id });
                }
            });
        }
        // `_` is each element (a reference named `_it`).
        Ok(match (&f.cond, &f.repeat) {
            (None, Repeat::None) => quote!({ let _it = #value; #(#checks)* }),
            (None, _) => quote!(for _it in #value { #(#checks)* }),
            (Some(_), Repeat::None) => quote!(if let ::core::option::Option::Some(_it) = #value { #(#checks)* }),
            (Some(_), _) => quote! {
                if let ::core::option::Option::Some(_all) = #value {
                    for _it in _all { #(#checks)* }
                }
            },
        })
    }

    /// The value of a field, `valid:` included (used for instances).
    pub(crate) fn emit_field_value(&self, f: &Field, cx: &Cx) -> Result<TokenStream> {
        let value = self.emit_field_value_unchecked(f, cx)?;
        if f.valid.is_empty() {
            return Ok(value);
        }
        let checks = self.emit_valid(f, quote!(&_val), cx)?;
        Ok(quote!({
            let _val = #value;
            #checks
            _val
        }))
    }

    fn emit_field_value_unchecked(&self, f: &Field, cx: &Cx) -> Result<TokenStream> {
        if f.lazy {
            // Only the bytes are read; elements are parsed by `get(i)`.
            let (ElemTy::User { id, .. }, Repeat::Expr(n)) = (&f.elem, &f.repeat) else { unreachable!("lazy field") };
            let t = ident(&self.types[*id].rust_name);
            let size = (self.type_bits(*id, cx.what, 0)? / 8) as usize;
            let n = self.int_expr(n, cx)?;
            return Ok(
                quote!(::kaitai_rt::LazyArray::read(io, _root_io, ::kaitai_rt::to_usize(#n)?, #size, |io, root| #t::_read(io, root))?),
            );
        }

        let repeated = !matches!(f.repeat, Repeat::None);
        let elem_cx = Cx {
            in_repeat: repeated,
            parent_override: f.parent.as_ref(),
            building: if repeated && !cx.self_mode { Some(f) } else { None },
            ..*cx
        };
        let elem = match &f.process {
            Some(p) => self.emit_processed(f, p, &elem_cx)?,
            None => self.emit_elem(&f.elem, &elem_cx)?,
        };
        let elem_ty =
            if f.process.is_some() { quote!(::kaitai_rt::__alloc::vec::Vec<u8>) } else { self.elem_rust_ty(&f.elem) };
        let value = match &f.repeat {
            Repeat::None => elem,
            Repeat::Expr(e) => {
                let n = self.int_expr(e, cx)?;
                quote!({
                    let _n = ::kaitai_rt::to_usize(#n)?;
                    let mut _v: ::kaitai_rt::__alloc::vec::Vec<#elem_ty> = ::kaitai_rt::__alloc::vec::Vec::with_capacity(_n.min(4096));
                    for _ in 0.._n {
                        _v.push(#elem);
                    }
                    _v
                })
            }
            Repeat::Eos => quote!({
                let mut _v: ::kaitai_rt::__alloc::vec::Vec<#elem_ty> = ::kaitai_rt::__alloc::vec::Vec::new();
                while !io.is_eof() {
                    // An element that consumes nothing would loop forever.
                    let _mark = io.mark();
                    _v.push(#elem);
                    if io.mark() == _mark {
                        return Err(::kaitai_rt::Error::NoProgress { pos: _mark.0 });
                    }
                }
                _v
            }),
            Repeat::Until(e) => {
                let ucx = Cx { underscore: Some(&f.elem), ..elem_cx };
                let stop = self.bool_expr(e, &ucx)?;
                quote!({
                    let mut _v: ::kaitai_rt::__alloc::vec::Vec<#elem_ty> = ::kaitai_rt::__alloc::vec::Vec::new();
                    loop {
                        let _elem = #elem;
                        let _stop = {
                            let _it = &_elem;
                            #stop
                        };
                        _v.push(_elem);
                        if _stop {
                            break;
                        }
                    }
                    _v
                })
            }
        };
        let value = match &f.cond {
            Some(c) => {
                let c = self.bool_expr(c, cx)?;
                quote!(if #c { ::core::option::Option::Some(#value) } else { ::core::option::Option::None })
            }
            None => value,
        };
        Ok(value)
    }

    fn emit_elem(&self, e: &ElemTy, cx: &Cx) -> Result<TokenStream> {
        Ok(match e {
            ElemTy::Prim(p) => match &p.dyn_methods {
                Some((le, be)) => {
                    let (le, be) = (ident(le), ident(be));
                    quote!((if _is_le { io.#le()? } else { io.#be()? }))
                }
                None => {
                    let m = ident(&p.method);
                    quote!(io.#m()?)
                }
            },
            ElemTy::Bits(n, order) => {
                let read = match order {
                    Endian::Be => quote!(io.read_bits_int_be(#n)?),
                    Endian::Le => quote!(io.read_bits_int_le(#n)?),
                };
                if *n == 1 {
                    quote!((#read != 0))
                } else {
                    let t = bits_ty(*n);
                    quote!((#read as #t))
                }
            }
            ElemTy::Bytes(b) => self.emit_bytes(b, cx)?,
            ElemTy::Str(b, enc) => {
                let b = self.emit_bytes(b, cx)?;
                match enc {
                    Enc::Utf8 | Enc::Ascii => quote!(::kaitai_rt::bytes_to_str(#b)?),
                    Enc::Label(l) => quote!(::kaitai_rt::decode_label(#b, #l)?),
                    Enc::Decoded(e) => {
                        let e = ident(e);
                        quote!(::kaitai_rt::decode(#b, ::kaitai_rt::Encoding::#e)?)
                    }
                }
            }
            ElemTy::User { id, size, args, boxed } => {
                let n = ident(&self.types[*id].rust_name);
                let args = self.emit_args(*id, args, cx)?;
                // The root type of another file is the root of its own parse:
                // its `_root._io` is the stream it is read from.
                let own_root = self.types[*id].parent.is_none() && self.types[*id].ns != self.types[cx.tid].ns;
                let rio = |s: TokenStream| {
                    if own_root {
                        (quote!(let _rio = ::core::clone::Clone::clone(#s);), quote!(&_rio))
                    } else {
                        (quote!(), quote!(_root_io))
                    }
                };
                let read = match size {
                    None if own_root => {
                        let (pre, r) = rio(quote!(&*io));
                        quote!({
                            #pre
                            #n::_read(io, #r #(, #args)*)?
                        })
                    }
                    None => quote!(#n::_read(io, _root_io #(, #args)*)?),
                    Some(UserSize::Size(s)) => {
                        let s = self.int_expr(s, cx)?;
                        let (pre, r) = rio(quote!(&_sub));
                        quote!({
                            let mut _sub = io.substream(::kaitai_rt::to_usize(#s)?)?;
                            #pre
                            #n::_read(&mut _sub, #r #(, #args)*)?
                        })
                    }
                    Some(UserSize::Eos) => {
                        let (pre, r) = rio(quote!(&_sub));
                        quote!({
                            let mut _sub = io.substream_full();
                            #pre
                            #n::_read(&mut _sub, #r #(, #args)*)?
                        })
                    }
                    Some(UserSize::Bytes(b)) => {
                        let bytes = self.emit_bytes(b, cx)?;
                        let (pre, r) = rio(quote!(&_sub));
                        quote!({
                            let mut _sub = ::kaitai_rt::Reader::new(#bytes);
                            #pre
                            #n::_read(&mut _sub, #r #(, #args)*)?
                        })
                    }
                };
                if *boxed {
                    quote!(::kaitai_rt::__alloc::boxed::Box::new(#read))
                } else {
                    read
                }
            }
            ElemTy::Enum { src, id } => {
                let s = self.emit_elem(src, cx)?;
                let n = ident(&self.enums[*id].rust_name);
                quote!(#n::from_i64(#s as i64))
            }
            ElemTy::Stream => bail!("{}: internal error: a stream is never read", cx.what),
            ElemTy::Switch(id) => {
                let sw = &self.switches[*id];
                let name = ident(&sw.rust_name);
                let (on, on_ty) = self.expr(&sw.on, cx)?;
                // `switch-on` is evaluated in the parent stream, cases in the substream.
                let sub = match &sw.size {
                    _ if cx.no_switch_size => quote!(),
                    None => quote!(),
                    Some(UserSize::Size(e)) => {
                        let n = self.int_expr(e, cx)?;
                        quote! {
                            let mut _sub = io.substream(::kaitai_rt::to_usize(#n)?)?;
                            let io = &mut _sub;
                        }
                    }
                    Some(UserSize::Eos) => quote! {
                        let mut _sub = io.substream_full();
                        let io = &mut _sub;
                    },
                    Some(UserSize::Bytes(b)) => {
                        let bytes = self.emit_bytes(b, cx)?;
                        quote! {
                            let mut _sub = ::kaitai_rt::Reader::new(#bytes);
                            let io = &mut _sub;
                        }
                    }
                };
                let mut arms = Vec::new();
                for (key, vi) in &sw.arms {
                    let pat = self.case_pattern(key, &on_ty, cx)?;
                    let (v, e) = &sw.variants[*vi];
                    let v = ident(v);
                    let read = self.emit_elem(e, cx)?;
                    arms.push(quote!(#pat => #name::#v(#read),));
                }
                let fallback = match sw.fallback {
                    SwitchFallback::Default(d) => {
                        let (v, e) = &sw.variants[d];
                        let v = ident(v);
                        let read = self.emit_elem(e, cx)?;
                        quote!(_ => #name::#v(#read),)
                    }
                    SwitchFallback::Raw => quote!(_ => #name::Raw(io.read_bytes_full()),),
                    SwitchFallback::Unmatched => quote!(_ => #name::Unmatched,),
                };
                quote!({
                    let _on = #on;
                    #sub
                    match _on {
                        #(#arms)*
                        #fallback
                    }
                })
            }
        })
    }

    /// Raw bytes of a processed field, then the processing itself.
    fn emit_processed(&self, f: &Field, p: &Process, cx: &Cx) -> Result<TokenStream> {
        let raw = match &f.elem {
            ElemTy::Bytes(b) => self.emit_bytes(b, cx)?,
            ElemTy::User { size: Some(UserSize::Size(s)), .. } => {
                let s = self.int_expr(s, cx)?;
                quote!(io.read_bytes(::kaitai_rt::to_usize(#s)?)?)
            }
            ElemTy::User { size: Some(UserSize::Eos), .. } => quote!(io.read_bytes_full()),
            ElemTy::User { size: Some(UserSize::Bytes(b)), .. } => self.emit_bytes(b, cx)?,
            ElemTy::Switch(sid) => match &self.switches[*sid].size {
                Some(UserSize::Size(s)) => {
                    let s = self.int_expr(s, cx)?;
                    quote!(io.read_bytes(::kaitai_rt::to_usize(#s)?)?)
                }
                Some(UserSize::Eos) => quote!(io.read_bytes_full()),
                Some(UserSize::Bytes(b)) => self.emit_bytes(b, cx)?,
                None => bail!("{}: `process` needs a sized field", cx.what),
            },
            _ => bail!("{}: `process` needs a sized field", cx.what),
        };
        Ok(match p {
            Process::Zlib => quote!(::kaitai_rt::process_zlib(#raw)?),
            Process::Xor(k) => match self.expr(k, cx)? {
                (k, ETy::Int) => quote!(::kaitai_rt::process_xor_one(#raw, (#k) as u8)),
                (k, ETy::Bytes) => quote!(::kaitai_rt::process_xor_many(#raw, #k)),
                (_, ty) => bail!("{}: xor key must be an integer or bytes, found {}", cx.what, ty.name()),
            },
            Process::Rol { amount, right } => {
                let n = self.int_expr(amount, cx)?;
                let n = if *right { quote!((#n).wrapping_neg()) } else { n };
                quote!(::kaitai_rt::process_rotate_left(#raw, #n))
            }
            Process::Custom { path, args } => {
                // Resolved in the module that includes the generated code.
                let path: Vec<_> = path.iter().map(|s| ident(s)).collect();
                let mut vals = Vec::new();
                for a in args {
                    vals.push(match self.expr(a, cx)? {
                        (t, ETy::Int | ETy::Float | ETy::Bool | ETy::Bytes | ETy::Str) => t,
                        (_, ty) => bail!("{}: custom processor argument of type {}", cx.what, ty.name()),
                    });
                }
                quote!(#(#path)::*(#raw #(, #vals)*)?)
            }
        })
    }

    /// Arguments passed to the `read` of type `id`, converted to the declared
    /// parameter types.
    pub(crate) fn emit_args(&self, id: usize, args: &[Expr], cx: &Cx) -> Result<Vec<TokenStream>> {
        let what = cx.what;
        let explicit: Vec<&Field> = self.types[id].fields.iter().filter(|f| f.param).collect();
        if explicit.len() != args.len() {
            bail!("{what}: `{}` expects {} argument(s), {} given", self.label(id), explicit.len(), args.len());
        }
        // Implicit `_parent.x` / `_root.x` arguments, evaluated here in the
        // caller's context.
        let ctx = self.ctx_params_of(id);
        let mut pairs: Vec<(&Field, Expr, Option<&crate::CtxParam>)> =
            explicit.into_iter().zip(args.iter().cloned()).map(|(f, a)| (f, a, None)).collect();
        for p in &ctx {
            let arg = if p.root && self.root_of(id) != cx.tid {
                // Not called from the root: forward the caller's own `_root.x`.
                chain_expr("_root", &p.rest)
            } else if let (false, Some(parent)) = (p.root, cx.parent_override) {
                // `parent: e`: the callee's `_parent.x` is `e.x` here.
                prefix_expr(parent, &p.rest)
            } else {
                p.rest.clone()
            };
            pairs.push((&p.field, arg, Some(p)));
        }
        let mut out = Vec::new();
        let inherits = matches!(self.types[id].endian, TypeEndian::Inherited);
        for (p, a, ctx_param) in pairs {
            let lazy = ctx_param.is_some_and(|cp| cp.kind == CtxKind::Stored && !cp.parse_use);
            let acx = Cx { lazy_forward: lazy, ..*cx };
            let (t, ty) = match (self.expr(&a, &acx), ctx_param) {
                (Ok(v), _) => v,
                // Not available here (e.g. not parsed yet) but only needed by
                // the callee's instances: they receive it as an argument.
                (Err(_), Some(cp)) if cp.kind == CtxKind::Stored && !cp.parse_use => {
                    self.demote_ctx(id, &cp.key);
                    out.push(quote!(::core::unreachable!()));
                    continue;
                }
                (Err(e), _) => return Err(e),
            };
            if ctx_param.is_some_and(|cp| cp.kind == CtxKind::Ref) {
                // Structs and arrays evaluate to references already.
                out.push(t);
                continue;
            }
            // Array parameters: the callee keeps its own `Vec`.
            if !matches!(p.repeat, Repeat::None) {
                let elem_ty = self.elem_rust_ty(&p.elem);
                out.push(match &ty {
                    ETy::Array(_) => quote!((#t).to_vec()),
                    ETy::LitArray(e, _) if matches!(**e, ETy::Io) => quote!((#t).to_vec()),
                    ETy::LitArray(..) => {
                        quote!((#t).iter().map(|x| *x as #elem_ty).collect::<::kaitai_rt::__alloc::vec::Vec<_>>())
                    }
                    _ => bail!("{what}: argument `{}` expects an array, found {}", p.ks_id, ty.name()),
                });
                continue;
            }
            let mismatch = || -> Result<TokenStream> {
                bail!("{what}: argument `{}` expects a different type, found {}", p.ks_id, ty.name())
            };
            out.push(match (&p.elem, &ty) {
                (ElemTy::Prim(prim), ETy::Int) if !prim.float => {
                    let r = ident(prim.rust);
                    quote!((#t as #r))
                }
                (ElemTy::Prim(prim), ETy::Int | ETy::Float) if prim.float => {
                    let r = ident(prim.rust);
                    quote!((#t as #r))
                }
                (ElemTy::Bits(1, _), ETy::Bool) => t,
                (ElemTy::Bits(n, _), ETy::Int) if *n > 1 => {
                    let r = bits_ty(*n);
                    quote!((#t as #r))
                }
                (ElemTy::Str(..), ETy::Str) | (ElemTy::Bytes(_), ETy::Bytes) => t,
                (ElemTy::Stream, ETy::Io) => quote!((#t).clone()),
                (ElemTy::User { id: want, .. }, ETy::User(got)) if want == got => {
                    quote!(::core::clone::Clone::clone(#t))
                }
                (ElemTy::Enum { id, .. }, ETy::Int) => {
                    let e = ident(&self.enums[*id].rust_name);
                    quote!(#e::from_i64(#t))
                }
                (ElemTy::Enum { id, .. }, ETy::Enum(got)) if got == id => {
                    let e = ident(&self.enums[*id].rust_name);
                    quote!(#e::from_i64(#t))
                }
                _ => mismatch()?,
            });
        }
        if inherits {
            out.push(match &self.types[cx.tid].endian {
                TypeEndian::Computed { .. } | TypeEndian::Inherited => quote!(_is_le),
                TypeEndian::Fixed(e) => {
                    let le = *e == Endian::Le;
                    quote!(#le)
                }
                TypeEndian::None => {
                    bail!("{what}: `{}` inherits a computed endianness, but the caller has none", self.label(id))
                }
            });
        }
        Ok(out)
    }

    fn emit_bytes(&self, b: &BytesSpec, cx: &Cx) -> Result<TokenStream> {
        let mut out = match &b.source {
            BytesSource::Owned => bail!("{}: internal error: owned bytes are never read", cx.what),
            BytesSource::Contents(v) => quote!(io.ensure_fixed_contents(&[#(#v),*])?),
            BytesSource::Size(e) => {
                let s = self.int_expr(e, cx)?;
                quote!(io.read_bytes(::kaitai_rt::to_usize(#s)?)?)
            }
            BytesSource::Eos => quote!(io.read_bytes_full()),
            BytesSource::Term { term, include, consume, eos_error } => {
                quote!(io.read_bytes_term(#term, #include, #consume, #eos_error)?)
            }
            BytesSource::TermMulti { term, include, consume, eos_error } => {
                quote!(io.read_bytes_term_multi(&[#(#term),*], #include, #consume, #eos_error)?)
            }
        };
        match (b.terminate, b.pad_right) {
            (Some((t, inc)), pad) => {
                let pad = match pad {
                    Some(p) => quote!(::core::option::Option::Some(#p)),
                    None => quote!(::core::option::Option::None),
                };
                out = if b.term_width == 2 {
                    quote!(::kaitai_rt::bytes_terminate_or_strip_units(#out, &[#t, #t], #inc, #pad))
                } else {
                    quote!(::kaitai_rt::bytes_terminate_or_strip(#out, #t, #inc, #pad))
                };
            }
            (None, Some(p)) => out = quote!(::kaitai_rt::bytes_strip_right(#out, #p)),
            (None, None) => {}
        }
        Ok(out)
    }
}

fn emit_enum(e: &EnumInfo, serde: bool) -> TokenStream {
    let name = ident(&e.rust_name);
    let doc = format!(" Enum `{}`.", e.doc_path);
    let vars: Vec<_> = e.variants.iter().map(|(_, v, _, _)| ident(v)).collect();
    let vals: Vec<_> = e.variants.iter().map(|(v, _, _, _)| int_lit(*v)).collect();
    let docs: Vec<_> = e.variants.iter().map(|(_, _, d, _)| doc_attr(d.as_deref())).collect();
    let ks_ids: Vec<_> = e.variants.iter().map(|(_, _, _, id)| id.clone()).collect();
    // `Options::serde`: the member's Kaitai name, or the number when unknown.
    let serde_impl = if serde {
        quote! {
            impl ::serde::Serialize for #name {
                fn serialize<S: ::serde::Serializer>(&self, s: S) -> ::core::result::Result<S::Ok, S::Error> {
                    match self.ks_name() {
                        ::core::option::Option::Some(n) => s.serialize_str(n),
                        ::core::option::Option::None => s.serialize_i64(self.to_i64()),
                    }
                }
            }
        }
    } else {
        quote!()
    };
    quote! {
        #[doc = #doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(dead_code, clippy::all)]
        pub enum #name {
            #(#docs #vars,)*
            /// Value missing from the definition.
            Unknown(i64),
        }

        #[allow(unreachable_patterns)]
        impl #name {
            pub fn from_i64(v: i64) -> Self {
                match v {
                    #(#vals => Self::#vars,)*
                    other => Self::Unknown(other),
                }
            }

            /// Value and Kaitai name (empty for an unknown value).
            fn member(self) -> (i64, &'static str) {
                match self {
                    #(Self::#vars => (#vals, #ks_ids),)*
                    Self::Unknown(v) => (v, ""),
                }
            }

            #[inline]
            pub fn to_i64(self) -> i64 {
                self.member().0
            }

            /// The Kaitai name of the member (`None` for an unknown value).
            pub fn ks_name(self) -> ::core::option::Option<&'static str> {
                ::core::option::Option::Some(self.member().1).filter(|n| !n.is_empty())
            }
        }

        impl ::core::convert::From<#name> for i64 {
            fn from(v: #name) -> i64 {
                v.to_i64()
            }
        }

        #serde_impl

        impl ::kaitai_rt::KaitaiEnum for #name {
            fn to_i64(self) -> i64 {
                #name::to_i64(self)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::text_code_blocks;

    #[test]
    fn code_blocks_become_text() {
        assert_eq!(text_code_blocks("a\n```\nx\n```"), vec!["a", "```text", "x", "```"]);
        assert_eq!(text_code_blocks("```c\nx\n```"), vec!["```text", "x", "```"]);
        assert_eq!(text_code_blocks("a\n\n    x = 1\n    y\nb"), vec!["a", "", "```text", "x = 1", "y", "```", "b"]);
        // Indented continuation lines right after text are not code.
        assert_eq!(text_code_blocks("a\n    b"), vec!["a", "    b"]);
    }
}
