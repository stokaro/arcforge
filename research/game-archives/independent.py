#!/usr/bin/env python3
"""Read the generated archives with other people's readers and compare.

    python3 independent.py FIXTURES

Runs in the container that README.md describes. Each reader is used as a
black box. A line is "ok" when every input file came back unchanged.
"""
import subprocess
import sys
import tempfile
from pathlib import Path

root = Path(sys.argv[1]).resolve()
want = {str(p.relative_to(root / "inputs")): p.read_bytes() for p in (root / "inputs").rglob("*") if p.is_file()}


def report(reader, name, got, key=lambda path: path):
    missing = [p for p, b in want.items() if got.get(key(p)) != b]
    extra = sorted(set(got) - {key(p) for p in want})
    print(f"{'FAIL' if missing else 'ok  '} {name:22} {reader:27} extra={extra} wrong={missing}")


def attempt(reader, name, read, key=lambda path: path):
    try:
        report(reader, name, read(), key)
    except Exception as error:
        print(f"FAIL {name:22} {reader:27} {type(error).__name__}: {error}")


def command(reader, name, make, strip="", key=lambda path: path):
    """Run an extractor into a new folder and read the files back."""
    with tempfile.TemporaryDirectory() as out:
        done = subprocess.run(make(str(root / name), out), capture_output=True, text=True, timeout=60, cwd=out)
        got = {}
        for p in Path(out).rglob("*"):
            if p.is_file():
                got[str(p.relative_to(out)).replace("\\", "/").removeprefix(strip)] = p.read_bytes()
        if done.returncode:
            text = (done.stdout + done.stderr).strip().splitlines()
            print(f"     {name:22} {reader:27} exit {done.returncode}: {' '.join(text)[-300:]}")
        report(reader, name, got, key)


def stem(path):
    return path.split("/")[1].split(".")[0]


def hllib(path, out):
    return ["/root/hllib/b/hlextract", "-p", path, "-d", out, "-e", "root", "-s"]


import UnityPy
import vpk
from srctools.vpk import VPK
from vgio.quake import pak, wad

sys.path.insert(0, "/w/x4cat")

for name in ("quake.pak", "v1_dir.vpk", "v2_dir.vpk", "single.vpk", "source.bsp", "homeworld2.big"):
    command("HLLib a1e37afa", name, hllib, "root/")
command("HLLib a1e37afa", "goldsrc.wad", hllib, "root/", stem)
command("daftmugi/vp 8712319", "sample.vp", lambda f, out: ["ruby", "/w/vp-ruby/bin/vp", "-x", f, "-d", out], "data/")


def vgio(kind, name):
    with kind(str(root / name)) as archive:
        return {n: archive.read(n) for n in archive.namelist()}


attempt("vgio 1.3.0", "quake.pak", lambda: vgio(pak.PakFile, "quake.pak"))
attempt("vgio 1.3.0", "quake.wad", lambda: vgio(wad.WadFile, "quake.wad"), stem)
for name in ("v1_dir.vpk", "v2_dir.vpk", "single.vpk"):
    attempt("vpk 1.4.0", name, lambda: (lambda v: {n: v.get_file(n).read() for n in v})(vpk.open(str(root / name))))
for name in ("v1_dir.vpk", "v2_dir.vpk"):
    attempt("srctools 2.7.0", name, lambda: {f.filename: f.read() for f in VPK(str(root / name))})


def bundle(name):
    env = UnityPy.load(str(root / name))
    files = next(iter(env.files.values())).files
    return {n: bytes(f.bytes) if hasattr(f, "bytes") else f.save() for n, f in files.items()}


for name in ("unityfs-stored.bundle", "unityfs-lz4.bundle", "unityfs-lzma.bundle"):
    attempt("UnityPy 1.25.4", name, lambda: bundle(name), lambda p: "CAB-" + p.replace("/", "_"))
for name in ("old.unityraw", "old.unity3d"):
    attempt("UnityPy 1.25.4", name, lambda: bundle(name), lambda p: p.split("/")[1])
for name in ("v1.rpi", "v2.rpa", "v3.rpa", "v3-start.rpa"):
    command("unrpa 2.3.0", name, lambda f, out: ["/opt/v/bin/unrpa", "-m", "-p", out, f])


RENPY = """
import os, sys
sys.path.insert(0, "/usr/share/games/renpy")
import renpy
renpy.import_all()
import renpy.loader as loader
loader.transfn = lambda name: name
name, out = sys.argv[1:]
with open(name, "rb") as f:
    head = f.read(16)
    f.seek(0)
    handler = next(h for h in loader.archive_handlers if any(head.startswith(x) for x in h.get_supported_headers()))
    index = handler.read_index(f)
loader.archives[:] = [(name[:-4] + handler.archive_extension, index)]
for path in index:
    to = os.path.join(out, path)
    os.makedirs(os.path.dirname(to), exist_ok=True)
    with open(to, "wb") as f:
        f.write(loader.load_from_archive(path).read())
"""
# Ren'Py itself, run by the system Python that Debian built it for.
for name in ("v1.rpi", "v2.rpa", "v3.rpa", "v3-start.rpa"):
    command("Ren'Py 8.3.4", name, lambda f, out: ["/usr/bin/python3", "-c", RENPY, f, out])


def x4():
    from x4_catalog import _core

    data, at, got = (root / "x4.dat").read_bytes(), 0, {}
    for line in (root / "x4.cat").read_text().splitlines():
        entry = _core.parse_cat_line(line)
        path, size = entry.path, entry.size
        got[path] = data[at : at + size]
        at += size
    return got


attempt("x4cat 62148b0 (index)", "x4.cat", x4)
command("relic-tool-sga-v2 2.1.0", "homeworld2.big", lambda f, out: ["/opt/v/bin/relic", "sga", "unpack", f, out])
command("zanzapack (kabbi c1862c4)", "zanzarah.pak", lambda f, out: ["/w/zt/vendor/zanzapack/zanzapack", "u", f, out, out + ".txt"])
