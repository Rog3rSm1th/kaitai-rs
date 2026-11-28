//! `Options::lazy`: which arrays are read lazily.
//!
//! A `repeat-expr` array is lazy when it can be skipped without parsing it
//! and its elements parsed one by one with the same result: elements of a
//! standalone type (no parameters, no `_parent`, `_root` or `_io`, no
//! `pos`/`io` instances, no borrowed bytes or strings, in its whole subtree)
//! of static size, and no
//! expression of the spec reads the array.

use std::collections::HashSet;

use kaitai_expr::{Expr, FPart};

use crate::{BytesSource, Compiler, ElemTy, Field, InstKind, Process, Repeat, TypeEndian, UserSize, Valid};

impl Compiler<'_> {
    pub(crate) fn mark_lazy(&mut self) {
        let mut names = HashSet::new();
        for t in 0..self.types.len() {
            self.type_names(t, &mut names);
        }
        let mut lazy = Vec::new();
        for (t, ti) in self.types.iter().enumerate() {
            for (i, f) in ti.fields.iter().enumerate() {
                let ElemTy::User { id, size: None, args, boxed: false } = &f.elem else { continue };
                let eligible = matches!(f.repeat, Repeat::Expr(_))
                    && !f.param
                    && f.cond.is_none()
                    && f.process.is_none()
                    && f.valid.is_empty()
                    && f.parent.is_none()
                    && args.is_empty()
                    && !names.contains(&f.ks_id)
                    && self.standalone(*id)
                    && self.type_bits(*id, "", 0).is_ok_and(|b| b > 0 && b % 8 == 0);
                if eligible {
                    lazy.push((t, i));
                }
            }
        }
        // A lazy array's elements must not hold one (it would give them a
        // lifetime): keep the outer ones.
        let inside: HashSet<usize> = lazy
            .iter()
            .flat_map(|&(t, i)| match &self.types[t].fields[i].elem {
                ElemTy::User { id, .. } => self.subtree(*id),
                _ => Vec::new(),
            })
            .collect();
        for (t, i) in lazy {
            if !inside.contains(&t) {
                self.types[t].fields[i].lazy = true;
            }
        }
    }

    /// Types reachable from `id` through its fields, `id` included.
    fn subtree(&self, id: usize) -> Vec<usize> {
        let mut seen = HashSet::new();
        let mut todo = vec![id];
        while let Some(t) = todo.pop() {
            if seen.insert(t) {
                for f in &self.types[t].fields {
                    self.elem_types(&f.elem, &mut todo);
                }
            }
        }
        seen.into_iter().collect()
    }

    /// The type and every type it contains can be read on their own, at any
    /// offset, with the same result.
    fn standalone(&self, id: usize) -> bool {
        let mut seen = HashSet::new();
        let mut todo = vec![id];
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            let ti = &self.types[t];
            let mut names = HashSet::new();
            self.type_names(t, &mut names);
            // Elements own their data (no `'a`): see `kaitai_rt::LazyArray`.
            let borrows = ti
                .fields
                .iter()
                .any(|f| f.process.is_none() && matches!(f.elem, ElemTy::Bytes(_) | ElemTy::Str(..) | ElemTy::Stream));
            if borrows
                || ti.fields.iter().any(|f| f.param)
                || matches!(ti.endian, TypeEndian::Inherited)
                || ["_parent", "_root", "_io"].iter().any(|n| names.contains(*n))
                || ti.instances.iter().any(|i| matches!(i.kind, InstKind::Parse { .. }))
            {
                return false;
            }
            for f in &ti.fields {
                self.elem_types(&f.elem, &mut todo);
            }
        }
        true
    }

    fn elem_types(&self, e: &ElemTy, out: &mut Vec<usize>) {
        match e {
            ElemTy::User { id, .. } => out.push(*id),
            ElemTy::Enum { src, .. } => self.elem_types(src, out),
            ElemTy::Switch(sid) => self.switches[*sid].variants.iter().for_each(|(_, v)| self.elem_types(v, out)),
            _ => {}
        }
    }

    /// Names used by the expressions of a type (fields, instances, endianness).
    fn type_names(&self, t: usize, out: &mut HashSet<String>) {
        let ti = &self.types[t];
        if let TypeEndian::Computed { on, cases } = &ti.endian {
            names(on, out);
            cases.iter().for_each(|(k, _)| names(k, out));
        }
        for f in &ti.fields {
            self.field_names(f, out);
        }
        for inst in &ti.instances {
            match &inst.kind {
                InstKind::Value { expr, cond, .. } => {
                    names(expr, out);
                    cond.iter().for_each(|c| names(c, out));
                }
                InstKind::Parse { field, pos, io } => {
                    self.field_names(field, out);
                    pos.iter().chain(io.iter()).for_each(|e| names(e, out));
                }
            }
        }
    }

    /// Value instances of `tid` reading the stream (`_io`), with the index
    /// of the first `seq` field whose expressions use them.
    pub(crate) fn io_value_uses(&self, tid: usize) -> Vec<(usize, String)> {
        let ti = &self.types[tid];
        let mut out = Vec::new();
        for inst in &ti.instances {
            let InstKind::Value { expr, cond: None, enum_id: None } = &inst.kind else { continue };
            let mut n = HashSet::new();
            names(expr, &mut n);
            if !n.contains("_io") {
                continue;
            }
            let first = ti.fields.iter().position(|f| {
                let mut n = HashSet::new();
                self.field_names(f, &mut n);
                !f.param && n.contains(&inst.ks_id)
            });
            if let Some(i) = first {
                out.push((i, inst.ks_id.clone()));
            }
        }
        out
    }

    fn field_names(&self, f: &Field, out: &mut HashSet<String>) {
        let mut exprs: Vec<&Expr> = Vec::new();
        exprs.extend(f.cond.iter());
        exprs.extend(f.parent.iter());
        match &f.repeat {
            Repeat::Expr(e) | Repeat::Until(e) => exprs.push(e),
            Repeat::None | Repeat::Eos => {}
        }
        for v in &f.valid {
            if let Valid::Expr(e) = v {
                exprs.push(e);
            }
        }
        match &f.process {
            Some(Process::Xor(k)) => exprs.push(k),
            Some(Process::Rol { amount, .. }) => exprs.push(amount),
            Some(Process::Custom { args, .. }) => exprs.extend(args.iter()),
            _ => {}
        }
        self.elem_exprs(&f.elem, &mut exprs);
        exprs.into_iter().for_each(|e| names(e, out));
    }

    fn elem_exprs<'e>(&'e self, e: &'e ElemTy, out: &mut Vec<&'e Expr>) {
        let size = |s: &'e UserSize, out: &mut Vec<&'e Expr>| match s {
            UserSize::Size(e) => out.push(e),
            UserSize::Bytes(b) => {
                if let BytesSource::Size(e) = &b.source {
                    out.push(e);
                }
            }
            UserSize::Eos => {}
        };
        match e {
            ElemTy::Bytes(b) | ElemTy::Str(b, _) => {
                if let BytesSource::Size(e) = &b.source {
                    out.push(e);
                }
            }
            ElemTy::User { size: s, args, .. } => {
                out.extend(args.iter());
                if let Some(s) = s {
                    size(s, out);
                }
            }
            ElemTy::Enum { src, .. } => self.elem_exprs(src, out),
            ElemTy::Switch(sid) => {
                let sw = &self.switches[*sid];
                out.push(&sw.on);
                out.extend(sw.arms.iter().map(|(k, _)| k));
                if let Some(s) = &sw.size {
                    size(s, out);
                }
                sw.variants.iter().for_each(|(_, v)| self.elem_exprs(v, out));
            }
            ElemTy::Prim(_) | ElemTy::Bits(..) | ElemTy::Stream => {}
        }
    }
}

/// Identifiers and member names in an expression.
fn names(e: &Expr, out: &mut HashSet<String>) {
    let mut sub = |x: &Expr| names(x, out);
    match e {
        Expr::Name(n) => {
            out.insert(n.clone());
        }
        Expr::Attr { e, name } => {
            out.insert(name.clone());
            names(e, out);
        }
        Expr::Call { e, name, args } => {
            out.insert(name.clone());
            names(e, out);
            args.iter().for_each(|a| names(a, out));
        }
        Expr::Unary { e, .. } | Expr::Cast { e, .. } => sub(e),
        Expr::Binary { l, r, .. } => {
            sub(l);
            sub(r);
        }
        Expr::Ternary { cond, then, else_ } => {
            sub(cond);
            sub(then);
            sub(else_);
        }
        Expr::Index { e, idx } => {
            sub(e);
            sub(idx);
        }
        Expr::Array(items) => items.iter().for_each(sub),
        Expr::FString(parts) => parts.iter().for_each(|p| {
            if let FPart::Expr(e) = p {
                names(e, out);
            }
        }),
        Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Str(_) | Expr::EnumRef { .. } | Expr::SizeOf { .. } => {}
    }
}
