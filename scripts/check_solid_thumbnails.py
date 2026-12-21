"""Observe the native file managers on synthetic solid input in an isolated profile."""

import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess as sp
import sys
import time

cli = Path(sys.argv[1]).resolve()
which = sys.argv[2]
home = Path(os.environ["HOME"])
cache = Path(os.environ["XDG_CACHE_HOME"])
config = Path(os.environ["XDG_CONFIG_HOME"])
out = Path(sys.argv[3]).resolve()
out.mkdir(parents=True, exist_ok=True)
work = home / "Synthetic"
pics = work / "Pictures"
pics.mkdir(parents=True)
icons = Path("assets/brand/hicolor")
source = home / "Designs.7z"
files = []
for name in ["7z-64", "tar-64", "tbz2-64", "tgz-64", "txz-64", "tzst-64", "zip-64", "512"]:
    path = pics / (name.split("-")[0].upper() + ".png")
    shutil.copyfile(icons / (name + ".png"), path)
    files.append(path)
with (work / "00.dat").open("wb") as stream:
    for _ in range(128):
        stream.write(bytes(range(256)) * 4096)
seven = shutil.which("7zz") or shutil.which("7z")
sp.run([seven, "a", "-mx=1", "-mqs=off", "-mmt=1", "-ms=1g", "-mf=off", source, "00.dat", "Pictures"], cwd=work, check=True, stdout=sp.DEVNULL)
items = sp.check_output([seven, "l", "-ba", "-slt", source], text=True)
members = [dict(x.split(" = ", 1) for x in lines.splitlines() if " = " in x) for lines in items.strip().split("\n\n")]
members = [i for i in members if i.get("Block")]
print([(i["Path"],i["Block"],i["Size"]) for i in members], flush=True)
assert len(members) == 9 and members[0]["Path"] == "00.dat" and all(i["Block"] == "0" for i in members)

def run(*a, **kwargs):
    return sp.run(a, check=True, **kwargs)

def snapshot(name):
    run("import", "-window", "root", out / (name + ".png"), timeout=15)

def metrics():
    stats = Path(f"/proc/{child.pid}/stat").read_text().split()
    return dict(cpu=(int(stats[13]) + int(stats[14])) / os.sysconf("SC_CLK_TCK"), **dict((name, int(v)) for name,v in (l.split(": ") for l in Path(f"/proc/{child.pid}/io").read_text().splitlines())))

def observe(mode, folder):
    start = metrics()
    t = time.monotonic()
    with (out / (mode + "-manager.log")).open("w") as log:
        proc = sp.Popen([which, "--new-window", folder], env={**os.environ, "G_MESSAGES_DEBUG":"all"}, stdout=log, stderr=sp.STDOUT)
        try:
            uris = [hashlib.md5((folder / f.name).as_uri().encode(), usedforsecurity=False).hexdigest()+".png" for f in files]
            last = (0,0,0)
            for i in range(360):
                time.sleep(0.25)
                hits = list((cache / "thumbnails").glob("*/*.png"))
                good = len(set(uris).intersection(x.name for x in hits))
                failed = list((cache / "thumbnails").glob("fail/*/*.png"))
                total = len(hits),good,len(failed)
                if last != total:
                    print(mode, round(time.monotonic()-t,2), total, flush=True)
                    last = total
                if i == 19:
                    snapshot(mode + "-during")
                if i > 24 and (good >= 8 or len(failed)>=8 or (i>60 and not hits and metrics()["cpu"]-start["cpu"] < 0.1)):
                    break
            snapshot(mode + "-settled")
            after = metrics()
            row = dict(files=len(files),seconds=round(time.monotonic()-t,3),success=good,failed=len(failed),cost={k:round(after[k]-v,3) for k,v in start.items()})
            print(mode, row, flush=True)
            (out / (mode + ".json")).write_text(json.dumps(row,indent=2))
            assert good == len(uris) == len(set(uris)) == 8 and not failed, row
        finally:
            if which == "nautilus":
                sp.run([which, "-q"], timeout=8, stdout=sp.DEVNULL, stderr=sp.STDOUT)
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=12)
            time.sleep(1)

if which == "dolphin":
    for name in ("dolphinrc", "kdeglobals"):
        (config / name).write_text("[PreviewSettings]\nMaximumRemoteSize=52428800\nMaximumSize=52428800\nPlugins=imagethumbnail,jpegthumbnail,directorythumbnail\n")
    (config/"dolphinrc").open("a").write("[General]\nGlobalViewProps=true\n")
    prop = Path(os.environ["XDG_DATA_HOME"]) / "dolphin/view_properties/global"
    prop.mkdir(parents=True)
    (prop/".directory").write_text("[Dolphin]\nPreviewsShown=true\nViewMode=1\nVersion=4\n")
else:
    run("gsettings","set","org.gnome.nautilus.preferences","show-image-thumbnails","always")
    run("gsettings","get","org.gnome.nautilus.preferences","show-image-thumbnails")

with (out/"afc.log").open("w") as log:
    child = sp.Popen([cli, "mount", "--json", "--idle-seconds", "600", source], stdout=sp.PIPE, stderr=log)
    try:
        assert select.select([child.stdout],[],[],60)[0]
        record = json.loads(child.stdout.readline())
        point = Path(record["data"]["path"])
        assert point.is_mount()
        observe("solid", point/"Pictures")
        observe("loose", pics)
        print("Checking eight exact reads after the observation", flush=True)
        for f in files:
            assert f.read_bytes() == (point / "Pictures" / f.name).read_bytes()
    finally:
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            child.wait(timeout=32)
assert not point.exists()
observed = (out / "afc.log").read_text()
assert observed.splitlines().count("cold path") == 1, observed[:1220]
assert [s for s in observed.splitlines() if s.startswith("decoder pass:")] == ["decoder pass: 8 files"]
if which == "nautilus":
    assert (out / "solid-manager.log").read_text(errors="replace").count("launch script: bwrap ") >= 8
print("Eight different thumbnails, eight byte matches, one pass, no mount left")
