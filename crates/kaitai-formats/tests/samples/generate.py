"""Generates the sample files next to it: small files of common formats, all
made here (no third-party content), by other tools than kaitai-rs.

Needs Pillow, fontTools, ffmpeg and gcc. The files are committed: run it only
to change them.
"""
import gzip, io, math, os, struct, subprocess, tempfile, wave, zipfile

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from PIL import Image, ImageCms, PngImagePlugin

here = os.path.dirname(os.path.abspath(__file__))
path = lambda name: os.path.join(here, name)


def put(name, data):
    with open(path(name), "wb") as f:
        f.write(data)


img = Image.new("RGB", (24, 16))
img.putdata([(x * 10, y * 15, (x * y) % 256) for y in range(16) for x in range(24)])
info = PngImagePlugin.PngInfo()
info.add_text("Title", "kaitai-rs sample")
info.add_itxt("Comment", "échantillon", "fr", "Commentaire")
img.save(path("rgb.png"), pnginfo=info, dpi=(96, 96))
img.convert("P", palette=Image.ADAPTIVE, colors=8).save(path("palette.png"), transparency=0)
frames = [img.rotate(a).convert("P", palette=Image.ADAPTIVE, colors=16) for a in (0, 90)]
frames[0].save(path("animated.gif"), save_all=True, append_images=frames[1:], duration=80, loop=0)
img.save(path("photo.jpg"), quality=80, comment=b"kaitai-rs sample")
img.save(path("rgb.bmp"))
img.convert("P").save(path("palette.bmp"))
img.resize((16, 16)).save(path("icon.ico"), sizes=[(16, 16)], bitmap_format="bmp")
img.save(path("photo.webp"), quality=60)
put("srgb.icc", ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes())

# Not a sine only: an odd number of bytes, so that the chunk is padded.
with wave.open(path("tone.wav"), "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(1)
    w.setframerate(8000)
    w.writeframes(bytes(128 + int(100 * math.sin(i / 5)) for i in range(801)))
# The padding byte, which `wave` leaves out.
data = bytearray(open(path("tone.wav"), "rb").read() + b"\0")
data[4:8] = struct.pack("<I", len(data) - 8)
put("tone.wav", data)
run = lambda *a: subprocess.run(a, check=True, capture_output=True)
flags = ["-fflags", "+bitexact", "-flags:a", "+bitexact"]
run("ffmpeg", "-y", "-i", path("tone.wav"), "-map_metadata", "-1", *flags, "-c:a", "libvorbis", path("tone.ogg"))
for v in (3, 4):
    run("ffmpeg", "-y", "-i", path("tone.wav"), "-metadata", "title=Sample", "-metadata", "artist=kaitai-rs", *flags,
        "-id3v2_version", str(v), "-write_id3v1", "1", path(f"tone_v{v}.mp3"))

text = b"kaitai-rs sample text, compressed. " * 20
buf = io.BytesIO()
with gzip.GzipFile("sample.txt", "wb", mtime=0, fileobj=buf) as f:
    f.write(text)
put("text.gz", buf.getvalue())
with zipfile.ZipFile(path("files.zip"), "w") as z:
    for name, method in (("stored.txt", zipfile.ZIP_STORED), ("dir/deflated.txt", zipfile.ZIP_DEFLATED)):
        z.writestr(zipfile.ZipInfo(name), text, method)
    z.comment = b"kaitai-rs sample"

# A gettext catalog: header, sorted strings and translations, no hash table.
pairs = [(b"", b"Content-Type: text/plain; charset=UTF-8\n"), (b"file", b"fichier"), (b"hello", "ça va".encode())]
tables, blob, start = [[], []], b"", 28 + 16 * len(pairs)
for k in (0, 1):
    for p in pairs:
        tables[k].append((len(p[k]), start + len(blob)))
        blob += p[k] + b"\0"
head = struct.pack("<7I", 0x950412DE, 0, len(pairs), 28, 28 + 8 * len(pairs), 0, start)
put("catalog.mo", head + b"".join(struct.pack("<2I", *e) for t in tables for e in t) + blob)

# class Sample { static int answer() { return 42; } }, compiled by hand.
utf8 = lambda s: b"\1" + struct.pack(">H", len(s)) + s.encode()
pool = [utf8("Sample"), b"\7\0\1", utf8("java/lang/Object"), b"\7\0\3", utf8("answer"), utf8("()I"), utf8("Code")]
code = b"\x10\x2a\xac"
attr = struct.pack(">HHI", 1, 0, len(code)) + code + struct.pack(">HH", 0, 0)
put("Sample.class", struct.pack(">IHHH", 0xCAFEBABE, 0, 49, len(pool) + 1) + b"".join(pool)
    + struct.pack(">5H", 0x20, 2, 4, 0, 0) + struct.pack(">H", 1)
    + struct.pack(">4H", 8, 5, 6, 1) + struct.pack(">HI", 7, len(attr)) + attr + struct.pack(">H", 0))

pen = TTGlyphPen(None)
for i, pt in enumerate([(50, 0), (450, 0), (250, 700)]):
    (pen.lineTo if i else pen.moveTo)(pt)
pen.closePath()
triangle = pen.glyph()
fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder([".notdef", "A"])
fb.setupCharacterMap({65: "A"})
fb.setupGlyf({".notdef": TTGlyphPen(None).glyph(), "A": triangle})
fb.setupHorizontalMetrics({".notdef": (500, 0), "A": (500, 50)})
fb.setupHorizontalHeader(ascent=800, descent=-200)
fb.setupNameTable({"familyName": "Kaitai Sample", "styleName": "Regular"}, mac=False)
fb.setupOS2()
fb.setupPost(keepGlyphNames=False)
fb.font["head"].created = fb.font["head"].modified = 0
fb.font.recalcTimestamp = False
fb.save(path("font.ttf"))

with tempfile.TemporaryDirectory() as tmp:
    src = os.path.join(tmp, "a.c")
    with open(src, "w") as f:
        f.write('const char *name = "kaitai-rs sample"; int answer(void) { return name[0] + 41; }\n')
    run("gcc", "-shared", "-nostdlib", "-fPIC", "-Os", "-fno-ident", "-Wl,--build-id=none,-z,max-page-size=512", src, "-o", path("library.so"))
    run("gcc", "-c", "-Os", "-fno-ident", "-g0", src, "-o", path("object.o"))
