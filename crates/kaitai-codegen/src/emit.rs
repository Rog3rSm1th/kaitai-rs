//! Génération des structs, enums et fonctions de parsing.

use proc_macro2::{Literal, TokenStream};
use quote::quote;

use crate::names::{self, ident};
use crate::{
    bail, BytesSource, BytesSpec, Compiler, ElemTy, EnumInfo, Field, InstKind, Repeat, Result, SwitchFallback,
    UserSize,
};
use kaitai_expr::{Expr, UnOp};

use crate::expr::ETy;

/// Contexte de génération d'une expression.
#[derive(Clone, Copy)]
pub(crate) struct Cx<'f> {
    /// Type en cours de génération.
    pub tid: usize,
    /// Champs déjà lus (utilisables dans les expressions).
    pub prior: &'f [Field],
    /// Tous les champs du type (pour les messages d'erreur).
    pub all: &'f [Field],
    /// Élément courant pour `_` dans `repeat-until`.
    pub underscore: Option<&'f ElemTy>,
    /// Vrai à l'intérieur d'une boucle de répétition (`_index` disponible).
    pub in_repeat: bool,
    /// Contexte pour les messages d'erreur.
    pub what: &'f str,
    /// Vrai dans une méthode d'instance : les champs se lisent sur `self`.
    pub self_mode: bool,
    /// Profondeur d'expansion des instances (détection de cycles).
    pub depth: u8,
}

impl<'f> Cx<'f> {
    /// Contexte d'une méthode d'instance du type `tid`.
    pub fn for_self(tid: usize, all: &'f [Field], what: &'f str, depth: u8) -> Self {
        Cx { tid, prior: all, all, underscore: None, in_repeat: false, what, self_mode: true, depth }
    }
}

