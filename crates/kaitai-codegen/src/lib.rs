//! Compilateur `.ksy` → Rust.
//!
//! ```ignore
//! let out = kaitai_codegen::compile_str(include_str!("png.ksy"))?;
//! std::fs::write("png.rs", out.code)?;
//! ```
//!
//! Le code généré dépend du crate `kaitai-rt`.

pub mod build;
mod emit;
mod expr;
mod names;

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use kaitai_expr::Expr;
use kaitai_ksy::{Attr, TypeSpec, Value};

/// Résultat d'une compilation.
#[derive(Debug, Clone)]
pub struct Output {
    /// Code Rust formaté.
    pub code: String,
    /// Avertissements (fonctionnalités ignorées…).
    pub warnings: Vec<String>,
    /// Fichiers importés (pour `cargo:rerun-if-changed`).
    pub dependencies: Vec<PathBuf>,
}

/// Options de compilation.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Dossiers où chercher les imports absolus (`/common/dos_datetime`),
    /// comme l'option `-I` du compilateur officiel. Les imports relatifs sont
    /// cherchés à côté du fichier qui importe, puis dans ces dossiers.
    pub import_paths: Vec<PathBuf>,
}

/// Erreur de compilation.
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

/// Compile le contenu d'un fichier `.ksy`. Les imports relatifs ne sont
/// cherchés que dans `opts.import_paths`.
pub fn compile_str(src: &str) -> Result<Output> {
    compile_str_with(src, &Options::default())
}

/// Comme [`compile_str`], avec des options.
pub fn compile_str_with(src: &str, opts: &Options) -> Result<Output> {
    let spec = kaitai_ksy::parse(src).map_err(|e| Error(format!("YAML invalide : {e}")))?;
    let loaded = load_imports(spec, None, opts)?;
    Compiler::new(&loaded)?.run()
}

/// Compile un fichier `.ksy`.
pub fn compile_file(path: impl AsRef<Path>) -> Result<Output> {
    compile_file_with(path, &Options::default())
}

/// Comme [`compile_file`], avec des options.
pub fn compile_file_with(path: impl AsRef<Path>, opts: &Options) -> Result<Output> {
    let path = path.as_ref();
    let spec = read_spec(path)?;
    let loaded = load_imports(spec, Some(path), opts)?;
    Compiler::new(&loaded)?.run()
}

fn read_spec(path: &Path) -> Result<TypeSpec> {
    let src = std::fs::read_to_string(path)
        .map_err(|e| Error(format!("lecture de {} impossible : {e}", path.display())))?;
    kaitai_ksy::parse(&src).map_err(|e| Error(format!("{} : YAML invalide : {e}", path.display())))
}

/// Un fichier `.ksy` chargé : la racine (indice 0) puis ses imports.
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
    match candidates.iter().find(|c| c.is_file()) {
        Some(c) => Ok(c.clone()),
        None => {
            let tried: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
            if tried.is_empty() {
                bail!("import `{imp}` introuvable : aucun dossier d'import configuré (Options::import_paths)");
            }
            bail!("import `{imp}` introuvable (cherché : {})", tried.join(", "))
        }
    }
}

