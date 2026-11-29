# kaitai-lsp

A language server for Kaitai Struct `.ksy` specs:

- **diagnostics**: the kaitai-rs compiler's errors and warnings, on the line
  they are about, as you type;
- **hover**: what a key (`size-eos`, `repeat-until`…) or a type (`u4be`,
  `strz`, `b12`…) means;
- **completion**: the keys allowed where the caret is, types and values.

```sh
cargo install kaitai-lsp
```

It speaks LSP over stdio. Imports are looked up next to the file, then in
the directories of the `importPaths` initialization option (for instance a
checkout of the [format gallery](https://github.com/kaitai-io/kaitai_struct_formats)
for `/common/...` imports).

## Editors

**Neovim** (0.10+):

```lua
vim.filetype.add({ extension = { ksy = "yaml.ksy" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "yaml.ksy",
  callback = function()
    vim.lsp.start({
      name = "kaitai-lsp",
      cmd = { "kaitai-lsp" },
      init_options = { importPaths = { "/path/to/kaitai_struct_formats" } },
    })
  end,
})
```

**Helix** (`languages.toml`):

```toml
[language-server.kaitai-lsp]
command = "kaitai-lsp"
config = { importPaths = ["/path/to/kaitai_struct_formats"] }

[[language]]
name = "ksy"
scope = "source.ksy"
file-types = ["ksy"]
grammar = "yaml"
language-servers = ["kaitai-lsp"]
```

**VS Code**: use a generic LSP client extension and point it at the
`kaitai-lsp` command for `*.ksy` files.
