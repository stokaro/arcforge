"""What other programs make of ArcForge's archives, and ArcForge of theirs.

For #1149 and #1159: the permissions, attributes, times and access lists of
extracted files and of new archives, on macOS and Windows. Uses generated data
only. Every difference is printed; those that are not expected end the run with 1.

python3 probe_usual_permissions.py AFC OUTPUT
"""

import json
import os
from pathlib import Path
import random
import shutil
import stat
import subprocess
import sys
import time
import unicodedata
import zipfile

AFC, OUT = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
MAC, WINDOWS = sys.platform == "darwin", os.name == "nt"
UNIX = not WINDOWS  # Linux only to try the script itself.
TIME = 1_600_000_000
FORMATS = ["zip", "7z", "tar", "tar.gz", "tar.zst", "rar", "wim", "cab"]
report, bad = {}, []
OUT.mkdir(parents=True)


def run(*args, **options):
    options = {"capture_output": True, "text": True, "errors": "replace", "timeout": 180, **options}
    try:
        return subprocess.run([str(a) for a in args], **options)
    except subprocess.TimeoutExpired:
        return subprocess.CompletedProcess(args, -99, "", "no end after 180 s")


def say(*words):
    print(*words, flush=True)


# The tree: files with their modes on macOS, or with their attributes on Windows.
MODES = {"bin/run.sh": 0o755, "bin/private.sh": 0o700, "plain.txt": 0o644, "secret.txt": 0o600, "group.txt": 0o640,
         "shared.txt": 0o666, "read only.txt": 0o444, "locked/inside.txt": 0o644, "Grün/ä.txt": 0o644, "noise.bin": 0o644,
         "bin": 0o755, "locked": 0o555, "Grün": 0o750, "": 0o755}
ATTRIBUTES = {"read only.txt": "+R", "secret.txt": "+H", "group.txt": "-A"}


def make(place):
    root = place / "in"
    for name, mode in MODES.items():
        path = root / name
        if "." in name:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f"#!/bin/sh\necho '{name}'\n", encoding="utf-8", newline="\n")
    # Large enough for a set of volumes.
    (root / "noise.bin").write_bytes(random.Random(7).randbytes(200_000))
    for name, mode in MODES.items():
        path = root / name
        os.utime(path, (TIME, TIME))
        if WINDOWS:
            if name in ATTRIBUTES:
                run("attrib", ATTRIBUTES[name], path, check=True)
        else:
            path.chmod(mode)
    return root


def sddl(paths):
    """The owner and the access list of each path, as Windows writes them."""
    names = OUT / "paths.txt"
    names.write_text("\n".join(str(p) for p in paths), encoding="utf-8-sig")
    script = ("Get-Content -LiteralPath $env:NAMES -Encoding UTF8 | ForEach-Object {"
              " (Get-Acl -LiteralPath $_).GetSecurityDescriptorSddlForm('Owner,Access') }")
    done = run("powershell", "-NoProfile", "-Command", script, env={**os.environ, "NAMES": str(names)})
    found = [line.strip() for line in done.stdout.split("\n") if line.strip()]
    if len(found) != len(paths):
        raise SystemExit(f"{len(found)} access lists for {len(paths)} paths: {done.stderr[-600:]}")
    return found


def listing(root):
    """Each path with its mode or attributes, its time, and its access list."""
    paths = [root, *sorted(root.rglob("*"))]
    lists = sddl(paths) if WINDOWS else None
    found = {}
    for index, path in enumerate(paths):
        info = path.lstat()
        name = unicodedata.normalize("NFC", path.relative_to(root).as_posix())
        item = {"time": int(info.st_mtime)}
        if WINDOWS:
            names = ["READONLY", "HIDDEN", "SYSTEM", "ARCHIVE", "NOT_CONTENT_INDEXED", "REPARSE_POINT"]
            item["attributes"] = [n for n in names if info.st_file_attributes & getattr(stat, "FILE_ATTRIBUTE_" + n)]
            item["access"] = lists[index]
        else:
            item["mode"] = f"{stat.S_IMODE(info.st_mode):o}"
            acl = [line.strip() for line in run("ls", "-lde", path).stdout.split("\n")[1:] if line.strip()] if MAC else []
            if acl:
                item["access"] = acl
        found["." if name == "" else name] = item
    return found


def freed(root):
    """Remove `root`, also what nobody may write in."""
    if root.exists():
        for path in [root, *root.rglob("*")]:
            if path.is_dir() and not path.is_symlink():
                path.chmod(0o700)
            elif WINDOWS:
                path.chmod(0o600)
        shutil.rmtree(root)


