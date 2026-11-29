#!/usr/bin/env python3
"""Writes the notices that must go with the binaries: the licenses of the
crates and of the gallery formats built in them.

    python3 scripts/third_party.py <kaitai binary> > THIRD-PARTY.txt
"""
import json, os, re, subprocess, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version=1", "--locked"], cwd=root, check=True, capture_output=True).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Everything the binaries and the module are built from, build scripts and
# macros included (some of their code may end up in the output).
todo = [p["id"] for p in packages.values() if p["name"] in ("kaitai-cli", "ksc-rs", "kaitai-lsp", "kaitai-wasm")]
seen = set()
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    for d in nodes[i]["deps"]:
        if any(k["kind"] in (None, "build") for k in d["dep_kinds"]):
            todo.append(d["pkg"])

out = ["THIRD-PARTY NOTICES", "", "kaitai-rs is licensed under MIT or Apache-2.0 (LICENSE-MIT, LICENSE-APACHE).",
       "It includes the following software.", ""]
out += ["=" * 78, "Rust standard library: MIT OR Apache-2.0", "https://github.com/rust-lang/rust", "=" * 78, "",
        "Copyright (c) The Rust Project Contributors. Under the terms of the MIT", "license, given below.", "",
        "=" * 78, "musl libc (Linux binaries): MIT", "https://musl.libc.org", "=" * 78, "",
        "Copyright (c) 2005-2020 Rich Felker, et al. Under the terms of the MIT", "license, given below.", ""]
missing = []
for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    if not p["source"]:
        continue  # part of kaitai-rs
    folder = os.path.dirname(p["manifest_path"])
    names = sorted(n for n in os.listdir(folder) if re.match(r"(?i)(licen[cs]e|copying|copyright|unlicense|notice)", n)
                   and os.path.isfile(os.path.join(folder, n)))
    if not names:
        missing.append(f"{p['name']} {p['version']}")
    out += ["=" * 78, f"{p['name']} {p['version']}: {p['license']}", p.get("repository") or "", "=" * 78, ""]
    for n in names:
        with open(os.path.join(folder, n), encoding="utf-8", errors="replace") as f:
            out += [f"-- {n}", "", f.read().strip(), ""]

listing = subprocess.run([sys.argv[1], "--licenses"], check=True, capture_output=True, text=True).stdout
formats = [l.split() for l in listing.splitlines() if re.match(r"\S+\.ksy\s", l)]
if len(formats) < 100:
    sys.exit("the list of formats is not what was expected")
out += ["=" * 78, "Format specifications: https://github.com/kaitai-io/kaitai_struct_formats", "=" * 78, "",
        "Each under its own license, as stated in its `meta/license` key. The",
        "sources of the specifications are in the binaries, with their comments.", ""]
out += [f"  {path:<55} {license}" for path, license in formats] + [""]
used = sorted({l for _, l in formats})
for l in used:
    with open(os.path.join(root, "scripts", "licenses", l + ".txt"), encoding="utf-8") as f:
        out += ["-" * 78, l, "-" * 78, "", f.read().strip(), ""]
out += ["-" * 78, "Notices in these specifications", "-" * 78, ""]
for path, _ in formats:
    with open(os.path.join(root, "vendor", "kaitai_struct_formats", path), encoding="utf-8") as f:
        lines = f.read().splitlines()
    i = 0
    while i < len(lines):
        # Whole comment blocks that hold a copyright notice.
        j = i
        while j < len(lines) and lines[j].lstrip().startswith("#"):
            j += 1
        block = lines[i:j]
        if any(re.search(r"(?i)copyright", l) for l in block):
            out += [f"-- {path}", ""] + [re.sub(r"^\s*# ?", "", l) for l in block] + [""]
        i = max(j, i + 1)
if missing:
    sys.exit("no license file in: " + ", ".join(missing))
sys.stdout.reconfigure(encoding="utf-8")
print("\n".join(out))