/// Charge récursivement les imports (chaque fichier une seule fois).
fn load_imports(root: TypeSpec, root_path: Option<&Path>, opts: &Options) -> Result<Vec<Loaded>> {
    let mut seen = HashSet::new();
    if let Some(p) = root_path {
        seen.insert(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    }
    let mut out = vec![Loaded { spec: root, path: root_path.map(Path::to_path_buf) }];
    let mut queue = VecDeque::from([0usize]);
    while let Some(i) = queue.pop_front() {
        let imports = out[i].spec.meta.as_ref().map(|m| m.imports.clone()).unwrap_or_default();
        let dir = out[i].path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        for imp in imports {
            let path = resolve_import(&imp, dir.as_deref(), opts)?;
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            if !seen.insert(canon) {
                continue;
            }
            let spec = read_spec(&path)?;
            out.push(Loaded { spec, path: Some(path) });
            queue.push_back(out.len() - 1);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Modèle résolu
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endian {
    Le,
    Be,
}

/// Entier ou flottant lu directement par une méthode du `Reader`.
#[derive(Debug, Clone)]
struct Prim {
    /// Type Rust (`u16`, `f32`…).
    rust: &'static str,
    /// Méthode du `Reader` (`read_u2le`…).
    method: String,
    float: bool,
}

#[derive(Debug, Clone)]
enum BytesSource {
    Contents(Vec<u8>),
    Size(Expr),
    Eos,
    Term { term: u8, include: bool, consume: bool, eos_error: bool },
}

#[derive(Debug, Clone)]
struct BytesSpec {
    source: BytesSource,
    pad_right: Option<u8>,
    /// Terminateur appliqué après une lecture de taille fixe.
    terminate: Option<(u8, bool)>,
}

#[derive(Debug, Clone)]
enum UserSize {
    Size(Expr),
    Eos,
}

#[derive(Debug, Clone)]
enum ElemTy {
    Prim(Prim),
    Bits(u32),
    Bytes(BytesSpec),
    Str(BytesSpec),
    User { id: usize, size: Option<UserSize> },
    Enum { src: Box<ElemTy>, id: usize },
    /// `type: { switch-on: …, cases: … }`, indice dans `Compiler::switches`.
    Switch(usize),
}

/// Ce que produit un `switch-on` quand aucun cas ne correspond.
#[derive(Debug, Clone, Copy)]
enum SwitchFallback {
    /// Le cas `_` (indice de variante).
    Default(usize),
    /// Pas de `_` mais une taille connue : octets bruts.
    Raw,
    /// Pas de `_` ni de taille : rien n'est lu.
    Unmatched,
}

struct SwitchInfo {
    rust_name: String,
    label: String,
    on: Expr,
    /// (clé, indice de variante)
    arms: Vec<(Expr, usize)>,
    /// (nom de variante, type lu)
    variants: Vec<(String, ElemTy)>,
    fallback: SwitchFallback,
    size: Option<UserSize>,
    needs_lt: bool,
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
    /// `value:` : expression pure, éventuellement convertie en enum.
    Value { expr: Expr, enum_id: Option<usize> },
    /// `pos:` : champ lu à une position absolue du flux du type.
    Parse { field: Box<Field>, pos: Expr },
}

#[derive(Debug, Clone)]
struct Instance {
    ks_id: String,
    doc: Option<String>,
    kind: InstKind,
}

#[derive(Debug, Clone)]
struct Field {
    ks_id: String,
    doc: Option<String>,
    elem: ElemTy,
    repeat: Repeat,
    cond: Option<Expr>,
}

struct TypeInfo<'s> {
    spec: &'s TypeSpec,
    /// `meta/id` du fichier qui définit ce type.
    ns: String,
    /// Chemin depuis la racine (vide pour la racine).
    path: Vec<String>,
    rust_name: String,
    parent: Option<usize>,
    endian: Option<Endian>,
    encoding: Option<String>,
    children: IndexMap<String, usize>,
    enums: IndexMap<String, usize>,
    fields: Vec<Field>,
    instances: Vec<Instance>,
    needs_lt: bool,
}

impl TypeInfo<'_> {
    /// Le type conserve son flux (`_io`) pour évaluer ses instances.
    fn has_io(&self) -> bool {
        !self.instances.is_empty()
    }
}

struct EnumInfo {
    rust_name: String,
    doc_path: String,
    /// (valeur, nom de variante, doc)
    variants: Vec<(i64, String, Option<String>)>,
}

struct Compiler<'s> {
    root_id: String,
    /// Types racines de chaque fichier (`meta/id` → type), imports compris.
    roots: IndexMap<String, usize>,
    dependencies: Vec<PathBuf>,
    title: Option<String>,
    types: Vec<TypeInfo<'s>>,
    enums: Vec<EnumInfo>,
    switches: Vec<SwitchInfo>,
    used_names: HashSet<String>,
    warnings: Vec<String>,
}

/// Valeur YAML scalaire → texte d'expression.
fn value_expr(v: &Value, what: &str) -> Result<kaitai_ksy::Expr> {
    Ok(kaitai_ksy::Expr(match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => bail!("{what} : expression attendue, trouvé {other:?}"),
    }))
}

