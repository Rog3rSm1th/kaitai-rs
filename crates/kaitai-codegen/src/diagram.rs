//! Diagrams of a spec: its types, their fields and how they nest, as
//! Mermaid (rendered by GitHub, GitLab, many Markdown tools) or Graphviz DOT.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::{BytesSource, BytesSpec, Compiler, ElemTy, Enc, Field, InstKind, Options, Repeat, UserSize};

/// Output format of [`diagram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagramFormat {
    /// A Mermaid class diagram.
    Mermaid,
    /// A Graphviz digraph (`dot -Tsvg`).
    Dot,
}

/// The diagram of the `.ksy` source `src` (`path`: where it is, for
/// relative imports).
pub fn diagram(src: &str, path: Option<&Path>, opts: &Options, format: DiagramFormat) -> crate::Result<String> {
    let what = path.map(|p| format!("{}: ", p.display())).unwrap_or_default();
    let spec = kaitai_ksy::parse(src).map_err(|e| crate::Error(format!("{what}invalid YAML: {e}")))?;
    let loaded = crate::load_imports(spec, path, opts)?;
    let mut c = Compiler::new(&loaded)?;
    c.resolve_fields()?;
    let _ = c.resolve_struct_params();
    let model = Model::of(&c);
    Ok(match format {
        DiagramFormat::Mermaid => model.mermaid(),
        DiagramFormat::Dot => model.dot(),
    })
}

/// A type of the diagram.
struct Node {
    id: String,
    title: String,
    /// (name, type)
    members: Vec<(String, String)>,
}

