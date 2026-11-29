//! Serialization (`Options::write`): `_write(&self, &mut Writer)` and
//! `_to_bytes()` on every struct, the counterpart of `_read`.
//!
//! Sizes (`size: len`) are computed from the struct's own fields; a value
//! that does not fit its size is an error, never a silently wrong file.
//! Types that cannot be written (data read by `pos`/`io` instances, which is
//! not stored; custom processors; sizes depending on the stream) get a
//! `_write` returning `Error::WriteUnsupported`, and a compiler warning.

use proc_macro2::TokenStream;
use quote::quote;

use kaitai_expr::Expr;

use crate::emit::Cx;
use crate::names::{self, ident};
use crate::{
    bail, BytesSource, BytesSpec, Compiler, ElemTy, Enc, Field, InstKind, Process, Repeat, Result, SwitchFallback,
    UserSize,
};

impl Compiler<'_> {
    /// `_write` and `_to_bytes` of type `tid`.
    pub(crate) fn emit_write(&self, tid: usize) -> TokenStream {
        let rt = quote!(::kaitai_rt);
        // Tells apart objects of different types read at the same place
        // (FNV-1a of the type's name, folded to 32 bits for 32-bit targets).
        let type_key =
            self.types[tid].rust_name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
        let type_key = proc_macro2::Literal::u32_unsuffixed(type_key);
        let type_key = quote!((#type_key as usize));
        let to_bytes = quote! {
            /// The struct, serialized. Bytes of the original data that no
            /// field describes are not in the struct: if there are some, it
            /// is an error (`WriteIncomplete`), see `_to_bytes_from`.
            pub fn _to_bytes(&self) -> #rt::Result<#rt::__alloc::vec::Vec<u8>> {
                let mut w = #rt::Writer::new();
                self._write(&mut w)?;
                w.finish_from(&self._origin, ::core::option::Option::None)
            }

            /// The struct, serialized, with the bytes no field describes
            /// taken from `original`, the data it was parsed from (an error
            /// if fields moved: their place would not be known).
            pub fn _to_bytes_from(&self, original: &[u8]) -> #rt::Result<#rt::__alloc::vec::Vec<u8>> {
                let mut w = #rt::Writer::new();
                self._write(&mut w)?;
                w.finish_from(&self._origin, ::core::option::Option::Some(original))
            }

            /// Identity of the object, to find its stream when writing: where
            /// it was read, and its type (an instance computed again gives
            /// a new object, read from the same place); its address in
            /// memory for objects built in code.
            #[doc(hidden)]
            pub fn _addr(&self) -> usize {
                match self._origin.addr {
                    0 => self as *const Self as *const u8 as usize,
                    at => at.wrapping_mul(0x9e37_79b9_7f4a_7c15u64 as usize) ^ #type_key,
                }
            }
        };
        // `_write_in` receives the root of the file (as `_tree` does), for
        // the `_root` values needed when writing: types that need none are
        // generated as before; the others read them from the root.
        let root_ty = self.tree_root_ty(tid, self.types[tid].needs_lt);
        let root_binding = if self.root_of(tid) == tid {
            quote!(let _tree_root: ::core::option::Option<&#root_ty> = ::core::option::Option::Some(root.unwrap_or(self));)
        } else {
            quote!(let _tree_root = root;)
        };
        let body = self.write_body(tid, false).or_else(|e| self.write_body(tid, true).map_err(|_| e));
        let body = match body {
            Ok(body) => quote!(#body Ok(())),
            Err(e) => {
                self.late_warning(format!("{}: cannot be written ({})", self.label(tid), e.0));
                let why = e.0;
                quote!(Err(#rt::Error::WriteUnsupported(#why)))
            }
        };
        quote! {
            /// Serializes the struct: the counterpart of `read`.
            pub fn _write(&self, io: &mut #rt::Writer) -> #rt::Result<()> {
                self._write_in(io, ::core::option::Option::None)
            }

            #[doc(hidden)]
            #[allow(dead_code, unused_variables, unreachable_code, clippy::all)]
            pub fn _write_in(&self, io: &mut #rt::Writer, root: ::core::option::Option<&#root_ty>) -> #rt::Result<()> {
                #root_binding
                #body
            }
            #to_bytes
        }
    }

    /// `with_root`: `_root` values are read from the root (`_tree_root`).
    fn write_body(&self, tid: usize, with_root: bool) -> Result<TokenStream> {
        let ti = &self.types[tid];
        let what = format!("{}: write", self.label(tid));
        let cx = Cx { writing: true, tree_root: with_root, ..Cx::for_self(tid, &ti.fields, &what, 0) };
        let mut out = vec![quote!(let _start = io.begin(&self._origin);)];
        for f in ti.fields.iter().filter(|f| !f.param) {
            let fid = names::field(&f.ks_id);
            out.push(self.write_value(f, quote!((&self.#fid)), &cx)?);
        }
        out.push(quote!(io.end_fields(&self._origin, _start);));
        // Instances read from the type's own stream at `pos:` are written
        // back there, as read (the writer moves like the reader does).
        for inst in &ti.instances {
            let InstKind::Parse { field, pos, io } = &inst.kind else { continue };
            let id = &inst.ks_id;
            let Some(pos) = pos else {
                // A type that reads nothing (it decodes its parameters): there
                // is nothing to write.
                if self.reads_nothing(&field.elem) {
                    continue;
                }
                bail!("instance `{id}` has no `pos`")
            };
            // The stream it is read from: its own, or another one (`io:`),
            // whose bytes are patched in once that stream is written.
            let target = match io {
                None => None,
                Some(Expr::Name(n)) if n == "_io" => None,
                Some(Expr::Attr { e, name }) if name == "_io" => Some(match &**e {
                    Expr::Name(n) if n == "_root" => quote!(::kaitai_rt::Target::Root),
                    Expr::Name(n) if n == "_parent" => quote!(::kaitai_rt::Target::Parent),
                    obj => match self.expr(obj, &cx) {
                        Ok((t, crate::expr::ETy::User(_))) => quote!(::kaitai_rt::Target::Stream((#t)._addr())),
                        Ok(_) => bail!("instance `{id}`: `io` must be the stream of a struct"),
                        // Reached through context values: the stream's
                        // object is written by its owner. When its type
                        // reads that stream to the end, the instance's bytes
                        // are among its values: nothing to write here.
                        Err(_) if self.stream_owner_covers(tid, obj) => continue,
                        Err(e) => return Err(e),
                    },
                }),
                Some(_) => bail!("instance `{id}`: unsupported `io`"),
            };
            if target.is_some() {
                if let ElemTy::User { id: vid, size: None, .. } = &field.elem {
                    let nested =
                        self.types[*vid].instances.iter().any(|i| matches!(i.kind, InstKind::Parse { io: None, .. }));
                    if nested {
                        bail!("instance `{id}`: its type reads its own stream at `pos`, in another stream");
                    }
                }
            }
            // Context values of the instance, from the root when known.
            let margs = if self.lazy_args_of(tid, id).is_empty() {
                Vec::new()
            } else if with_root {
                match self.root_method_args(tid, id) {
                    Some(a) => a,
                    None => bail!("instance `{id}` needs context values"),
                }
            } else {
                bail!("instance `{id}` needs context values")
            };
            let m = names::method(id);
            let p = self.int_expr(pos, &cx)?;
            // Cached instances return a reference already. The value is the
            // scrutinee of a `match`: temporaries of its arguments live
            // until the instance is written.
            let value =
                if self.caches(tid, inst) { quote!(self.#m(#(#margs),*)?) } else { quote!(&self.#m(#(#margs),*)?) };
            let write = self.write_value(field, quote!(_inst), &cx)?;
            let key = format!("{}.{id}", self.label(tid));
            let stream = target.clone().unwrap_or(quote!(::kaitai_rt::Target::Here));
            let place = match target {
                None => quote! {
                    let _saved = io.enter_instance(_at);
                    #write
                    io.leave_instance(_saved);
                },
                Some(target) => quote! {
                    let mut _vw = ::kaitai_rt::Writer::for_child(::core::option::Option::None);
                    {
                        let io = &mut _vw;
                        #write
                    }
                    io.patch_child(#target, _at, _vw);
                },
            };
            out.push(quote!({
                let _at = ::kaitai_rt::to_usize(#p)?;
                if io.claim_instance(#stream, _at, #key) {
                    match #value {
                        _inst => {
                            #place
                        }
                    }
                }
            }));
        }
        Ok(quote!(#(#out)*))
    }

    /// Whether `obj` (an `io:` object of an instance of `tid`) has a type
    /// whose fields read its whole stream: its last field repeats or reads
    /// up to the end of the stream.
    fn stream_owner_covers(&self, tid: usize, obj: &Expr) -> bool {
        let what = format!("{}: stream owner", self.label(tid));
        let cx = Cx::for_self(tid, &self.types[tid].fields, &what, 0);
        // Only to know its type: it must not need new values.
        let before = (self.lazy_args.borrow()[tid].len(), self.ctx_params.borrow()[tid].len());
        let ety = self.expr(obj, &cx);
        let after = (self.lazy_args.borrow()[tid].len(), self.ctx_params.borrow()[tid].len());
        let Ok((_, crate::expr::ETy::User(t))) = ety else { return false };
        if after != before {
            return false;
        }
        let Some(last) = self.types[t].fields.iter().rev().find(|f| !f.param) else { return false };
        matches!(last.repeat, Repeat::Eos)
            || match &last.elem {
                ElemTy::Bytes(b) | ElemTy::Str(b, _) => matches!(b.source, BytesSource::Eos),
                ElemTy::User { size: Some(UserSize::Eos), .. } => true,
                _ => false,
            }
    }

    /// Whether an element reads no byte: types that only decode their
    /// parameters (and switch-ons between them).
    fn reads_nothing(&self, e: &ElemTy) -> bool {
        match e {
            ElemTy::User { id, size: None, .. } => {
                let t = &self.types[*id];
                t.fields.iter().all(|f| f.param)
                    && !t.instances.iter().any(|i| matches!(i.kind, InstKind::Parse { .. }))
            }
            ElemTy::Switch(sid) => {
                let sw = &self.switches[*sid];
                sw.size.is_none() && sw.variants.iter().all(|(_, v)| self.reads_nothing(v))
            }
            _ => false,
        }
    }

    /// Writes field `f` from a reference `base` to its value (condition,
    /// repetition, processing).
    fn write_value(&self, f: &Field, base: TokenStream, cx: &Cx) -> Result<TokenStream> {
        if f.lazy {
            // The array's bytes, as read.
            return Ok(quote!(io.write_bytes((#base).bytes());));
        }
        let repeated = !matches!(f.repeat, Repeat::None);
        // In a repetition, `_index` is the number of elements before (`_v`).
        let one = self.write_one(f, quote!(x), &Cx { in_repeat: repeated, ..*cx })?;
        let body = |y: TokenStream| match f.repeat {
            Repeat::None => quote!({ let x = #y; #one }),
            _ => quote!({
                let _all = &(#y)[..];
                for (_i, x) in _all.iter().enumerate() {
                    let _v = &_all[.._i];
                    #one
                }
            }),
        };
        Ok(if f.cond.is_some() {
            let inner = body(quote!(x));
            quote!(if let ::core::option::Option::Some(x) = #base { #inner })
        } else {
            body(base)
        })
    }

    /// One element of field `f`, from a reference `x`.
    fn write_one(&self, f: &Field, x: TokenStream, cx: &Cx) -> Result<TokenStream> {
        let name = f.ks_id.as_str();
        let Some(p) = &f.process else { return self.write_elem(&f.elem, x, name, cx) };
        // Processed: `x` holds the decoded bytes; encode them back.
        let rt = quote!(::kaitai_rt);
        let raw = match p {
            Process::Zlib => quote!(#rt::unprocess_zlib(&#x[..])?),
            Process::Xor(k) => match self.expr(k, cx)? {
                (k, crate::expr::ETy::Bytes) => quote!(#rt::process_xor_many(&#x[..], #k)),
                _ => {
                    let k = self.int_expr(k, cx)?;
                    quote!(#rt::process_xor_one(&#x[..], (#k) as u8))
                }
            },
            Process::Rol { amount, right } => {
                let n = self.int_expr(amount, cx)?;
                // The inverse rotation.
                let n = if *right { quote!((#n)) } else { quote!((-(#n))) };
                quote!(#rt::process_rotate_left(&#x[..], #n))
            }
            Process::Custom { path, .. } => bail!("custom processor `{}` has no inverse", path.join(".")),
        };
        let write = match &f.elem {
            ElemTy::User { size: Some(size), .. } => self.write_sized(quote!(_raw), size, name, cx)?,
            ElemTy::Switch(sid) => match &self.switches[*sid].size {
                Some(size) => self.write_sized(quote!(_raw), size, name, cx)?,
                None => quote!(io.write_bytes(&_raw);),
            },
            ElemTy::Bytes(spec) | ElemTy::Str(spec, _) => self.write_bytes(quote!(&_raw[..]), spec, name, cx)?,
            _ => bail!("`{name}`: unexpected processed type"),
        };
        Ok(quote!({ let _raw = #raw; #write }))
    }

    /// An element from a reference `x`.
    fn write_elem(&self, elem: &ElemTy, x: TokenStream, name: &str, cx: &Cx) -> Result<TokenStream> {
        let rt = quote!(::kaitai_rt);
        // The root, for the context values of the child (see `emit_write`).
        let r = match elem {
            ElemTy::User { id, .. } => self.tree_root_arg(cx.tid, *id),
            _ => quote!(),
        };
        Ok(match elem {
            ElemTy::Prim(p) => match &p.dyn_methods {
                Some((le, be)) => {
                    let (le, be) = (writer(le), writer(be));
                    quote!(if self._is_le { io.#le(*#x) } else { io.#be(*#x) })
                }
                None => {
                    let m = writer(&p.method);
                    quote!(io.#m(*#x);)
                }
            },
            ElemTy::Bits(n, e) => {
                let m = ident(if *e == crate::Endian::Be { "write_bits_int_be" } else { "write_bits_int_le" });
                quote!(io.#m(#n, *#x as u64);)
            }
            ElemTy::Bytes(spec) => self.write_bytes(quote!(&(#x)[..]), spec, name, cx)?,
            ElemTy::Str(spec, enc) => {
                let s = quote!(::core::convert::AsRef::<str>::as_ref(#x));
                let b = match enc {
                    Enc::Utf8 | Enc::Ascii => quote!(#s.as_bytes()),
                    Enc::Decoded(e) => {
                        let e = ident(e);
                        quote!(&#rt::encode(#s, #rt::Encoding::#e)?[..])
                    }
                    Enc::Label(l) => quote!(&#rt::encode_label(#s, #l)?[..]),
                };
                self.write_bytes(b, spec, name, cx)?
            }
            ElemTy::Enum { src, .. } => {
                let v = match &**src {
                    ElemTy::Prim(p) => {
                        let t = ident(p.rust);
                        quote!(((#x).to_i64() as #t))
                    }
                    _ => quote!(((#x).to_i64() as u64)),
                };
                let inner = self.write_elem(src, quote!(&_e), name, cx)?;
                quote!({ let _e = #v; #inner })
            }
            ElemTy::User { size, .. } => match size {
                // The same stream as this object's.
                None => quote!({ io.note_stream_here((#x)._addr()); (#x)._write_in(io, #r)?; }),
                Some(UserSize::Size(e)) if uses_io(e) => {
                    quote!({ io.note_stream_here((#x)._addr()); (#x)._write_in(io, #r)?; io.fill_unread(); })
                }
                Some(UserSize::Size(e)) => {
                    // The substream's size bounds what the type writes.
                    let n = self.int_expr(e, cx)?;
                    quote!({
                        let _n = #rt::to_usize(#n)?;
                        let mut _w = #rt::Writer::for_child(::core::option::Option::Some(_n));
                        (#x)._write_in(&mut _w, #r)?;
                        io.note_stream((#x)._addr());
                        let _at = io.write_child(&mut _w, ::core::option::Option::Some(_n), #name)?;
                        io.adopt(_w, _at);
                    })
                }
                Some(size) => {
                    let sized = self.write_sized(quote!(_b), size, name, cx)?;
                    quote!({
                        let mut _w = #rt::Writer::for_child(::core::option::Option::None);
                        (#x)._write_in(&mut _w, #r)?;
                        _w.fill_unread();
                        let _at = io.len();
                        io.note_stream((#x)._addr());
                        let (_b, _known) = _w.take_masked();
                        #sized
                        io.set_filler(_at, &_known);
                        io.adopt(_w, _at);
                    })
                }
            },
            ElemTy::Switch(sid) => {
                let sw = &self.switches[*sid];
                let n = ident(&sw.rust_name);
                let mut arms = Vec::new();
                for (v, e) in &sw.variants {
                    let v = ident(v);
                    let w = self.write_elem(e, quote!(y), name, cx)?;
                    arms.push(quote!(#n::#v(y) => { #w }));
                }
                match sw.fallback {
                    SwitchFallback::Raw => arms.push(quote!(#n::Raw(b) => io.write_bytes(b),)),
                    SwitchFallback::Unmatched => arms.push(quote!(#n::Unmatched => {})),
                    SwitchFallback::Default(_) => {}
                }
                let body = quote!(match #x { #(#arms)* });
                match &sw.size {
                    None => body,
                    // A fixed size: what the case does not write is filler.
                    Some(UserSize::Size(e)) if !uses_io(e) => {
                        let n = self.int_expr(e, cx)?;
                        quote!({
                            let _n = #rt::to_usize(#n)?;
                            let mut _w = #rt::Writer::for_child(::core::option::Option::Some(_n));
                            {
                                let io = &mut _w;
                                #body
                            }
                            let _at = io.write_child(&mut _w, ::core::option::Option::Some(_n), #name)?;
                            io.adopt(_w, _at);
                        })
                    }
                    Some(size) => {
                        let sized = self.write_sized(quote!(_b), size, name, cx)?;
                        quote!({
                            let mut _w = #rt::Writer::for_child(::core::option::Option::None);
                            {
                                let io = &mut _w;
                                #body
                            }
                            _w.fill_unread();
                            let _at = io.len();
                            let (_b, _known) = _w.take_masked();
                            #sized
                            io.set_filler(_at, &_known);
                            io.adopt(_w, _at);
                        })
                    }
                }
            }
            ElemTy::Stream => bail!("`{name}`: a stream cannot be written"),
        })
    }

    /// Writes `b` (a `Vec<u8>` local) in a sized substream.
    fn write_sized(&self, b: TokenStream, size: &UserSize, name: &str, cx: &Cx) -> Result<TokenStream> {
        Ok(match size {
            UserSize::Size(e) => {
                let n = self.int_expr(e, cx)?;
                // What the type did not read is lost: zeros.
                quote!(io.write_bytes_sized(&#b, ::kaitai_rt::to_usize(#n)?, ::core::option::Option::None, ::core::option::Option::Some(0), ::core::option::Option::None, #name)?;)
            }
            UserSize::Eos => quote!(io.write_bytes(&#b);),
            UserSize::Bytes(spec) => self.write_bytes(quote!(&#b[..]), spec, name, cx)?,
        })
    }

    /// Writes bytes `b` (a `&[u8]` expression) as `spec` reads them.
    fn write_bytes(&self, b: TokenStream, spec: &BytesSpec, name: &str, cx: &Cx) -> Result<TokenStream> {
        let none = quote!(::core::option::Option::None);
        Ok(match &spec.source {
            BytesSource::Owned => bail!("`{name}`: internal error: owned bytes are never written"),
            BytesSource::Contents(_) => quote!(io.write_bytes(#b);),
            // To the end of the substream: then the terminator, then the padding.
            BytesSource::Eos => {
                let term = match spec.terminate {
                    Some((t, false)) => {
                        let t = vec![t; spec.term_width as usize];
                        quote!(io.write_term_if_room(&[#(#t),*]);)
                    }
                    _ => quote!(),
                };
                let terminated = match spec.terminate {
                    None => quote!(false),
                    Some((_, false)) => quote!(true),
                    Some((t, true)) => {
                        let t = vec![t; spec.term_width as usize];
                        quote!((#b).ends_with(&[#(#t),*]))
                    }
                };
                let pad = spec.pad_right.or(spec.terminate.map(|_| 0));
                let pad = pad.map(|p| quote!(io.pad_to_limit(#p, #terminated);));
                quote!(io.write_bytes(#b); #term #pad)
            }
            // A size computed from the stream (`_io.size - _io.pos`): the
            // value's length gives it back.
            BytesSource::Size(e) if uses_io(e) && spec.terminate.is_none() && spec.pad_right.is_none() => {
                quote!(io.write_bytes(#b);)
            }
            BytesSource::Size(e) => {
                let n = self.int_expr(e, cx)?;
                let term = match spec.terminate {
                    Some((t, false)) => {
                        let t = vec![t; spec.term_width as usize];
                        quote!(::core::option::Option::Some(&[#(#t),*][..]))
                    }
                    _ => none.clone(),
                };
                // A terminated value is padded (with `pad-right`, or zeros).
                let pad = match (spec.pad_right, spec.terminate) {
                    (Some(p), _) => quote!(::core::option::Option::Some(#p)),
                    (None, Some(_)) => quote!(::core::option::Option::Some(0)),
                    (None, None) => none,
                };
                let include = match spec.terminate {
                    Some((t, true)) => {
                        let t = vec![t; spec.term_width as usize];
                        quote!(::core::option::Option::Some(&[#(#t),*][..]))
                    }
                    _ => quote!(::core::option::Option::None),
                };
                quote!(io.write_bytes_sized(#b, ::kaitai_rt::to_usize(#n)?, #term, #pad, #include, #name)?;)
            }
            BytesSource::Term { term, include, consume, eos_error } => {
                self.write_term(b, &[*term], *include, *consume, *eos_error)
            }
            BytesSource::TermMulti { term, include, consume, eos_error } => {
                self.write_term(b, term, *include, *consume, *eos_error)
            }
        })
    }
}

impl Compiler<'_> {
    /// Bytes read up to a terminator. The terminator is in the value
    /// (`include`), or belongs to the next field (`consume: false`); with
    /// `eos-error: false` it is only written if the substream has room.
    fn write_term(&self, b: TokenStream, term: &[u8], include: bool, consume: bool, eos_error: bool) -> TokenStream {
        let t = match (include, consume, eos_error) {
            (true, ..) => quote!(),
            (false, false, _) => {
                let if_room = !eos_error;
                quote!(io.write_term_pending(&[#(#term),*], #if_room);)
            }
            (false, true, true) => quote!(io.write_bytes(&[#(#term),*]);),
            (false, true, false) => quote!(io.write_term_if_room(&[#(#term),*]);),
        };
        quote!(io.write_bytes(#b); #t)
    }
}

/// Whether an expression reads the stream (`_io`).
fn uses_io(e: &kaitai_expr::Expr) -> bool {
    use kaitai_expr::FPart;
    match e {
        Expr::Name(n) => n == "_io",
        Expr::Unary { e, .. } | Expr::Attr { e, .. } | Expr::Cast { e, .. } => uses_io(e),
        Expr::Binary { l, r, .. } => uses_io(l) || uses_io(r),
        Expr::Ternary { cond, then, else_ } => uses_io(cond) || uses_io(then) || uses_io(else_),
        Expr::Call { e, args, .. } => uses_io(e) || args.iter().any(uses_io),
        Expr::Index { e, idx } => uses_io(e) || uses_io(idx),
        Expr::Array(items) => items.iter().any(uses_io),
        Expr::FString(parts) => parts.iter().any(|p| matches!(p, FPart::Expr(e) if uses_io(e))),
        _ => false,
    }
}

/// `read_u4le` -> `write_u4le`.
fn writer(read: &str) -> proc_macro2::Ident {
    ident(&read.replacen("read_", "write_", 1))
}