fn parse_expr(src: &kaitai_ksy::Expr, what: &str) -> Result<Expr> {
    kaitai_expr::parse(&src.0).map_err(|e| Error(format!("{what} : expression `{}` : {e}", src.0)))
}

fn value_to_byte(v: &Value, what: &str) -> Result<u8> {
    match v.as_i64() {
        Some(n) if (0..=255).contains(&n) => Ok(n as u8),
        _ => bail!("{what} : octet attendu, trouvé {v:?}"),
    }
}

fn int_to_u8(v: i64, what: &str) -> Result<u8> {
    u8::try_from(v).map_err(|_| Error(format!("{what} : {v} n'est pas un octet")))
}

/// Nom de variante Rust d'une valeur d'enum (`Unknown` est réservé).
fn variant_name(vid: &str) -> String {
    match names::camel(vid) {
        v if v == "Unknown" => "UnknownValue".into(),
        v => v,
    }
}

fn parse_endian(v: &Value) -> Result<Endian> {
    match v.as_str() {
        Some("le") => Ok(Endian::Le),
        Some("be") => Ok(Endian::Be),
        _ => bail!("meta/endian : seules les valeurs `le` et `be` sont supportées (pas d'endianness calculée)"),
    }
}

fn check_encoding(enc: &str, what: &str) -> Result<()> {
    match enc.to_ascii_uppercase().replace('_', "-").as_str() {
        "UTF-8" | "UTF8" | "ASCII" | "US-ASCII" => Ok(()),
        _ => bail!("{what} : encodage `{enc}` non supporté (seuls UTF-8 et ASCII le sont pour l'instant)"),
    }
}

