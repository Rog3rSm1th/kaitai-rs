//! Traduction des expressions Kaitai en Rust.
//!
//! Convention : les entiers sont toujours évalués en `i64`, les flottants en
//! `f64`. Les valeurs d'enum sont manipulées sous forme d'entiers.

use kaitai_expr::{BinOp, Expr, UnOp};
use proc_macro2::{Literal, TokenStream};
use quote::quote;

use crate::emit::{int_lit, Cx};
use crate::names::{self, ident};
use crate::{bail, check_encoding, variant_name, Compiler, ElemTy, Field, InstKind, Instance, Repeat, Result};

/// Limite d'expansion des instances qui se référencent entre elles.
const MAX_DEPTH: u8 = 32;

#[derive(Debug, Clone)]
pub(crate) enum ETy {
    Int,
    Float,
    Bool,
    Bytes,
    Str,
    /// Référence vers une struct générée.
    User(usize),
    /// Référence vers un `Vec` d'éléments.
    Array(Box<ElemTy>),
    Io,
    /// Référence vers l'enum d'un `switch-on` (non manipulable).
    Opaque(usize),
}

impl ETy {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            ETy::Int => "entier",
            ETy::Float => "flottant",
            ETy::Bool => "booléen",
            ETy::Bytes => "octets",
            ETy::Str => "chaîne",
            ETy::User(_) => "type utilisateur",
            ETy::Array(_) => "tableau",
            ETy::Io => "flux",
            ETy::Opaque(_) => "valeur switch-on",
        }
    }
    fn is_num(&self) -> bool {
        matches!(self, ETy::Int | ETy::Float)
    }
}

