//! `outline` finds every declaration of the gallery's specs, where it is.

use kaitai_ksy::TypeSpec;
use kaitai_lsp::{outline, SymbolKind};
use std::path::{Path, PathBuf};

fn specs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            specs(&p, out);
        } else if p.extension().is_some_and(|x| x == "ksy") {
            out.push(p);
        }
    }
}

/// `kind path::name` of the declarations of a parsed type.
fn declared(t: &TypeSpec, path: &[String], out: &mut Vec<String>) {
    let at = |name: &str| [path.join("::"), name.to_string()].join(if path.is_empty() { "" } else { "::" });
    for p in &t.params {
        out.push(format!("param {}", at(p.id.as_deref().unwrap_or(""))));
    }
    for a in &t.seq {
        if let Some(id) = &a.id {
            out.push(format!("seq {}", at(id)));
        }
    }
    for name in t.instances.keys() {
        out.push(format!("instance {}", at(name)));
    }
    for (name, sub) in &t.types {
        out.push(format!("type {}", at(name)));
        declared(sub, &[path, std::slice::from_ref(name)].concat(), out);
    }
}

#[test]
fn gallery() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/kaitai_struct_formats");
    let mut files = Vec::new();
    specs(&root, &mut files);
    if files.is_empty() {
        eprintln!("no gallery (git submodule update --init): skipped");
        return;
    }
    let mut checked = 0;
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let Ok(spec) = kaitai_ksy::parse(&text) else { continue };
        let mut want = Vec::new();
        declared(&spec, &[], &mut want);
        want.sort();
        let o = outline(&text);
        let lines: Vec<&str> = text.lines().collect();
        let mut got: Vec<String> = o
            .symbols
            .iter()
            .map(|s| {
                let mut path = s.path.join("::");
                if !path.is_empty() {
                    path.push_str("::");
                }
                // Each is on the lines it says: its name is on its first one,
                // or (`- type: …` before `id:`) further.
                let span = lines[s.line..=s.end].join("\n");
                assert!(
                    span.contains(s.name.as_str()),
                    "{}: {} not on lines {}..={}",
                    f.display(),
                    s.name,
                    s.line,
                    s.end
                );
                if s.kind == SymbolKind::Type || s.kind == SymbolKind::Instance {
                    assert!(lines[s.line][s.col..].starts_with(s.name.as_str()), "{}: {}", f.display(), s.name);
                }
                format!("{} {path}{}", s.kind.as_str(), s.name)
            })
            .collect();
        got.sort();
        assert_eq!(got, want, "{}", f.display());
        assert_eq!(o.id, spec.meta.and_then(|m| m.id), "{}", f.display());
        checked += 1;
    }
    assert!(checked > 150, "{checked}");
}
