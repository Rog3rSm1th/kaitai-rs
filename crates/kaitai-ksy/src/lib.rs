//! Modèle de données d'un fichier `.ksy`, désérialisé depuis le YAML.
//!
//! Les clés inconnues ne sont pas rejetées ici : elles sont conservées dans
//! les champs `extra` pour que le compilateur décide (ignorer ou refuser).

use indexmap::IndexMap;
use serde::{de, Deserialize, Deserializer};
pub use serde_yaml::{Mapping, Value};

/// Un type : la racine du fichier ou une entrée de `types:`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct TypeSpec {
    pub meta: Option<Meta>,
    pub doc: Option<String>,
    #[serde(default)]
    pub seq: Vec<Attr>,
    #[serde(default)]
    pub types: IndexMap<String, TypeSpec>,
    #[serde(default)]
    pub enums: IndexMap<String, IndexMap<Value, Value>>,
    #[serde(default)]
    pub instances: IndexMap<String, Attr>,
    #[serde(default)]
    pub params: Vec<Value>,
    #[serde(flatten)]
    pub extra: IndexMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Meta {
    pub id: Option<String>,
    pub title: Option<String>,
    pub endian: Option<Value>,
    pub bit_endian: Option<String>,
    pub encoding: Option<String>,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(flatten)]
    pub extra: IndexMap<String, Value>,
}

/// Un attribut de `seq:`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Attr {
    pub id: Option<String>,
    pub doc: Option<String>,
    #[serde(rename = "type")]
    pub ty: Option<Value>,
    pub size: Option<Expr>,
    #[serde(default)]
    pub size_eos: bool,
    pub contents: Option<Value>,
    pub encoding: Option<String>,
    pub terminator: Option<i64>,
    pub consume: Option<bool>,
    pub include: Option<bool>,
    pub eos_error: Option<bool>,
    pub pad_right: Option<i64>,
    pub repeat: Option<String>,
    pub repeat_expr: Option<Expr>,
    pub repeat_until: Option<Expr>,
    #[serde(rename = "if")]
    pub if_: Option<Expr>,
    #[serde(rename = "enum")]
    pub enum_: Option<String>,
    /// Instances uniquement : position de lecture.
    pub pos: Option<Expr>,
    /// Instances uniquement : flux de lecture.
    pub io: Option<Expr>,
    /// Instances uniquement : valeur calculée.
    pub value: Option<Expr>,
    #[serde(flatten)]
    pub extra: IndexMap<String, Value>,
}

/// Une expression Kaitai, telle qu'écrite dans le YAML.
///
/// En YAML, `size: 4` est un entier et `if: true` un booléen : on ramène
/// tout à du texte, que `kaitai-expr` analysera.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr(pub String);

impl<'de> Deserialize<'de> for Expr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(s) => Ok(Expr(s)),
            Value::Number(n) => Ok(Expr(n.to_string())),
            Value::Bool(b) => Ok(Expr(b.to_string())),
            other => Err(de::Error::custom(format!("expression attendue, trouvé {other:?}"))),
        }
    }
}

/// Analyse le contenu d'un fichier `.ksy`.
pub fn parse(src: &str) -> Result<TypeSpec, serde_yaml::Error> {
    serde_yaml::from_str(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal() {
        let spec = parse(
            r#"
meta:
  id: demo
  endian: le
seq:
  - id: magic
    contents: [0x7f, "ELF"]
  - id: len
    type: u4
  - id: body
    size: len * 2
    if: len > 0
enums:
  color:
    0x10: red
    2:
      id: green
      doc: vert
"#,
        )
        .unwrap();
        assert_eq!(spec.meta.unwrap().id.as_deref(), Some("demo"));
        assert_eq!(spec.seq.len(), 3);
        assert_eq!(spec.seq[2].size, Some(Expr("len * 2".into())));
        let color = &spec.enums["color"];
        assert_eq!(color.keys().next().unwrap().as_i64(), Some(16));
    }
}
