//! `ksy!`: compiles a `.ksy` spec where the macro is invoked, without a
//! `build.rs`.
//!
//! ```ignore
//! mod png {
//!     kaitai_rs_macros::ksy!("formats/png.ksy");
//! }
//! let img = png::Png::parse(&data)?;
//! ```
//!
//! Paths are relative to the crate's `Cargo.toml`. Options, after the path:
//! `import_paths = ["dir", ...]`, `tree = true`, `cache = true`. The spec
//! and its imports are tracked: editing them recompiles the crate. Compiler
//! warnings are not shown (run `ksc-rs` on the spec to see them).

use std::path::PathBuf;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, ExprArray, ExprLit, Lit, LitStr, MetaNameValue, Token};

struct Args {
    path: LitStr,
    options: Punctuated<MetaNameValue, Token![,]>,
}

impl Parse for Args {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let path = input.parse()?;
        let options = if input.parse::<Option<Token![,]>>()?.is_some() {
            Punctuated::parse_terminated(input)?
        } else {
            Punctuated::new()
        };
        Ok(Args { path, options })
    }
}

/// Compiles a `.ksy` spec in place: `ksy!("path.ksy", import_paths = ["dir"], tree = true, cache = true)`.
#[proc_macro]
pub fn ksy(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let args = syn::parse_macro_input!(input as Args);
    expand(args).unwrap_or_else(syn::Error::into_compile_error).into()
}

fn expand(args: Args) -> syn::Result<TokenStream> {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let mut opts = kaitai_codegen::Options::default();
    for o in &args.options {
        let name = o.path.get_ident().map(ToString::to_string).unwrap_or_default();
        match (name.as_str(), &o.value) {
            ("import_paths", Expr::Array(ExprArray { elems, .. })) => {
                for e in elems {
                    match e {
                        Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) => opts.import_paths.push(root.join(s.value())),
                        other => return Err(syn::Error::new_spanned(other, "expected a string")),
                    }
                }
            }
            ("tree" | "cache" | "write" | "serde" | "lazy", Expr::Lit(ExprLit { lit: Lit::Bool(b), .. })) => {
                *match name.as_str() {
                    "tree" => &mut opts.tree,
                    "cache" => &mut opts.cache,
                    "write" => &mut opts.write,
                    "serde" => &mut opts.serde,
                    _ => &mut opts.lazy,
                } = b.value;
            }
            _ => return Err(syn::Error::new_spanned(
                o,
                "unknown option: expected `import_paths = [\"dir\", ...]`, `tree`, `cache`, `write`, `serde` or `lazy` = bool",
            )),
        }
    }
    let path = root.join(args.path.value());
    let out = kaitai_codegen::compile_file_with(&path, &opts).map_err(|e| syn::Error::new(args.path.span(), e))?;
    let code: TokenStream = out.code.parse().map_err(|e| syn::Error::new(args.path.span(), format!("{e}")))?;
    // Recompile when the spec or an import changes.
    let tracked = std::iter::once(path).chain(out.dependencies).map(|p| p.display().to_string());
    Ok(quote! {
        #(const _: &[u8] = include_bytes!(#tracked);)*
        #code
    })
}