def differences(want, got, *keys):
    lines = []
    for name in sorted(set(want) | set(got)):
        a, b = want.get(name), got.get(name)
        if a is None or b is None:
            lines.append(f"{name}: {'only expected' if b is None else 'not expected'}")
            continue
        for key in keys:
            if a.get(key) != b.get(key):
                lines.append(f"{name}: {key} {b.get(key)} instead of {a.get(key)}")
    return lines


def compare(title, want, got, *keys, expected=()):
    """Print how `got` differs. `expected` are parts of lines that are known and explained."""
    lines = differences(want, got, *keys)
    surprise = [line for line in lines if not any(part in line for part in expected)]
    report[title] = {"differences": lines, "surprise": surprise}
    say(("ok  " if not lines else "note" if not surprise else "DIFF"), title)
    for line in lines[:14]:
        say("       ", line)
    if surprise:
        bad.append(title)


def less(listed, umask):
    """`listed` as a program with this umask gives it."""
    return {name: {**item, "mode": f"{int(item['mode'], 8) & ~umask:o}"} for name, item in listed.items()}


def unpackers():
    """Name, the formats it is asked for, and how it unpacks an archive into an empty folder."""
    def into(*command):
        return lambda archive, out: run(*[str(a).format(a=archive, o=out) for a in command], cwd=out)

    def archive_utility(archive, out):
        # What Finder starts for a double-click. It writes beside the archive.
        copy = out / archive.name
        shutil.copyfile(archive, copy)
        done = run("open", "-W", "-a", "Archive Utility", copy, timeout=60)
        for _ in range(100):
            if any(p != copy for p in out.iterdir()):
                break
            time.sleep(0.2)
        time.sleep(1)
        run("osascript", "-e", 'tell application "Archive Utility" to quit', timeout=20)
        copy.unlink()
        return done

    def explorer(archive, out):
        # What Explorer does for Extract All and for a drag out of the archive.
        script = ("$s = New-Object -ComObject Shell.Application; $z = $s.NameSpace($env:A); if (!$z) { 'no folder'; exit 3 };"
                  " $n = $z.Items().Count; $s.NameSpace($env:O).CopyHere($z.Items(), 0x614);"
                  " for ($i = 0; $i -lt 300 -and (Get-ChildItem -Force $env:O).Count -lt $n; $i++) { Start-Sleep -Milliseconds 100 }; Start-Sleep 3")
        return run("powershell", "-NoProfile", "-STA", "-Command", script, env={**os.environ, "A": str(archive), "O": str(out)})

    arcforge = ("ArcForge", FORMATS, into(AFC, "extract", "{a}", "--into", "{o}"))
    if MAC:
        return [arcforge,
                ("tar of macOS", ["zip", "7z", "tar", "tar.gz", "tar.zst", "rar", "cab"], into("/usr/bin/tar", "-xf", "{a}", "-C", "{o}")),
                ("unzip", ["zip"], into("/usr/bin/unzip", "-q", "{a}", "-d", "{o}")),
                ("ditto", ["zip"], into("/usr/bin/ditto", "-x", "-k", "{a}", "{o}")),
                ("Archive Utility", ["zip", "7z", "tar", "tar.gz"], archive_utility)]
    if UNIX:
        return [arcforge, ("GNU tar", ["tar", "tar.gz"], into("tar", "-xf", "{a}", "-C", "{o}")), ("unzip", ["zip"], into("unzip", "-q", "{a}", "-d", "{o}")),
                ("tar of macOS", ["zip", "7z", "tar", "rar"], into("bsdtar", "-xf", "{a}", "-C", "{o}")), ("7-Zip", ["zip", "7z", "wim"], into("7z", "x", "-y", "-o{o}", "{a}"))]
    tar = Path(os.environ["SystemRoot"], "System32", "tar.exe")
    found = [arcforge,
             ("tar of Windows", ["zip", "7z", "tar", "tar.gz", "tar.zst", "rar", "cab"], into(tar, "-xf", "{a}", "-C", "{o}")),
             ("Explorer", ["zip", "7z", "tar", "tar.gz", "rar"], explorer),
             ("Expand-Archive", ["zip"], into("powershell", "-NoProfile", "-Command", "Expand-Archive -LiteralPath '{a}' -DestinationPath '{o}'"))]
    if shutil.which("7z"):
        found.append(("7-Zip", ["zip", "7z", "tar", "rar", "wim", "cab"], into("7z", "x", "-y", "-o{o}", "{a}")))
    return found


