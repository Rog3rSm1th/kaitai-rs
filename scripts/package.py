#!/usr/bin/env python3
"""Builds and checks the archive of a release, in dist/.

    python3 scripts/package.py <target triple>    # kaitai, ksc-rs, kaitai-lsp
    python3 scripts/package.py web                # the Web IDE (after web/build.sh)

The host must be able to run the target's binaries: they are tested.
"""
import json, os, shutil, subprocess, sys, tarfile, tempfile, zipfile

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(root)
target = sys.argv[1]
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version=1", "--no-deps", "--locked"], check=True, capture_output=True).stdout)
version = next(p["version"] for p in meta["packages"] if p["name"] == "kaitai-cli")
name = f"kaitai-rs-{version}-{target}"
exe = ".exe" if "windows" in target else ""
tools = ["kaitai", "ksc-rs", "kaitai-lsp"]


def run(*args, **kw):
    r = subprocess.run(args, capture_output=True, **kw)
    if r.returncode:
        sys.exit(f"{args}: {r.returncode}\n{r.stdout.decode(errors='replace')}\n{r.stderr.decode(errors='replace')}")
    return r.stdout.decode().replace("\r\n", "\n")


def check(folder):
    """What is in the archive works, outside of the repository."""
    b = {t: os.path.join(folder, t + exe) for t in tools}
    for t in tools:
        assert run(b[t], "--version") == f"{t} {version}\n", t
    samples = os.path.join(root, "crates", "kaitai-formats", "tests", "samples")
    with tempfile.TemporaryDirectory() as tmp:
        for f, says in [("rgb.png", "rgb.png: png - "), ("library.so", ": elf - "), ("tone.wav", ": wav - "), ("files.zip", ": zip - ")]:
            out = run(b["kaitai"], "tree", "-i", "--color", "never", os.path.join(samples, f), cwd=tmp)
            assert says in out, out[:300]
        # What a file is, in one line.
        out = run(b["kaitai"], "--color", "never", os.path.join(samples, "rgb.png"), cwd=tmp)
        assert "PNG image · 24×16" in out, out
        # Imports between gallery formats, through the interpreter.
        ksy = os.path.join(tmp, "t.ksy")
        with open(ksy, "w") as f:
            f.write("meta: {id: t, imports: [/image/png]}\nseq:\n  - {id: img, type: png}\n")
        out = run(b["kaitai"], "tree", "--color", "never", "--ksy", ksy, os.path.join(samples, "rgb.png"), cwd=tmp)
        assert "width: 24" in out, out[:300]
        blob = os.path.join(tmp, "blob.bin")
        with open(blob, "wb") as f, open(os.path.join(samples, "animated.gif"), "rb") as g:
            f.write(bytes(100) + g.read())
        found = json.loads(run(b["kaitai"], "scan", "--json", blob))
        assert [(e["offset"], e["id"]) for e in found["found"]] == [(100, "gif")], found
        with open(ksy, "w") as f:
            f.write("meta: {id: t, endian: le}\nseq:\n  - {id: n, type: u2}\n")
        assert "pub n: u16" in run(b["ksc-rs"], ksy)
        body = b'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
        out = run(b["kaitai-lsp"], input=b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        assert '"name":"kaitai-lsp"' in out, out


shutil.rmtree(os.path.join("dist", name), ignore_errors=True)
os.makedirs(os.path.join("dist", name))
dest = lambda f: os.path.join("dist", name, f)
for f in ("LICENSE-MIT", "LICENSE-APACHE", "CHANGELOG.md"):
    shutil.copy(f, dest(f))
if target == "web":
    for f in ("index.html", "app.js", "agents.js", "worker.js", "sw.js", "manifest.webmanifest", "kaitai_wasm.wasm", "kaitai_wasm.wasm.gz"):
        shutil.copy(os.path.join("web", f), dest(f))
    for d in ("fonts", "img"):
        shutil.copytree(os.path.join("web", d), dest(d))
    kaitai = os.environ["KAITAI"]  # a binary of the same version, for the notices
else:
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", target, "-j", os.environ.get("JOBS", "4")]
                   + [a for p in ("kaitai-cli", "ksc-rs", "kaitai-lsp") for a in ("-p", p)], check=True,
                   env={**os.environ, "CARGO_PROFILE_RELEASE_STRIP": "true"})
    for t in tools:
        shutil.copy(os.path.join("target", target, "release", t + exe), dest(t + exe))
    shutil.copy("README.md", dest("README.md"))
    kaitai = dest("kaitai" + exe)
with open(dest("THIRD-PARTY.txt"), "wb") as f:
    f.write(run(sys.executable, "scripts/third_party.py", os.path.abspath(kaitai)).encode())

# Windows has no tar by habit, and unzipping loses the executable bit.
zipped = bool(exe) or target == "web"
archive = os.path.join("dist", name + (".zip" if zipped else ".tar.gz"))
if zipped:
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for folder, _, files in sorted(os.walk(dest(""))):
            for f in sorted(files):
                path = os.path.join(folder, f)
                z.write(path, os.path.relpath(path, "dist"))
else:
    # Not the user's name and id.
    anonymous = lambda i: (setattr(i, "uid", 0), setattr(i, "gid", 0), setattr(i, "uname", ""), setattr(i, "gname", ""), i)[-1]
    with tarfile.open(archive, "w:gz") as t:
        t.add(dest(""), name, filter=anonymous)
with tempfile.TemporaryDirectory() as tmp:
    shutil.unpack_archive(archive, tmp)
    if target != "web":
        check(os.path.join(tmp, name))
print(f"{archive}: {os.path.getsize(archive):,} bytes, checked")
