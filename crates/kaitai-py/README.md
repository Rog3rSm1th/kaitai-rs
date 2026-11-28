# kaitai-rs for Python

Parse binary files with the [Kaitai Struct](https://kaitai.io/) format
gallery (compiled to native code by kaitai-rs) or with any `.ksy` spec.

```sh
pip install ./crates/kaitai-py      # builds with maturin (needs a Rust toolchain)
```

```python
import kaitai_rs

img = kaitai_rs.parse(open("image.png", "rb").read(), filename="image.png")
print(img.ihdr.width, img.ihdr.height, img.ihdr.color_type)  # 640 480 <truecolor_alpha: 6>
for chunk in img.chunks:
    print(chunk.type_raw, chunk.len)

spec = open("my_format.ksy").read()
obj = kaitai_rs.interpret(spec, data)        # any spec, interpreted
```

- `parse(data, format=None, filename=None, instances=False)`: one of the 182
  gallery formats (`formats()`), detected from the file name and the data
  (`detect(data, filename)`) or given by id. Parsed objects are
  `types.SimpleNamespace` trees; integers, floats, `str`, `bytes`, lists;
  enums are `EnumValue` (equal to their name and to their value, `int()`
  gives the value). Each object also has `_type`, `_span` and `_spans`
  (byte ranges of its fields) and `_errors` (instances that failed).
- `instances=True` also evaluates instances. With `parse`, instances that
  need values from `_parent`/`_root` are `None`; `interpret` evaluates them.
- `interpret(ksy, data, instances=False, import_paths=[])`: the `.ksy`
  interpreter; imports are looked up in `import_paths`, then in the gallery.
- Errors: `kaitai_rs.SpecError` (invalid spec), `kaitai_rs.ParseError` (the
  data does not match; from `interpret`, `e.partial` is what was read and
  `e.offset` where it stopped).

Tests: `python3 tests/test_kaitai.py` with the module on the path.
