"""Tests of the Python bindings: `python3 tests/test_kaitai.py` (or pytest),
with the built module on the path (see crates/kaitai-py/README.md)."""

import struct
import zlib

import kaitai_rs


def png(width=3, height=2):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"tEXt", b"Software\0py") + chunk(b"IEND", b"")


def test_formats_and_detect():
    ids = {f["id"] for f in kaitai_rs.formats()}
    assert {"png", "gif", "zip", "elf"} <= ids and len(ids) == 189
    assert kaitai_rs.detect(png())[0] == "png"
    assert kaitai_rs.detect(b"GIF89a", "x.gif")[0] == "gif"


def test_parse():
    img = kaitai_rs.parse(png(), filename="a.png")
    assert img._type == "png"
    assert (img.ihdr.width, img.ihdr.height) == (3, 2)
    assert img.ihdr.color_type == "truecolor_alpha" and img.ihdr.color_type == 6
    assert int(img.ihdr.color_type) == 6 and repr(img.ihdr.color_type) == "<truecolor_alpha: 6>"
    assert img.magic == b"\x89PNG\r\n\x1a\n"
    assert img._spans["ihdr_len"] == (8, 12) and img._span == (0, len(png()))
    text = img.chunks[0].body
    assert (text.keyword, text.text) == ("Software", "py")
    with_instances = kaitai_rs.parse(png(), format="png", instances=True)
    assert with_instances.chunks[0].type == "tEXt"


def test_parse_errors():
    try:
        kaitai_rs.parse(b"\x89PNG\r\n\x1a\nxx", format="png")
    except kaitai_rs.ParseError as e:
        assert "png" in str(e)
    else:
        raise AssertionError("expected ParseError")
    try:
        kaitai_rs.parse(b"nothing")
    except kaitai_rs.ParseError as e:
        assert "no format" in str(e)
    else:
        raise AssertionError("expected ParseError")


def test_interpret():
    ksy = "meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n"
    t = kaitai_rs.interpret(ksy, png())
    assert (t._type, t.len) == ("t", 13)
    try:
        kaitai_rs.interpret(ksy + "  - {id: rest, size: 9999}\n", png())
    except kaitai_rs.ParseError as e:
        assert e.partial.len == 13 and e.offset == 12
    else:
        raise AssertionError("expected ParseError")
    try:
        kaitai_rs.interpret("meta: [", b"")
    except kaitai_rs.SpecError as e:
        assert "YAML" in str(e)
    else:
        raise AssertionError("expected SpecError")
    # Imports come from the gallery.
    d = kaitai_rs.interpret(
        "meta: {id: t, imports: [/common/dos_datetime]}\nseq:\n  - {id: when, type: dos_datetime}\n",
        b"\x00\x00\x21\x00",
    )
    assert d.when.date.day == 1


if __name__ == "__main__":
    for name, f in list(globals().items()):
        if name.startswith("test_"):
            f()
            print("ok", name)