def packers(root):
    """Archives of the same tree by the programs of the system."""
    place = root.parent
    if MAC:
        return {"tar.tar": ["/usr/bin/tar", "-cf", "{o}", "in"], "tar.tar.gz": ["/usr/bin/tar", "-czf", "{o}", "in"],
                "tar.zip": ["/usr/bin/tar", "--format=zip", "-cf", "{o}", "in"], "tar.7z": ["/usr/bin/tar", "--format=7zip", "-cf", "{o}", "in"],
                "zip.zip": ["/usr/bin/zip", "-qr", "{o}", "in"], "ditto.zip": ["/usr/bin/ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", "in", "{o}"]}, place
    if UNIX:
        return {"tar.tar": ["tar", "-cf", "{o}", "in"], "zip.zip": ["zip", "-qr", "{o}", "in"], "bsdtar.7z": ["bsdtar", "--format=7zip", "-cf", "{o}", "in"], "7zip.7z": ["7z", "a", "{o}", "in"]}, place
    tar = str(Path(os.environ["SystemRoot"], "System32", "tar.exe"))
    made = {"tar.tar": [tar, "-cf", "{o}", "in"], "tar.zip": [tar, "--format=zip", "-cf", "{o}", "in"], "tar.7z": [tar, "--format=7zip", "-cf", "{o}", "in"],
            "compress.zip": ["powershell", "-NoProfile", "-Command", "Compress-Archive -Path in -DestinationPath '{o}'"]}
    if shutil.which("7z"):
        made |= {"7zip.7z": ["7z", "a", "{o}", "in"], "7zip.zip": ["7z", "a", "{o}", "in"]}
    return made, place


def new_folder(name, shared=False):
    """An empty folder, on request one that gives others access to what is made in it."""
    path = OUT / name
    freed(path)
    path.mkdir()
    if shared and MAC:
        run("chmod", "+a", "everyone allow list,search,readattr,readextattr,readsecurity,read,execute,file_inherit,directory_inherit", path, check=True)
    elif shared and WINDOWS:
        user = os.environ["USERNAME"]
        run("icacls", path, "/inheritance:r", "/grant", f"{user}:(OI)(CI)F", "/grant", "*S-1-5-32-545:(OI)(CI)RX", check=True)
    return path


def under(umask, function):
    before = os.umask(umask)
    try:
        return function()
    finally:
        os.umask(before)


place = new_folder("tree")
root = make(place)
want = listing(root)
say(json.dumps(want, indent=1, ensure_ascii=False)[:3000])

say("\n== New archives have the permissions of any new file")
archives = {}
for umask in ([0o022, 0o002, 0o077] if UNIX else [0]):
    for shared in (False, True):
        folder = new_folder(f"archives-{umask:03o}{'-shared' if shared else ''}", shared)

        def fill():
            other = folder / "made by another program.txt"
            # Let the OS create an ordinary file without shell quoting.
            other.touch()
            for kind in FORMATS:
                archive = folder / f"a.{kind}"
                done = run(AFC, "create", archive, "in", cwd=place)
                # A CAB has no empty folders and no modes, and says so with 11.
                if done.returncode not in (0, 11):
                    say(f"DIFF afc create a.{kind}: {done.returncode} {done.stderr[-400:]}")
                    bad.append(f"create {kind}")
                elif not archives.get(kind):
                    archives[kind] = archive
            run(AFC, "create", folder / "parts.zip", "in", "--volume-size", "64K", cwd=place)
            other_archive = folder / "a.zip"
            if other_archive.exists():
                run(AFC, "convert", other_archive, "-o", folder / "converted.tar")
        under(umask, fill)
        found = listing(folder)
        item = found["made by another program.txt"]
        rest = {n: {k: v for k, v in i.items() if k != "time"} for n, i in found.items() if n not in (".", "made by another program.txt")}
        compare(f"new archives, umask {umask:03o}, {'a shared' if shared else 'an ordinary'} folder",
                {n: {k: v for k, v in item.items() if k != "time"} for n in rest}, rest, "mode" if UNIX else "attributes", "access")
        if shared or umask != (0o022 if UNIX else 0):
            freed(folder)