pub(crate) fn int_lit(v: i64) -> TokenStream {
    if v >= 0 {
        let l = Literal::i64_suffixed(v);
        quote!(#l)
    } else {
        let l: Literal = format!("{}i64", (v as i128).unsigned_abs()).parse().expect("littéral valide");
        quote!(- #l)
    }
}

pub(crate) fn doc_attr(s: Option<&str>) -> TokenStream {
    let Some(s) = s else { return quote!() };
    let lines = s.trim_end().lines().map(|l| format!(" {l}"));
    quote!(#(#[doc = #lines])*)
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
        let mut items = Vec::new();
        for tid in 0..self.types.len() {
            items.push(self.emit_type(tid)?);
        }
        for sid in 0..self.switches.len() {
            items.push(self.emit_switch_enum(sid));
        }
        for e in &self.enums {
            items.push(emit_enum(e));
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
            ElemTy::Bits(1) => quote!(bool),
            ElemTy::Bits(n) => bits_ty(*n),
            ElemTy::Bytes(_) => quote!(&'a [u8]),
            ElemTy::Str(_) => quote!(&'a str),
            ElemTy::User { id, .. } => self.type_ref(*id),
            ElemTy::Enum { id, .. } => {
                let n = ident(&self.enums[*id].rust_name);
                quote!(#n)
            }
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

    fn emit_switch_enum(&self, sid: usize) -> TokenStream {
        let sw = &self.switches[sid];
        let name = ident(&sw.rust_name);
        let lt = if sw.needs_lt { quote!(<'a>) } else { quote!() };
        let doc = format!(" Valeurs possibles de {}.", sw.label);
        let vars = sw.variants.iter().map(|(v, e)| {
            let v = ident(v);
            let t = self.elem_rust_ty(e);
            quote!(#v(#t),)
        });
        let extra = match sw.fallback {
            SwitchFallback::Default(_) => quote!(),
            SwitchFallback::Raw => quote! {
                /// Aucun cas ne correspond : octets bruts.
                Raw(&'a [u8]),
            },
            SwitchFallback::Unmatched => quote! {
                /// Aucun cas ne correspond : rien n'a été lu.
                Unmatched,
            },
        };
        quote! {
            #[doc = #doc]
            #[derive(Debug, Clone, PartialEq)]
            pub enum #name #lt {
                #(#vars)*
                #extra
            }
        }
    }

    /// Clé d'un cas de `switch-on` → motif de `match`.
    fn case_pattern(&self, key: &Expr, on: &ETy, cx: &Cx) -> Result<TokenStream> {
        let what = cx.what;
        let int = |v: i128| -> Result<TokenStream> {
            match i64::try_from(v).ok().or_else(|| u64::try_from(v).ok().map(|u| u as i64)) {
                Some(v) => Ok(int_lit(v)),
                None => bail!("{what} : clé {v} hors limites"),
            }
        };
        Ok(match (key, on) {
            (Expr::Int(v), ETy::Int) => int(*v)?,
            (Expr::Unary { op: UnOp::Neg, e }, ETy::Int) => match &**e {
                Expr::Int(v) => int(-*v)?,
                _ => bail!("{what} : clé de cas non constante"),
            },
            (Expr::EnumRef { .. }, ETy::Int) => self.expr(key, cx)?.0,
            (Expr::Str(s), ETy::Str) => quote!(#s),
            (Expr::Bool(b), ETy::Bool) => quote!(#b),
            _ => bail!("{what} : clé de cas {key:?} incompatible avec `switch-on` ({})", on.name()),
        })
    }

    pub(crate) fn field_rust_ty(&self, f: &Field) -> TokenStream {
        let mut t = self.elem_rust_ty(&f.elem);
        if !matches!(f.repeat, Repeat::None) {
            t = quote!(::std::vec::Vec<#t>);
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
        let mut decls = Vec::new();
        let mut reads = Vec::new();
        let mut inits = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            let what = format!("{} : `{}`", self.label(tid), f.ks_id);
            let cx = Cx {
                tid,
                prior: &fields[..i],
                all: fields,
                underscore: None,
                in_repeat: false,
                what: &what,
                self_mode: false,
                depth: 0,
            };
            reads.push(self.emit_field_read(f, &cx)?);
            let fid = names::field(&f.ks_id);
            let local = names::local(&f.ks_id);
            let ty = self.field_rust_ty(f);
            let fdoc = doc_attr(f.doc.as_deref());
            decls.push(quote!(#fdoc pub #fid: #ty,));
            inits.push(quote!(#fid: #local));
        }

        if ti.has_io() {
            decls.push(quote!(_io: ::kaitai_rt::Reader<'a>,));
            inits.push(quote!(_io: io.clone()));
        }
        let mut methods = Vec::new();
        for inst in &ti.instances {
            methods.push(self.emit_instance_method(tid, inst)?);
        }

        let (parse_sig, io_ty) = if ti.needs_lt {
            (quote!(data: &'a [u8]), quote!(::kaitai_rt::Reader<'a>))
        } else {
            (quote!(data: &[u8]), quote!(::kaitai_rt::Reader<'_>))
        };

        Ok(quote! {
            #doc
            #[derive(Debug, Clone, PartialEq)]
            pub struct #name #lt {
                #(#decls)*
            }

            #[allow(unused_parens, unused_variables, unused_mut, unreachable_patterns, clippy::all)]
            impl #lt #name #lt {
                /// Parse depuis un buffer en mémoire (sans copie).
                pub fn parse(#parse_sig) -> ::kaitai_rt::Result<Self> {
                    Self::read(&mut ::kaitai_rt::Reader::new(data))
                }

                /// Parse depuis un flux, à partir de sa position courante.
                pub fn read(io: &mut #io_ty) -> ::kaitai_rt::Result<Self> {
                    #(#reads)*
                    Ok(Self { #(#inits),* })
                }

                #(#methods)*
            }
        })
    }

    fn emit_instance_method(&self, tid: usize, inst: &crate::Instance) -> Result<TokenStream> {
        let name = names::field(&inst.ks_id);
        let doc = crate::emit::doc_attr(inst.doc.as_deref());
        let what = format!("{} : instance `{}`", self.label(tid), inst.ks_id);
        let cx = Cx::for_self(tid, &self.types[tid].fields, &what, 0);
        Ok(match &inst.kind {
            InstKind::Value { expr, enum_id } => {
                let (val, ety) = self.expr(expr, &cx)?;
                let (ret, val) = match enum_id {
                    Some(eid) => {
                        if !matches!(ety, ETy::Int) {
                            bail!("{what} : `enum` sur une valeur non entière");
                        }
                        let e = ident(&self.enums[*eid].rust_name);
                        (quote!(#e), quote!(#e::from_i64(#val)))
                    }
                    None => (self.ety_rust_ty(&ety, &what)?, val),
                };
                quote! {
                    #doc
                    pub fn #name(&self) -> ::kaitai_rt::Result<#ret> {
                        let io = &self._io;
                        Ok(#val)
                    }
                }
            }
            InstKind::Parse { field, pos } => {
                let ret = self.field_rust_ty(field);
                let body = self.emit_positioned(field, pos, &cx)?;
                quote! {
                    #doc
                    pub fn #name(&self) -> ::kaitai_rt::Result<#ret> {
                        let io = &self._io;
                        Ok(#body)
                    }
                }
            }
        })
    }

    /// Lecture d'une instance `pos:` dans une copie du flux courant `io`.
    pub(crate) fn emit_positioned(&self, field: &Field, pos: &Expr, cx: &Cx) -> Result<TokenStream> {
        let p = self.int_expr(pos, cx)?;
        let value = self.emit_field_value(field, cx)?;
        Ok(quote!({
            let _pos = ::kaitai_rt::to_usize(#p)?;
            let mut _pio = io.clone();
            _pio.seek(_pos)?;
            let io = &mut _pio;
            #value
        }))
    }

    fn emit_field_read(&self, f: &Field, cx: &Cx) -> Result<TokenStream> {
        let local = names::local(&f.ks_id);
        let value = self.emit_field_value(f, cx)?;
        Ok(quote!(let #local = #value;))
    }

    pub(crate) fn emit_field_value(&self, f: &Field, cx: &Cx) -> Result<TokenStream> {
        let elem_cx = Cx { in_repeat: !matches!(f.repeat, Repeat::None), ..*cx };
        let elem = self.emit_elem(&f.elem, &elem_cx)?;
        let value = match &f.repeat {
            Repeat::None => elem,
            Repeat::Expr(e) => {
                let n = self.int_expr(e, cx)?;
                quote!({
                    let _n = ::kaitai_rt::to_usize(#n)?;
                    let mut _v = ::std::vec::Vec::with_capacity(_n.min(4096));
                    for _ in 0.._n {
                        _v.push(#elem);
                    }
                    _v
                })
            }
            Repeat::Eos => quote!({
                let mut _v = ::std::vec::Vec::new();
                while !io.is_eof() {
                    _v.push(#elem);
                }
                _v
            }),
            Repeat::Until(e) => {
                let ucx = Cx { underscore: Some(&f.elem), ..elem_cx };
                let stop = self.bool_expr(e, &ucx)?;
                quote!({
                    let mut _v = ::std::vec::Vec::new();
                    loop {
                        let _it = #elem;
                        let _stop = #stop;
                        _v.push(_it);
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
            ElemTy::Prim(p) => {
                let m = ident(&p.method);
                quote!(io.#m()?)
            }
            ElemTy::Bits(1) => quote!((io.read_bits_int_be(1)? != 0)),
            ElemTy::Bits(n) => {
                let t = bits_ty(*n);
                quote!((io.read_bits_int_be(#n)? as #t))
            }
            ElemTy::Bytes(b) => self.emit_bytes(b, cx)?,
            ElemTy::Str(b) => {
                let b = self.emit_bytes(b, cx)?;
                quote!(::kaitai_rt::bytes_to_str(#b)?)
            }
            ElemTy::User { id, size } => {
                let n = ident(&self.types[*id].rust_name);
                match size {
                    None => quote!(#n::read(io)?),
                    Some(UserSize::Size(s)) => {
                        let s = self.int_expr(s, cx)?;
                        quote!({
                            let mut _sub = io.substream(::kaitai_rt::to_usize(#s)?)?;
                            #n::read(&mut _sub)?
                        })
                    }
                    Some(UserSize::Eos) => quote!({
                        let mut _sub = io.substream_full();
                        #n::read(&mut _sub)?
                    }),
                }
            }
            ElemTy::Enum { src, id } => {
                let s = self.emit_elem(src, cx)?;
                let n = ident(&self.enums[*id].rust_name);
                quote!(#n::from_i64(#s as i64))
            }
            ElemTy::Switch(id) => {
                let sw = &self.switches[*id];
                let name = ident(&sw.rust_name);
                let (on, on_ty) = self.expr(&sw.on, cx)?;
                // `switch-on` est évalué dans le flux parent, les cas dans le sous-flux.
                let sub = match &sw.size {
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

    fn emit_bytes(&self, b: &BytesSpec, cx: &Cx) -> Result<TokenStream> {
        let mut out = match &b.source {
            BytesSource::Contents(v) => quote!(io.ensure_fixed_contents(&[#(#v),*])?),
            BytesSource::Size(e) => {
                let s = self.int_expr(e, cx)?;
                quote!(io.read_bytes(::kaitai_rt::to_usize(#s)?)?)
            }
            BytesSource::Eos => quote!(io.read_bytes_full()),
            BytesSource::Term { term, include, consume, eos_error } => {
                quote!(io.read_bytes_term(#term, #include, #consume, #eos_error)?)
            }
        };
        if let Some(p) = b.pad_right {
            out = quote!(::kaitai_rt::bytes_strip_right(#out, #p));
        }
        if let Some((t, inc)) = b.terminate {
            out = quote!(::kaitai_rt::bytes_terminate(#out, #t, #inc));
        }
        Ok(out)
    }
}

fn emit_enum(e: &EnumInfo) -> TokenStream {
    let name = ident(&e.rust_name);
    let doc = format!(" Enum `{}`.", e.doc_path);
    let vars: Vec<_> = e.variants.iter().map(|(_, v, _)| ident(v)).collect();
    let vals: Vec<_> = e.variants.iter().map(|(v, _, _)| int_lit(*v)).collect();
    let docs: Vec<_> = e.variants.iter().map(|(_, _, d)| doc_attr(d.as_deref())).collect();
    quote! {
        #[doc = #doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum #name {
            #(#docs #vars,)*
            /// Valeur absente de la définition.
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

            pub fn to_i64(self) -> i64 {
                match self {
                    #(Self::#vars => #vals,)*
                    Self::Unknown(v) => v,
                }
            }
        }

        impl ::core::convert::From<#name> for i64 {
            fn from(v: #name) -> i64 {
                v.to_i64()
            }
        }
    }
}