/// `u4le`, `s2`, `f8be`, `b3`… → `ElemTy`, ou `None` si ce n'est pas une primitive.
fn parse_prim(s: &str, endian: Option<Endian>, what: &str) -> Result<Option<ElemTy>> {
    if let Some(rest) = s.strip_prefix('b') {
        let (digits, suffix) = match rest.len().checked_sub(2) {
            Some(k) if rest.ends_with("le") || rest.ends_with("be") => (&rest[..k], Some(&rest[k..])),
            _ => (rest, None),
        };
        if let Ok(n) = digits.parse::<u32>() {
            if suffix == Some("le") {
                bail!("{what} : les champs de bits little-endian (`{s}`) ne sont pas encore supportés");
            }
            if !(1..=64).contains(&n) {
                bail!("{what} : largeur de bits invalide `{s}`");
            }
            return Ok(Some(ElemTy::Bits(n)));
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
    let method = if width == 1 {
        if suffix.is_some() {
            bail!("{what} : `{s}` : pas d'endianness pour un type d'un octet");
        }
        format!("read_{base}")
    } else {
        let e = match suffix {
            Some(e) => e,
            None => match endian {
                Some(Endian::Le) => "le",
                Some(Endian::Be) => "be",
                None => bail!("{what} : `{s}` sans endianness et `meta/endian` absent"),
            },
        };
        format!("read_{base}{e}")
    };
    Ok(Some(ElemTy::Prim(Prim { rust, method, float })))
}

impl<'s> Compiler<'s> {
    fn new(loaded: &'s [Loaded]) -> Result<Self> {
        let file_id = |l: &Loaded| -> Result<String> {
            let origin = l.path.as_ref().map(|p| format!("{} : ", p.display())).unwrap_or_default();
            match l.spec.meta.as_ref().and_then(|m| m.id.clone()) {
                Some(id) if names::is_valid_id(&id) => Ok(id),
                Some(id) => bail!("{origin}meta/id : identifiant invalide `{id}`"),
                None => bail!("{origin}meta/id est obligatoire"),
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
            used_names: HashSet::new(),
            warnings: Vec::new(),
        };
        c.collect(root, Vec::new(), None, &root_id, false)?;
        for l in &loaded[1..] {
            let id = file_id(l)?;
            if c.roots.contains_key(&id) {
                bail!("{} : `meta/id: {id}` déjà défini par un autre fichier", l.path.as_ref().map_or(String::new(), |p| p.display().to_string()));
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

    fn reserve_name(&mut self, name: &str, what: &str) -> Result<()> {
        if !self.used_names.insert(name.to_string()) {
            bail!("{what} : le nom Rust `{name}` est déjà utilisé");
        }
        Ok(())
    }

    // Phase 1 : types et enums.
    fn collect(
        &mut self,
        spec: &'s TypeSpec,
        path: Vec<String>,
        parent: Option<usize>,
        ns: &str,
        imported: bool,
    ) -> Result<usize> {
        let id = self.types.len();
        // Les types importés sont préfixés par l'id de leur fichier.
        let name_path: Vec<String> =
            if imported { std::iter::once(ns.to_string()).chain(path.iter().cloned()).collect() } else { path.clone() };
        let rust_name = if path.is_empty() { names::camel(ns) } else { names::camel(&name_path.join("_")) };
        let label = if path.is_empty() { ns.to_string() } else { format!("{ns}::{}", path.join("::")) };
        self.reserve_name(&rust_name, &label)?;
        if parent.is_none() {
            self.roots.insert(ns.to_string(), id);
        }

        let meta = spec.meta.as_ref();
        if let Some(m) = meta {
            if m.bit_endian.as_deref() == Some("le") {
                bail!("{label} : `meta/bit-endian: le` n'est pas encore supporté");
            }
        }
        let endian = match meta.and_then(|m| m.endian.as_ref()) {
            Some(v) => Some(parse_endian(v)?),
            None => parent.and_then(|p| self.types[p].endian),
        };
        let encoding = meta
            .and_then(|m| m.encoding.clone())
            .or_else(|| parent.and_then(|p| self.types[p].encoding.clone()));

        if !spec.params.is_empty() {
            bail!("{label} : `params` n'est pas encore supporté");
        }
        for k in spec.extra.keys() {
            if !(k.starts_with('-') || k == "doc-ref" || k == "to-string") {
                bail!("{label} : clé `{k}` inconnue ou non supportée");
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
            children: IndexMap::new(),
            enums: IndexMap::new(),
            fields: Vec::new(),
            instances: Vec::new(),
            needs_lt: false,
        });

        for (ename, values) in &spec.enums {
            if !names::is_valid_id(ename) {
                bail!("{label} : nom d'enum invalide `{ename}`");
            }
            let eid = self.collect_enum(&name_path, &label, ename, values)?;
            self.types[id].enums.insert(ename.clone(), eid);
        }
        for (cname, cspec) in &spec.types {
            if !names::is_valid_id(cname) {
                bail!("{label} : nom de type invalide `{cname}`");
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
        let rust_name = names::camel(&full.join("_"));
        let what = format!("{label} : enum `{name}`");
        self.reserve_name(&rust_name, &what)?;
        let mut variants = Vec::new();
        let mut seen = HashSet::new();
        for (k, v) in values {
            let val = match k {
                Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                    (Some(i), _) => i,
                    (None, Some(u)) => u as i64,
                    _ => bail!("{what} : clé non entière {k:?}"),
                },
                _ => bail!("{what} : clé non entière {k:?}"),
            };
            let (vid, doc) = match v {
                Value::String(s) => (s.clone(), None),
                Value::Mapping(m) => {
                    let id = m.get("id").and_then(Value::as_str);
                    let doc = m.get("doc").and_then(Value::as_str).map(str::to_string);
                    match id {
                        Some(id) => (id.to_string(), doc),
                        None => bail!("{what} : `id` manquant pour la valeur {val}"),
                    }
                }
                _ => bail!("{what} : valeur invalide pour {val}"),
            };
            if !names::is_valid_id(&vid) {
                bail!("{what} : identifiant invalide `{vid}`");
            }
            let variant = variant_name(&vid);
            if !seen.insert(variant.clone()) {
                bail!("{what} : variante `{vid}` en double");
            }
            variants.push((val, variant, doc));
        }
        self.enums.push(EnumInfo { rust_name, doc_path: full.join("::"), variants });
        Ok(self.enums.len() - 1)
    }

    /// Cherche le premier segment de `segs` dans la portée de `tid` et ses parents,
    /// puis descend dans les types imbriqués. Renvoie l'id du type atteint.
    fn resolve_scope(&self, tid: usize, segs: &[&str], what: &str) -> Result<usize> {
        let (first, rest) = segs.split_first().expect("au moins un segment");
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
                    None => bail!("{what} : type `{first}` introuvable"),
                },
            }
        };
        for seg in rest {
            found = match self.types[found].children.get(*seg) {
                Some(&c) => c,
                None => bail!("{what} : type `{seg}` introuvable dans `{}`", self.label(found)),
            };
        }
        Ok(found)
    }

    fn resolve_type(&self, tid: usize, name: &str, what: &str) -> Result<usize> {
        let segs: Vec<&str> = name.split("::").collect();
        self.resolve_scope(tid, &segs, what)
    }

    fn resolve_enum(&self, tid: usize, segs: &[&str], what: &str) -> Result<usize> {
        let (last, scope) = segs.split_last().expect("au moins un segment");
        if scope.is_empty() {
            let mut t = tid;
            loop {
                if let Some(&e) = self.types[t].enums.get(*last) {
                    return Ok(e);
                }
                match self.types[t].parent {
                    Some(p) => t = p,
                    None => bail!("{what} : enum `{last}` introuvable"),
                }
            }
        }
        let owner = self.resolve_scope(tid, scope, what)?;
        match self.types[owner].enums.get(*last) {
            Some(&e) => Ok(e),
            None => bail!("{what} : enum `{last}` introuvable dans `{}`", self.label(owner)),
        }
    }

    // Phase 2 : champs.
    fn resolve_fields(&mut self) -> Result<()> {
        for tid in 0..self.types.len() {
            let spec = self.types[tid].spec;
            let mut seen = HashSet::new();
            let mut fields = Vec::new();
            for (i, attr) in spec.seq.iter().enumerate() {
                let ks_id = attr.id.clone().unwrap_or_else(|| format!("unnamed{i}"));
                let what = format!("{} : seq[{i}] `{ks_id}`", self.label(tid));
                if attr.pos.is_some() || attr.io.is_some() || attr.value.is_some() {
                    bail!("{what} : `pos`, `io` et `value` sont réservés aux instances");
                }
                let f = self.resolve_field(tid, ks_id, attr, &what)?;
                if !seen.insert(f.ks_id.clone()) {
                    bail!("{} : champ `{}` en double", self.label(tid), f.ks_id);
                }
                fields.push(f);
            }
            let mut instances = Vec::new();
            for (name, attr) in &spec.instances {
                let what = format!("{} : instance `{name}`", self.label(tid));
                if !seen.insert(name.clone()) {
                    bail!("{what} : nom déjà utilisé par un champ");
                }
                if matches!(name.as_str(), "parse" | "read") {
                    bail!("{what} : nom réservé");
                }
                instances.push(self.resolve_instance(tid, name, attr, &what)?);
            }
            self.types[tid].fields = fields;
            self.types[tid].instances = instances;
        }
        Ok(())
    }

    fn resolve_instance(&mut self, tid: usize, name: &str, attr: &Attr, what: &str) -> Result<Instance> {
        if !names::is_valid_id(name) {
            bail!("{what} : identifiant invalide");
        }
        if attr.io.is_some() {
            bail!("{what} : `io` n'est pas encore supporté");
        }
        let kind = if let Some(v) = &attr.value {
            if attr.pos.is_some() || attr.ty.is_some() || attr.if_.is_some() || attr.repeat.is_some() {
                bail!("{what} : une instance `value` n'accepte que `enum` et `doc`");
            }
            let enum_id = match &attr.enum_ {
                Some(en) => {
                    let segs: Vec<&str> = en.split("::").collect();
                    Some(self.resolve_enum(tid, &segs, what)?)
                }
                None => None,
            };
            InstKind::Value { expr: parse_expr(v, what)?, enum_id }
        } else if let Some(p) = &attr.pos {
            let pos = parse_expr(p, what)?;
            let field = self.resolve_field(tid, name.to_string(), attr, what)?;
            InstKind::Parse { field: Box::new(field), pos }
        } else {
            bail!("{what} : il faut `value` ou `pos`");
        };
        Ok(Instance { ks_id: name.to_string(), doc: attr.doc.clone(), kind })
    }

    fn resolve_field(&mut self, tid: usize, ks_id: String, attr: &Attr, what: &str) -> Result<Field> {
        let what = what.to_string();
        if !names::is_valid_id(&ks_id) {
            bail!("{what} : identifiant invalide");
        }
        for k in attr.extra.keys() {
            match k.as_str() {
                "valid" => self.warnings.push(format!("{what} : `valid` n'est pas encore vérifié")),
                k if k.starts_with('-') || k == "doc-ref" => {}
                "process" => {
                    bail!("{what} : `{k}` n'est pas encore supporté")
                }
                _ => bail!("{what} : clé `{k}` inconnue ou non supportée"),
            }
        }
        let repeat = match attr.repeat.as_deref() {
            None => {
                if attr.repeat_expr.is_some() || attr.repeat_until.is_some() {
                    bail!("{what} : `repeat-expr`/`repeat-until` sans `repeat`");
                }
                Repeat::None
            }
            Some("expr") => match &attr.repeat_expr {
                Some(e) => Repeat::Expr(parse_expr(e, &what)?),
                None => bail!("{what} : `repeat: expr` sans `repeat-expr`"),
            },
            Some("until") => match &attr.repeat_until {
                Some(e) => Repeat::Until(parse_expr(e, &what)?),
                None => bail!("{what} : `repeat: until` sans `repeat-until`"),
            },
            Some("eos") => Repeat::Eos,
            Some(o) => bail!("{what} : `repeat: {o}` inconnu"),
        };
        let cond = attr.if_.as_ref().map(|e| parse_expr(e, &what)).transpose()?;
        let mut elem = self.resolve_elem(tid, attr, &what)?;
        if let Some(en) = &attr.enum_ {
            if !matches!(elem, ElemTy::Prim(Prim { float: false, .. }) | ElemTy::Bits(_)) {
                bail!("{what} : `enum` ne s'applique qu'à un entier");
            }
            let segs: Vec<&str> = en.split("::").collect();
            let id = self.resolve_enum(tid, &segs, &what)?;
            elem = ElemTy::Enum { src: Box::new(elem), id };
        }
        if let ElemTy::Switch(sid) = elem {
            let name = format!("{}{}", self.types[tid].rust_name, names::camel(&ks_id));
            self.reserve_name(&name, &what)?;
            self.switches[sid].rust_name = name;
        }
        Ok(Field { ks_id, doc: attr.doc.clone(), elem, repeat, cond })
    }

    fn resolve_switch(
        &mut self,
        tid: usize,
        attr: &Attr,
        m: &kaitai_ksy::Mapping,
        what: &str,
    ) -> Result<ElemTy> {
        for k in m.keys() {
            if !matches!(k.as_str(), Some("switch-on" | "cases")) {
                bail!("{what} : clé `{k:?}` inattendue dans `type`");
            }
        }
        let on = match m.get("switch-on") {
            Some(v) => parse_expr(&value_expr(v, what)?, what)?,
            None => bail!("{what} : `switch-on` manquant"),
        };
        let Some(Value::Mapping(cases)) = m.get("cases") else {
            bail!("{what} : `cases` manquant ou invalide");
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
                bail!("{what} : le cas {k:?} doit désigner un type");
            };
            let vi = match by_type.get(tyname) {
                Some(&i) => i,
                None => {
                    // Avec une taille, chaque cas lit dans un sous-flux : les
                    // chaînes vont donc jusqu'à la fin de ce sous-flux.
                    let case_attr = Attr {
                        ty: Some(Value::String(tyname.to_string())),
                        size: None,
                        size_eos: size.is_some() && matches!(tyname, "str" | "strz"),
                        enum_: None,
                        ..attr.clone()
                    };
                    let elem = self.resolve_elem(tid, &case_attr, what)?;
                    let base = names::camel(tyname.rsplit("::").next().unwrap_or(tyname));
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
            Some(v) => bail!("{what} : `type` invalide {v:?}"),
        };
        if attr.contents.is_some() && ty.is_some() {
            bail!("{what} : `contents` et `type` sont incompatibles");
        }
        let str_elem = |strz: bool| -> Result<ElemTy> {
            let enc = attr.encoding.as_ref().or(self.types[tid].encoding.as_ref());
            match enc {
                Some(e) => check_encoding(e, what)?,
                None => bail!("{what} : chaîne sans `encoding` (ni `meta/encoding`)"),
            }
            Ok(ElemTy::Str(self.bytes_spec(attr, strz, what)?))
        };
        match ty {
            None => Ok(ElemTy::Bytes(self.bytes_spec(attr, false, what)?)),
            Some("str") => str_elem(false),
            Some("strz") => str_elem(true),
            Some(s) => {
                if let Some(p) = parse_prim(s, self.types[tid].endian, what)? {
                    if attr.size.is_some() || attr.size_eos {
                        bail!("{what} : `size` n'a pas de sens pour `{s}`");
                    }
                    return Ok(p);
                }
                let id = self.resolve_type(tid, s, what)?;
                let size = if let Some(sz) = &attr.size {
                    Some(UserSize::Size(parse_expr(sz, what)?))
                } else if attr.size_eos {
                    Some(UserSize::Eos)
                } else {
                    None
                };
                Ok(ElemTy::User { id, size })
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
            return Ok(BytesSpec { source: BytesSource::Contents(bytes), pad_right: None, terminate: None });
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
            bail!("{what} : taille inconnue (il faut `size`, `size-eos`, `terminator` ou `contents`)");
        };
        Ok(BytesSpec { source, pad_right, terminate })
    }

    fn elem_needs_lt(&self, e: &ElemTy) -> bool {
        match e {
            ElemTy::Bytes(_) | ElemTy::Str(_) => true,
            ElemTy::User { id, .. } => self.types[*id].needs_lt,
            ElemTy::Switch(id) => self.switches[*id].needs_lt,
            ElemTy::Prim(_) | ElemTy::Bits(_) | ElemTy::Enum { .. } => false,
        }
    }

    // Phase 3 : quels types ont besoin de la durée de vie `'a` ?
    fn compute_lifetimes(&mut self) {
        loop {
            let mut changed = false;
            for t in 0..self.types.len() {
                let ti = &self.types[t];
                if !ti.needs_lt && (ti.has_io() || ti.fields.iter().any(|f| self.elem_needs_lt(&f.elem))) {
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
        self.compute_lifetimes();
        let tokens = self.emit()?;
        let file: syn::File = syn::parse2(tokens)
            .map_err(|e| Error(format!("bug interne : code généré invalide : {e}")))?;
        let code = format!(
            "// Généré par kaitai-rs à partir de `{}.ksy`. Ne pas modifier.\n\n{}",
            self.root_id,
            prettyplease::unparse(&file)
        );
        Ok(Output { code, warnings: self.warnings, dependencies: self.dependencies })
    }
}