say("\n== What each program unpacks")
results = {}
for kind in FORMATS:
    if kind not in archives:
        continue
    for name, formats, unpack in unpackers():
        if kind not in formats:
            continue
        for shared in ((False, True) if name in ("ArcForge", "tar of macOS", "tar of Windows", "Explorer") and kind in ("zip", "7z", "tar") else (False,)):
            out = new_folder("out", shared)
            done = under(0o022, lambda: unpack(archives[kind], out))
            title = f"a.{kind} by {name}{' into a shared folder' if shared else ''}"
            if not (out / "in").exists():
                say("none", title, "exit", done.returncode, (done.stdout + done.stderr)[-300:].strip())
                report[title] = {"nothing": (done.stdout + done.stderr)[-600:]}
                if name == "ArcForge":
                    bad.append(title)
                continue
            results[(kind, name, shared)] = listing(out / "in")
            if done.returncode:
                say("     exit", done.returncode, (done.stdout + done.stderr)[-300:].strip())

for (kind, name, shared), got in results.items():
    title = f"a.{kind} by {name}{' into a shared folder' if shared else ''}"
    if UNIX:
        plain = less(want, 0o022)
        # A WIM and a CAB are of Windows and have no modes.
        compare(title, plain, got, "mode", "time", expected={"cab": ("",), "wim": ("mode",)}.get(kind, ()) if name == "ArcForge" else ("",))
    else:
        # Folders have the time of the extraction, and attributes such as
        # hidden are only shown here.
        compare(title, want, got, "attributes", "time", expected=("",) if name != "ArcForge" else (".: time", "bin: time", "locked: time", "Grün: time", "attributes") + (("",) if kind == "cab" else ()))
    system = "tar of Windows" if WINDOWS else "tar of macOS"
    if name == "ArcForge" and (kind, system, shared) in results:
        compare(f"{title}: access as {system} gives it", results[(kind, system, shared)], got, "access")

say("\n== Archives of other programs, unpacked by ArcForge")
commands, folder = packers(root)
theirs = new_folder("theirs")
for name, command in commands.items():
    archive = theirs / name
    done = run(*[a.format(o=archive) for a in command], cwd=folder)
    out = new_folder("out")
    if not archive.exists():
        say("none", name, done.returncode, (done.stdout + done.stderr)[-300:].strip())
        continue
    done = under(0o022, lambda: run(AFC, "extract", archive, "--into", out))
    if not (out / "in").exists():
        say(f"DIFF {name}: {done.returncode} {done.stderr[-400:]}")
        bad.append(name)
        continue
    got = listing(out / "in")
    if UNIX:
        compare(name, less(want, 0o022), got, "mode", "time")
    else:
        expected_files = want
        if name == "compress.zip":
            # The input tree includes a hidden file. Check what PowerShell
            # actually put in the archive before judging the extraction.
            with zipfile.ZipFile(archive) as source:
                names = {path.replace("\\", "/") for path in source.namelist()}
            if "in/secret.txt" not in names:
                say("     Compress-Archive omitted hidden in/secret.txt from the ZIP")
                expected_files = {n: item for n, item in want.items() if n != "secret.txt"}
        compare(name, expected_files, got, "attributes", "time", expected=("time", "attributes"))

if UNIX:
    say("\n== The options that go another way")
    for option, change in (("--private", lambda item, folder: "700" if folder else "600"), ("--preserve-metadata", lambda item, folder: item["mode"])):
        out = new_folder("out")
        under(0o027, lambda: run(AFC, "extract", archives["zip"], "--into", out, option))
        expect = {n: {**i, "mode": change(i, "." not in n or n == ".")} for n, i in want.items()}
        compare(f"a.zip by ArcForge {option}, umask 027", expect, listing(out / "in"), "mode", "time")
    say("\n== An archive with the quarantine of a browser")
    quarantined = theirs / "quarantined.zip"
    shutil.copyfile(archives["zip"], quarantined)
    if MAC:
        run("xattr", "-w", "com.apple.quarantine", "0083;5f5e1000;Safari;", quarantined, check=True)
    out = new_folder("out")
    run(AFC, "extract", quarantined, "--into", out)
    script = out / "in/bin/run.sh"
    say("     run.sh:", oct(script.stat().st_mode & 0o777), run("xattr", "-l", script).stdout.strip() if MAC else "")
    out = new_folder("out")
    run(AFC, "extract", archives["zip"], "--into", out)
    done = run(out / "in/bin/run.sh")
    say("     run.sh runs:", done.returncode, done.stdout.strip())
    if done.returncode:
        bad.append("run.sh")

freed(OUT / "out")
(OUT / "report.json").write_text(json.dumps({"report": report, "unexpected": bad}, indent=1, ensure_ascii=False), encoding="utf-8")
say("\nUnexpected:", bad or "nothing")
sys.exit(1 if bad else 0)