type Typed = (TokenStream, ETy);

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
    /// Type Rust renvoyé par une méthode d'instance `value:`.
    pub(crate) fn ety_rust_ty(&self, ety: &ETy, what: &str) -> Result<TokenStream> {
        Ok(match ety {
            ETy::Int => quote!(i64),
            ETy::Float => quote!(f64),
            ETy::Bool => quote!(bool),
            ETy::Str => quote!(&'a str),
            ETy::Bytes => quote!(&'a [u8]),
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
                quote!(&::std::vec::Vec<#t>)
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
            ETy::Io => bail!("{what} : une instance ne peut pas renvoyer un flux"),
        })
    }

    /// Accès à une instance du type `uid`.
    ///
    /// `recv` est le receveur de la méthode (`self`, `(&f_hdr)`…). `None`
    /// signifie qu'on est en train de parser ce type : l'instance est alors
    /// recopiée directement dans le code de parsing.
    fn instance_value(&self, uid: usize, inst: &Instance, recv: Option<TokenStream>, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        if cx.depth >= MAX_DEPTH {
            bail!("{what} : instances récursives (`{}`)", inst.ks_id);
        }
        let name = names::field(&inst.ks_id);
        match (&inst.kind, recv) {
            (InstKind::Value { expr, .. }, None) => {
                let icx = Cx { underscore: None, in_repeat: false, depth: cx.depth + 1, ..*cx };
                self.expr(expr, &icx)
            }
            (InstKind::Parse { field, pos }, None) => {
                let icx = Cx { underscore: None, in_repeat: false, depth: cx.depth + 1, ..*cx };
                let block = self.emit_positioned(field, pos, &icx)?;
                self.place_value(quote!((#block)), field)
            }
            (InstKind::Value { expr, enum_id }, Some(r)) => {
                // Type de la valeur : on génère l'expression dans le contexte de `uid`.
                let label = format!("{} : instance `{}`", self.label(uid), inst.ks_id);
                let scx = Cx::for_self(uid, &self.types[uid].fields, &label, cx.depth + 1);
                let (_, ety) = self.expr(expr, &scx)?;
                if enum_id.is_some() {
                    Ok((quote!((#r).#name()?.to_i64()), ETy::Int))
                } else {
                    Ok((quote!((#r).#name()?), ety))
                }
            }
            (InstKind::Parse { field, .. }, Some(r)) => self.place_value(quote!(((#r).#name()?)), field),
        }
    }

    pub(crate) fn int_expr(&self, e: &Expr, cx: &Cx) -> Result<TokenStream> {
        match self.expr(e, cx)? {
            (t, ETy::Int) => Ok(t),
            (_, ty) => bail!("{} : entier attendu, trouvé {}", cx.what, ty.name()),
        }
    }

    pub(crate) fn bool_expr(&self, e: &Expr, cx: &Cx) -> Result<TokenStream> {
        match self.expr(e, cx)? {
            (t, ETy::Bool) => Ok(t),
            (_, ty) => bail!("{} : booléen attendu, trouvé {}", cx.what, ty.name()),
        }
    }

    /// Valeur d'un champ à partir de son emplacement (`f_x`, `(&f_x).y`…).
    fn place_value(&self, place: TokenStream, f: &Field) -> Result<Typed> {
        let id = &f.ks_id;
        let r = if f.cond.is_some() {
            quote!(#place.as_ref().ok_or(::kaitai_rt::Error::MissingField(#id))?)
        } else {
            quote!((&#place))
        };
        if !matches!(f.repeat, Repeat::None) {
            return Ok((r, ETy::Array(Box::new(f.elem.clone()))));
        }
        Ok(self.ref_value(r, &f.elem))
    }

    /// Valeur d'un élément à partir d'une référence `&T`.
    fn ref_value(&self, r: TokenStream, elem: &ElemTy) -> Typed {
        match elem {
            ElemTy::Prim(p) if p.float => (quote!((*#r as f64)), ETy::Float),
            ElemTy::Prim(_) => (quote!((*#r as i64)), ETy::Int),
            ElemTy::Bits(1) => (quote!((*#r)), ETy::Bool),
            ElemTy::Bits(_) => (quote!((*#r as i64)), ETy::Int),
            ElemTy::Bytes(_) => (quote!((*#r)), ETy::Bytes),
            ElemTy::Str(_) => (quote!((*#r)), ETy::Str),
            ElemTy::User { id, .. } => (r, ETy::User(*id)),
            ElemTy::Enum { .. } => (quote!((#r).to_i64()), ETy::Int),
            ElemTy::Switch(id) => (r, ETy::Opaque(*id)),
        }
    }

    pub(crate) fn expr(&self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        Ok(match e {
            Expr::Int(v) => {
                if let Ok(v) = i64::try_from(*v) {
                    let l = Literal::i64_suffixed(v);
                    (quote!(#l), ETy::Int)
                } else if let Ok(v) = u64::try_from(*v) {
                    let l = Literal::u64_suffixed(v);
                    (quote!((#l as i64)), ETy::Int)
                } else {
                    bail!("{what} : entier {v} trop grand")
                }
            }
            Expr::Float(v) => {
                let l = Literal::f64_suffixed(*v);
                (quote!(#l), ETy::Float)
            }
            Expr::Bool(b) => (quote!(#b), ETy::Bool),
            Expr::Str(s) => (quote!(#s), ETy::Str),
            Expr::Array(items) => {
                let mut bytes = Vec::new();
                for it in items {
                    match it {
                        Expr::Int(v) if (0..=255).contains(v) => bytes.push(*v as u8),
                        _ => bail!("{what} : seuls les tableaux d'octets littéraux sont supportés"),
                    }
                }
                (quote!((&[#(#bytes),*][..])), ETy::Bytes)
            }
            Expr::Name(n) => self.name(n, cx)?,
            Expr::EnumRef { path, value } => {
                let segs: Vec<&str> = path.iter().map(String::as_str).collect();
                let eid = self.resolve_enum(cx.tid, &segs, what)?;
                let vname = variant_name(value);
                let info = &self.enums[eid];
                match info.variants.iter().find(|(_, v, _)| *v == vname) {
                    Some((v, _, _)) => (int_lit(*v), ETy::Int),
                    None => bail!("{what} : valeur `{value}` absente de l'enum `{}`", info.doc_path),
                }
            }
            Expr::Unary { op, e } => {
                let (t, ty) = self.expr(e, cx)?;
                match (op, &ty) {
                    (UnOp::Neg, ETy::Int) => (quote!((#t).wrapping_neg()), ETy::Int),
                    (UnOp::Neg, ETy::Float) => (quote!((-#t)), ETy::Float),
                    (UnOp::BitNot, ETy::Int) => (quote!((!#t)), ETy::Int),
                    (UnOp::Not, ETy::Bool) => (quote!((!#t)), ETy::Bool),
                    _ => bail!("{what} : opérateur {op:?} invalide sur {}", ty.name()),
                }
            }
            Expr::Binary { op, l, r } => self.binary(*op, l, r, cx)?,
            Expr::Ternary { cond, then, else_ } => {
                let c = self.bool_expr(cond, cx)?;
                let (t, tt) = self.expr(then, cx)?;
                let (f, ft) = self.expr(else_, cx)?;
                match (&tt, &ft) {
                    (ETy::Int, ETy::Int)
                    | (ETy::Float, ETy::Float)
                    | (ETy::Bool, ETy::Bool)
                    | (ETy::Str, ETy::Str)
                    | (ETy::Bytes, ETy::Bytes) => (quote!((if #c { #t } else { #f })), tt),
                    (ETy::User(a), ETy::User(b)) if a == b => (quote!((if #c { #t } else { #f })), tt),
                    (a, b) if a.is_num() && b.is_num() => {
                        let t = to_f64(t, a);
                        let f = to_f64(f, b);
                        (quote!((if #c { #t } else { #f })), ETy::Float)
                    }
                    _ => bail!("{what} : branches du ternaire de types différents ({} / {})", tt.name(), ft.name()),
                }
            }
            Expr::Attr { e, name } => self.attr(e, name, cx)?,
            Expr::Call { e, name, args } => {
                let (b, bty) = self.expr(e, cx)?;
                match (&bty, name.as_str(), args.as_slice()) {
                    (ETy::Str, "to_i", []) => (quote!(::kaitai_rt::str_to_i(#b, 10)?), ETy::Int),
                    (ETy::Str, "to_i", [radix]) => {
                        let r = self.int_expr(radix, cx)?;
                        (quote!(::kaitai_rt::str_to_i(#b, (#r) as u32)?), ETy::Int)
                    }
                    (ETy::Bytes, "to_s", [Expr::Str(enc)]) => {
                        check_encoding(enc, what)?;
                        (quote!(::kaitai_rt::bytes_to_str(#b)?), ETy::Str)
                    }
                    _ => bail!("{what} : méthode `.{name}(…)` non supportée sur {}", bty.name()),
                }
            }
            Expr::Index { e, idx } => {
                let (b, bty) = self.expr(e, cx)?;
                let i = self.int_expr(idx, cx)?;
                match bty {
                    ETy::Array(el) => self.ref_value(quote!(::kaitai_rt::index(#b, #i)?), &el),
                    ETy::Bytes => (quote!((*::kaitai_rt::index(#b, #i)? as i64)), ETy::Int),
                    other => bail!("{what} : indexation impossible sur {}", other.name()),
                }
            }
        })
    }

    fn name(&self, n: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        Ok(match n {
            "_io" => (quote!(io), ETy::Io),
            "_" => match cx.underscore {
                Some(el) => self.ref_value(quote!((&_it)), el),
                None => bail!("{what} : `_` n'est utilisable que dans `repeat-until`"),
            },
            "_index" if cx.in_repeat => (quote!((_v.len() as i64)), ETy::Int),
            "_index" => bail!("{what} : `_index` n'est utilisable que dans une répétition"),
            "_root" | "_parent" => bail!("{what} : `{n}` n'est pas encore supporté"),
            _ => {
                if let Some(f) = cx.prior.iter().find(|f| f.ks_id == n) {
                    if cx.self_mode {
                        let fid = names::field(n);
                        self.place_value(quote!(self.#fid), f)?
                    } else {
                        let l = names::local(n);
                        self.place_value(quote!(#l), f)?
                    }
                } else if let Some(inst) = self.types[cx.tid].instances.iter().find(|i| i.ks_id == n) {
                    let recv = if cx.self_mode { Some(quote!(self)) } else { None };
                    self.instance_value(cx.tid, inst, recv, cx)?
                } else if cx.all.iter().any(|f| f.ks_id == n) {
                    bail!("{what} : `{n}` est utilisé avant d'avoir été lu")
                } else {
                    bail!("{what} : champ `{n}` inconnu")
                }
            }
        })
    }

    fn attr(&self, e: &Expr, name: &str, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        let (b, bty) = self.expr(e, cx)?;
        Ok(match (&bty, name) {
            (ETy::Io, "size") => (quote!((io.size() as i64)), ETy::Int),
            (ETy::Io, "pos") => (quote!((io.pos() as i64)), ETy::Int),
            (ETy::Io, "eof") => (quote!(io.is_eof()), ETy::Bool),
            (ETy::User(uid), _) => {
                if let Some(f) = self.types[*uid].fields.iter().find(|f| f.ks_id == name) {
                    let fid = names::field(name);
                    self.place_value(quote!((#b).#fid), f)?
                } else if let Some(inst) = self.types[*uid].instances.iter().find(|i| i.ks_id == name) {
                    self.instance_value(*uid, inst, Some(b), cx)?
                } else {
                    bail!("{what} : `{}` n'a ni champ ni instance `{name}`", self.label(*uid))
                }
            }
            (ETy::Array(_), "size" | "length") | (ETy::Bytes, "size" | "length") => {
                (quote!((#b.len() as i64)), ETy::Int)
            }
            (ETy::Array(el), "first") => self.ref_value(quote!(::kaitai_rt::first(#b)?), el),
            (ETy::Array(el), "last") => self.ref_value(quote!(::kaitai_rt::last(#b)?), el),
            (ETy::Bytes, "first") => (quote!((*::kaitai_rt::first(#b)? as i64)), ETy::Int),
            (ETy::Bytes, "last") => (quote!((*::kaitai_rt::last(#b)? as i64)), ETy::Int),
            (ETy::Str, "length") => (quote!((#b.chars().count() as i64)), ETy::Int),
            (ETy::Str, "to_i") => (quote!(::kaitai_rt::str_to_i(#b, 10)?), ETy::Int),
            _ => bail!("{what} : propriété `.{name}` non supportée sur {}", bty.name()),
        })
    }

    fn binary(&self, op: BinOp, l: &Expr, r: &Expr, cx: &Cx) -> Result<Typed> {
        let what = cx.what;
        let (lt, lty) = self.expr(l, cx)?;
        let (rt, rty) = self.expr(r, cx)?;
        let o = op_tokens(op);
        let mismatch = || -> Result<Typed> {
            bail!("{what} : opérateur {op:?} invalide entre {} et {}", lty.name(), rty.name())
        };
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
                    bail!("{what} : la concaténation de chaînes n'est pas encore supportée")
                }
                _ => return mismatch(),
            },
            BinOp::Shl | BinOp::Shr | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                match (&lty, &rty) {
                    (ETy::Int, ETy::Int) => {
                        let t = match op {
                            BinOp::Shl => quote!((#lt).wrapping_shl((#rt) as u32)),
                            BinOp::Shr => quote!((#lt).wrapping_shr((#rt) as u32)),
                            _ => quote!((#lt #o #rt)),
                        };
                        (t, ETy::Int)
                    }
                    _ => return mismatch(),
                }
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                match (&lty, &rty) {
                    (ETy::Int, ETy::Int) | (ETy::Str, ETy::Str) | (ETy::Bytes, ETy::Bytes) => {
                        (quote!((#lt #o #rt)), ETy::Bool)
                    }
                    (ETy::Bool, ETy::Bool) if matches!(op, BinOp::Eq | BinOp::Ne) => {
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
