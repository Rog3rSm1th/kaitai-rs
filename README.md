# kaitai-rs

Réécriture en Rust de [Kaitai Struct](https://kaitai.io/) : un compilateur
`.ksy` → Rust, utilisable directement depuis `build.rs` (pas de Java), qui
génère des parsers **zero-copy** (`&'a [u8]`, `&'a str`, sans `Rc`/`RefCell`).

## Utilisation

```toml
# Cargo.toml
[dependencies]
kaitai-rt = { path = "…/crates/kaitai-rt" }

[build-dependencies]
kaitai-codegen = { path = "…/crates/kaitai-codegen" }
```

```rust
// build.rs
fn main() {
    kaitai_codegen::build::compile("formats/tcp_segment.ksy");
    // ou : kaitai_codegen::build::compile_dir("formats");
}
```

```rust
// src/main.rs
mod tcp {
    kaitai_rt::include_ksy!("tcp_segment");
}

fn main() -> Result<(), kaitai_rt::Error> {
    let data = std::fs::read("paquet.bin").unwrap();
    let seg = tcp::TcpSegment::parse(&data)?;
    println!("{} -> {} syn={}", seg.src_port, seg.dst_port, seg.flags.syn);
    Ok(())
}
```

En ligne de commande : `cargo run -p ksc-rs -- format.ksy -o format.rs`.

## Organisation

| Crate | Rôle |
|---|---|
| `kaitai-rt` | Runtime : `Reader` zero-copy, primitives, bits, erreurs |
| `kaitai-ksy` | Modèle serde des fichiers `.ksy` |
| `kaitai-expr` | Parser du langage d'expressions |
| `kaitai-codegen` | Résolution des types et génération de code (`quote` + `prettyplease`) |
| `ksc-rs` | CLI |
| `kaitai-tests` | Tests de bout en bout (`formats/*.ksy` compilés par `build.rs`) |

`cargo test` lance l'ensemble.

## État d'avancement

Supporté :

- `seq` ; types imbriqués (résolution de portée comme Kaitai, chemins `a::b`)
- entiers `u1`…`s8`, flottants `f4`/`f8`, `le`/`be` (suffixe ou `meta/endian`)
- champs de bits big-endian `b1`…`b64` (`b1` → `bool`)
- octets et chaînes (`str`, `strz`) : `size`, `size-eos`, `terminator`,
  `include`, `consume`, `eos-error`, `pad-right`, `contents`
- encodages UTF-8 / ASCII
- `repeat: expr | eos | until` (`_`, `_index`)
- `type: { switch-on, cases }` → un enum Rust par champ (`Raw(&[u8])` ou
  `Unmatched` si aucun cas ne correspond et pas de `_`)
- `if`
- `enum` (variante `Unknown(i64)` pour les valeurs non prévues)
- types utilisateurs avec `size` / `size-eos` (sous-flux)
- `instances` :
  - `value:` → méthode `fn x(&self) -> Result<T>` ; utilisées dans le `seq`,
    elles sont recopiées dans le code de parsing (rien n'est stocké)
  - `pos:` → méthode qui relit le flux à la demande depuis une copie du
    `Reader` (pas de cache, donc pas de `RefCell` : appeler une fois et
    garder le résultat si c'est coûteux)
- expressions : arithmétique, bits, comparaisons, `and`/`or`/`not`, ternaire,
  `a.b`, `a[i]`, `.size`, `.length`, `.first`, `.last`, `.to_i`, `.to_s`,
  `enum::valeur`, `_io.pos`/`.size`/`.eof`, tableaux d'octets littéraux

Les fonctionnalités non supportées produisent une **erreur de compilation
explicite** (jamais un parser silencieusement faux), sauf `valid`, ignoré
avec un avertissement.

Formats de la galerie officielle testés : `gif`, `tcp_segment`, `udp_datagram`.

## Feuille de route

Par ordre de priorité (ce qui débloque le plus de formats de la galerie) :

1. `meta/imports`
2. `_parent` / `_root` (contexte passé en paramètre)
3. `params`
4. `io:` sur les instances
5. `valid`, `process` (xor, rol, zlib), autres encodages, bits little-endian
6. Banc de conformité sur [`kaitai_struct_tests`](https://github.com/kaitai-io/kaitai_struct_tests)
7. Benchmarks face au runtime Rust officiel