/// What a diagram shows, independent of its syntax.
struct Model {
    types: Vec<Node>,
    /// (from, to, label, kind)
    edges: BTreeSet<(String, String, String, Edge)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Edge {
    /// A field of that type: (multiplicity).
    Contains(&'static str),
    /// A possible type of a switch-on, or a type read by an instance.
    Uses,
}

impl Model {
    fn of(c: &Compiler) -> Model {
        let mut types = Vec::new();
        let mut edges = BTreeSet::new();
        let node = |id: usize| c.types[id].rust_name.clone();
        for (tid, t) in c.types.iter().enumerate() {
            let mut members = Vec::new();
            let mut link = |f: &Field, label: &str, instance: bool| {
                let multiplicity = match (&f.repeat, f.cond.is_some()) {
                    (Repeat::None, false) => "1",
                    (Repeat::None, true) => "0..1",
                    _ => "0..*",
                };
                let mut targets = Vec::new();
                match &f.elem {
                    ElemTy::User { id, .. } => targets.push((*id, instance)),
                    ElemTy::Switch(sid) => {
                        for (_, e) in &c.switches[*sid].variants {
                            if let ElemTy::User { id, .. } = e {
                                targets.push((*id, true));
                            }
                        }
                    }
                    _ => {}
                }
                for (id, uses) in targets {
                    let kind = if uses { Edge::Uses } else { Edge::Contains(multiplicity) };
                    edges.insert((node(tid), node(id), label.to_string(), kind));
                }
            };
            for f in &t.fields {
                let ty = describe(c, f);
                members.push((if f.param { format!("{} (param)", f.ks_id) } else { f.ks_id.clone() }, ty));
                link(f, &f.ks_id, false);
            }
            for inst in &t.instances {
                let ty = match &inst.kind {
                    InstKind::Value { expr, .. } => format!("= {expr}"),
                    InstKind::Parse { field, pos, .. } => {
                        link(field, &inst.ks_id, true);
                        match pos {
                            Some(p) => format!("{} at {p}", describe(c, field)),
                            None => describe(c, field),
                        }
                    }
                };
                members.push((format!("{}()", inst.ks_id), ty));
            }
            types.push(Node { id: node(tid), title: c.label(tid), members });
        }
        Model { types, edges }
    }

    fn mermaid(&self) -> String {
        // Mermaid's class syntax has no escapes for braces and quotes.
        let clean = |s: &str| s.replace('{', "(").replace('}', ")").replace('"', "'").replace('~', "-");
        let mut out = String::from("classDiagram\n");
        for Node { id, title, members } in &self.types {
            // The Kaitai name as a comment: labels with members are not
            // portable across Mermaid versions.
            let _ = writeln!(out, "  %% {}", clean(title));
            let _ = writeln!(out, "  class {id} {{");
            for (name, ty) in members {
                let _ = writeln!(out, "    {} : {}", clean(name), clean(ty));
            }
            out.push_str("  }\n");
        }
        for (from, to, label, kind) in &self.edges {
            let _ = match kind {
                Edge::Contains("1") => writeln!(out, "  {from} *-- {to} : {}", clean(label)),
                Edge::Contains(m) => writeln!(out, "  {from} *-- \"{m}\" {to} : {}", clean(label)),
                Edge::Uses => writeln!(out, "  {from} ..> {to} : {}", clean(label)),
            };
        }
        out
    }

    fn dot(&self) -> String {
        let html = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let mut out = String::from(
            "digraph ksy {\n  rankdir=LR;\n  node [shape=plaintext, fontname=\"Helvetica\", fontsize=11];\n  edge [fontname=\"Helvetica\", fontsize=10];\n",
        );
        for Node { id, title, members } in &self.types {
            let _ = write!(
                out,
                "  {id} [label=<<table border=\"0\" cellborder=\"1\" cellspacing=\"0\" cellpadding=\"4\"><tr><td colspan=\"2\" bgcolor=\"#dbe7fb\"><b>{}</b></td></tr>",
                html(title)
            );
            for (name, ty) in members {
                let _ =
                    write!(out, "<tr><td align=\"left\">{}</td><td align=\"left\">{}</td></tr>", html(name), html(ty));
            }
            out.push_str("</table>>];\n");
        }
        for (from, to, label, kind) in &self.edges {
            let style = match kind {
                Edge::Contains(m) if *m != "1" => format!(", headlabel=\"{m}\""),
                Edge::Contains(_) => String::new(),
                Edge::Uses => ", style=dashed".to_string(),
            };
            let _ = writeln!(out, "  {from} -> {to} [label=\"{}\"{style}];", html(label));
        }
        out.push_str("}\n");
        out
    }
}

/// The type of a field, as written in a spec (`u4be`, `bytes[len]`…).
fn describe(c: &Compiler, f: &Field) -> String {
    let mut d = elem(c, &f.elem);
    if let Some(p) = &f.process {
        d = format!("{d} (processed: {})", process(p));
    }
    d = match &f.repeat {
        Repeat::None => d,
        Repeat::Expr(e) => format!("{d} × {e}"),
        Repeat::Eos => format!("{d} × until eos"),
        Repeat::Until(e) => format!("{d} × until {e}"),
    };
    match &f.cond {
        Some(c) => format!("{d} if {c}"),
        None => d,
    }
}

fn process(p: &crate::Process) -> String {
    match p {
        crate::Process::Zlib => "zlib".into(),
        crate::Process::Xor(k) => format!("xor({k})"),
        crate::Process::Rol { amount, right } => format!("{}({amount})", if *right { "ror" } else { "rol" }),
        crate::Process::Custom { path, .. } => path.join("."),
    }
}

fn elem(c: &Compiler, e: &ElemTy) -> String {
    match e {
        ElemTy::Prim(p) => match &p.dyn_methods {
            Some((le, _)) => {
                format!("{} (endianness from the data)", le.trim_start_matches("read_").trim_end_matches("le"))
            }
            None if p.method.is_empty() => p.rust.to_string(),
            None => p.method.trim_start_matches("read_").to_string(),
        },
        ElemTy::Bits(1, _) => "b1 (bool)".into(),
        ElemTy::Bits(n, _) => format!("b{n}"),
        ElemTy::Bytes(spec) => bytes("bytes", spec),
        ElemTy::Str(spec, enc) => {
            let enc = match enc {
                Enc::Utf8 => "UTF-8",
                Enc::Ascii => "ASCII",
                Enc::Decoded(e) | Enc::Label(e) => e,
            };
            bytes(&format!("str ({enc})"), spec)
        }
        ElemTy::Enum { src, id } => {
            let name = c.enums[*id].doc_path.rsplit("::").next().unwrap_or(&c.enums[*id].doc_path).to_string();
            format!("{} enum {name}", elem(c, src))
        }
        ElemTy::User { id, size, .. } => {
            let name = c.types[*id].path.last().unwrap_or(&c.types[*id].ns).clone();
            match size {
                Some(UserSize::Size(e)) => format!("{name}[{e}]"),
                Some(UserSize::Eos) => format!("{name}[…eos]"),
                Some(UserSize::Bytes(spec)) => bytes(&name, spec),
                None => name,
            }
        }
        ElemTy::Switch(sid) => format!("switch on {}", c.switches[*sid].on),
        ElemTy::Stream => "io".into(),
    }
}

fn bytes(what: &str, spec: &BytesSpec) -> String {
    match &spec.source {
        BytesSource::Owned => what.to_string(),
        BytesSource::Contents(v) => {
            let hex: Vec<String> = v.iter().map(|b| format!("{b:02x}")).collect();
            format!("contents {}", hex.join(" "))
        }
        BytesSource::Size(e) => format!("{what}[{e}]"),
        BytesSource::Eos => format!("{what}[…eos]"),
        BytesSource::Term { term, .. } => format!("{what} until 0x{term:02x}"),
        BytesSource::TermMulti { term, .. } => {
            let hex: Vec<String> = term.iter().map(|b| format!("{b:02x}")).collect();
            format!("{what} until {}", hex.join(" "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{diagram, DiagramFormat};

    const SPEC: &str = "meta: {id: t, endian: le}\nseq:\n  - {id: magic, contents: [0x4b, 0x54]}\n  - {id: n, type: u2}\n  - {id: items, type: item, repeat: expr, repeat-expr: n}\n  - {id: tail, type: item, if: n > 1}\ninstances:\n  half: {value: n / 2}\ntypes:\n  item:\n    seq:\n      - {id: name, type: strz, encoding: UTF-8}\n";

    #[test]
    fn mermaid() {
        let d = diagram(SPEC, None, &Default::default(), DiagramFormat::Mermaid).unwrap();
        for part in [
            "classDiagram",
            "%% t\n  class T {",
            "magic : contents 4b 54",
            "items : item × n",
            "tail : item if n > 1",
            "half() : = n / 2",
            "name : str (UTF-8) until 0x00",
            "T *-- \"0..*\" Item : items",
            "T *-- \"0..1\" Item : tail",
        ] {
            assert!(d.contains(part), "{part:?} not in\n{d}");
        }
    }

    #[test]
    fn dot() {
        let d = diagram(SPEC, None, &Default::default(), DiagramFormat::Dot).unwrap();
        assert!(
            d.starts_with("digraph ksy {") && d.contains("T -> Item [label=\"items\", headlabel=\"0..*\"];"),
            "{d}"
        );
        assert!(d.contains("<td align=\"left\">u2le</td>"));
    }
}
