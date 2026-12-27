"""Build ISO 9660 and UDF images with independent tools and check them.

`linux OUT` runs in Debian with xorriso, genisoimage, bsdtar and libudfread.
It writes the ISO 9660, Rock Ridge, Joliet and UDF 1.02 bridge images.

`macos OUT` runs on macOS. hdiutil writes Joliet and UDF 1.02 and 1.50
images; newfs_udf formats UDF 2.01, 2.50 and 2.60 volumes and the system
UDF driver writes the same tree into them through a temporary mount.

`writers OUT` runs in Debian. It writes the tree with bsdtar, with makefs, for
a Mac and a PC with genisoimage, as the later session of a disc, with zisofs2,
as a bridge disc with the zisofs files of zisofs-tools, and with names in
KOI8-R, and reads each image back with xorriso or isoinfo.

`modes OUT` writes the permissions of a small tree: in Debian with genisoimage as
they are (`-R`), as `-r` records them for a disc, and as its UDF does, and on macOS
with the UDF of hdiutil. It prints what bsdtar and 7z restore, and on macOS what a
read-only mount shows.

`pack DIR` compresses the images into tests/fixtures/disk.

genisoimage records the current time in its volume descriptors, so its
images differ from run to run; xorriso and hdiutil follow the tree.

`check DIR` runs in Debian. It lists every image with libudfread (UDF) or
bsdtar (ISO 9660) and compares paths and bytes with the tree. `mounted DIR`
runs on macOS and reads the UDF 2.50 and 2.60 images through a read-only
mount, which libudfread cannot read.
"""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

STAMP = 1735689600  # 2025-01-01 00:00:00 UTC
HERE = Path(__file__).resolve().parent


def content():
    """Files and their bytes. Folders come from the paths."""
    return {
        "README.txt": b"ArcForge optical input\n",
        "Docs/Guide.txt": b"A file one folder down.\n",
        "Blank.txt": b"",
        "Привет.txt": "Не только ASCII.\n".encode(),
        "Data/Samples.bin": b"Lake" * 1024 + hashlib.shake_256(b"sample").digest(5000),
        "A/B/C/D/E/F/G/H/I/deep.txt": b"Nine levels down.\n",
        "A rather long file name for Joliet and UDF.txt": b"Long.\n",
    }


def compressed():
    """Files that xorriso stores with zisofs."""
    return {
        "README.txt": b"ArcForge optical input\n" * 400,
        "Data/Samples.bin": content()["Data/Samples.bin"],
        "Data/Zeros.bin": bytes(200000) + b"end",
    }


FOLDERS = ["Empty"]
LINK = ("Link", "README.txt")


def tree(root, link=True):
    for name, data in content().items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    for name in FOLDERS:
        (root / name).mkdir(parents=True, exist_ok=True)
    if link:
        os.symlink(LINK[1], root / LINK[0])
    for path in sorted(root.rglob("*"), key=lambda p: -len(p.parts)):
        os.utime(path, (STAMP, STAMP), follow_symlinks=False)
    os.utime(root, (STAMP, STAMP))


def expected(link):
    folders = set(FOLDERS)
    for name in content():
        parts = name.split("/")[:-1]
        folders.update("/".join(parts[: i + 1]) for i in range(len(parts)))
    files = dict(content())
    if link:
        files[LINK[0]] = LINK[1]
    return folders, files


def run(*args, **kw):
    print("+", " ".join(str(a) for a in args))
    return subprocess.run(args, check=True, **kw)


def linux(out, work):
    src = work / "Files"
    tree(src)
    env = dict(os.environ, SOURCE_DATE_EPOCH=str(STAMP))
    run("xorriso", "-as", "mkisofs", "-quiet", "-R", "-J", "-joliet-long",
        "-V", "ROCKRIDGE", "-o", out / "rock-ridge-joliet.iso", src, env=env)
    # Deeper than eight levels: genisoimage moves I into rr_moved and
    # records CL, PL and RE entries.
    run("genisoimage", "-quiet", "-R", "-V", "RELOCATED", "-o",
        out / "relocated.iso", src, env=env)
    # Plain ISO 9660 level 1 names, no extensions. -D keeps the deep tree.
    plain = work / "Plain"
    tree(plain, link=False)
    run("genisoimage", "-quiet", "-D", "-V", "PLAIN", "-o", out / "plain.iso",
        plain, env=env)
    run("genisoimage", "-quiet", "-R", "-J", "-udf", "-V", "BRIDGE", "-o",
        out / "bridge-udf102.iso", src, env=env)
    packed = work / "Compressed"
    for name, data in compressed().items():
        (packed / name).parent.mkdir(parents=True, exist_ok=True)
        (packed / name).write_bytes(data)
    run("xorriso", "-outdev", out / "zisofs.iso", "-volid", "ZISOFS", "-map", packed,
        "/", "-set_filter_r", "--zisofs", "/", "--", "-commit", env=env)


def attach(image, *options):
    lines = run("hdiutil", "attach", "-imagekey", "diskimage-class=CRawDiskImage",
                "-nomount", *options, image, capture_output=True,
                text=True).stdout.splitlines()
    devices = [line.split()[0] for line in lines if line.startswith("/dev/disk")]
    assert len(devices) == 1, lines
    return devices[0]


def macos(out, work):
    src = work / "Files"
    tree(src)
    run("hdiutil", "makehybrid", "-quiet", "-iso", "-joliet", "-o",
        out / "hdiutil-joliet.iso", src)
    for version in ("1.02", "1.50"):
        run("hdiutil", "makehybrid", "-quiet", "-udf", "-udf-version", version,
            "-o", out / f"hdiutil-udf{version.replace('.', '')}.iso", src)
    for version in ("2.01", "2.50", "2.60"):
        image = out / f"newfs-udf{version.replace('.', '')}.img"
        with open(image, "wb") as f:
            f.truncate(8 << 20)
        run("newfs_udf", "-r", version, "-b", "2048", "-v", f"ArcForge {version}", image)
        device = attach(image)
        mount = work / f"mount-{version}"
        mount.mkdir()
        try:
            run("mount", "-t", "udf", device, mount)
            try:
                run("cp", "-RPX", f"{src}/.", mount)
            finally:
                run("umount", mount)
        finally:
            run("hdiutil", "detach", device)


def listed_tree(root):
    folders, files, links = set(), {}, {}
    for path in root.rglob("*"):
        name = str(path.relative_to(root))
        if path.is_symlink():
            links[name] = os.readlink(path)
        elif path.is_dir():
            folders.add(name)
        else:
            files[name] = path.read_bytes()
    return folders, files, links


def mounted(folder):
    """Read the newfs_udf images back through a fresh read-only mount.

    libudfread 1.1.2 cannot follow the UDF 2.50 metadata partition that
    the macOS driver writes, so the UDF 2.50 and 2.60 images are checked
    with the system driver from a new attachment instead.
    """
    want_folders, want_files = expected(link=True)
    target = want_files.pop(LINK[0])
    for image in sorted(folder.glob("newfs-udf2[56]0.img")):
        device = attach(image, "-readonly")
        with tempfile.TemporaryDirectory() as work:
            mount = Path(work) / "mount"
            mount.mkdir()
            try:
                run("mount", "-t", "udf", "-r", device, mount)
                try:
                    folders, files, links = listed_tree(mount)
                finally:
                    run("umount", mount)
            finally:
                run("hdiutil", "detach", device)
        assert folders == want_folders, folders ^ want_folders
        assert links == {LINK[0]: target}, links
        assert files == want_files, set(files) ^ set(want_files)
        print(image.name, image.stat().st_size,
              hashlib.sha256(image.read_bytes()).hexdigest(), "macOS udf.kext")


def listed_bsdtar(image, target):
    target.mkdir()
    # Joliet names are UTF-16; bsdtar needs a UTF-8 locale to write them.
    run("bsdtar", "-xf", image, "-C", target, env=dict(os.environ, LC_ALL="C.UTF-8"))
    return listed_tree(target)


def listed_udf(image, target):
    target.mkdir()
    lines = run(HERE / "udfls", image, target, capture_output=True,
                text=True).stdout.splitlines()
    folders, files = set(), {}
    for line in lines[1:]:
        kind, rest = line.split(" ", 1)
        if kind == "d":
            folders.add(rest)
        else:
            size, name = rest.split(" ", 1)
            files[name] = (target / name).read_bytes()
            assert len(files[name]) == int(size)
    return folders, files, {}


def check(folder):
    names = sorted(p for p in folder.iterdir() if re.search(r"\.(iso|img)$", p.name)
                   and not re.match(r"newfs-udf2[56]0", p.name))
    run("cc", "-O2", "-o", HERE / "udfls", HERE / "udfls.c", "-ludfread")
    for image in names:
        with tempfile.TemporaryDirectory() as work:
            udf = "udf" in image.name
            reader = listed_udf if udf else listed_bsdtar
            folders, files, links = reader(image, Path(work) / "out")
            want_folders, want_files = expected(link=image.name != "plain.iso")
            if image.name == "zisofs.iso":
                # bsdtar decodes the zisofs blocks.
                assert folders == {"Data"} and not links, (folders, links)
                assert files == compressed(), set(files)
            elif image.name == "plain.iso":
                # Level 1 names, as bsdtar shows them without extensions.
                assert len(files) == len(want_files), files.keys()
                assert sorted(files.values()) == sorted(want_files.values())
            else:
                # libudfread lists a symbolic link as a file holding its
                # UDF path components; bsdtar recreates the link.
                target = want_files.pop(LINK[0])
                if udf:
                    assert LINK[0] in files
                    files.pop(LINK[0])
                elif LINK[0] in links:
                    assert links.pop(LINK[0]) == target
                else:
                    # hdiutil records a symbolic-link mode in PX but no SL
                    # entry; the target path is the file's data. bsdtar
                    # writes such an item as an empty file.
                    assert files.pop(LINK[0]) == b""
                assert folders == want_folders, folders ^ want_folders
                assert files == want_files, set(files) ^ set(want_files)
            print(image.name, image.stat().st_size,
                  hashlib.sha256(image.read_bytes()).hexdigest(),
                  "libudfread" if udf else "bsdtar")


def hybrid(out, work):
    """An image with ISO 9660, Joliet and HFS+ from macOS. Its directory of 60
    files fills more than one sector, where hdiutil pads the records."""
    src = work / "Station"
    (src / "Many").mkdir(parents=True)
    (src / "Docs/Много").mkdir(parents=True)
    (src / "Guide.txt").write_text("Read the field notes.\n")
    (src / "Docs/Много/élève.txt").write_text("Blue notes.\n")
    (src / "link").symlink_to("Guide.txt")
    for n in range(60):
        (src / f"Many/file number {n:05}.txt").write_text(f"file {n}\n")
    for path in [*src.rglob("*"), src]:
        os.utime(path, (1767225600, 1767225600), follow_symlinks=False)
    run("hdiutil", "makehybrid", "-quiet", "-iso", "-joliet", "-hfs",
        "-default-volume-name", "STATION", "-o", out / "hdiutil-hybrid.iso", src)


def extracted(image, target):
    """The tree as xorriso reads it, without the folder for moved ones, which
    it shows in both places."""
    subprocess.run(["xorriso", "-osirrox", "on:auto_chmod_on", "-indev", image, "-extract", "/",
                    target], check=True, stderr=subprocess.DEVNULL)
    folders, files, links = listed_tree(target)
    files = {name: data for name, data in files.items() if "rr_moved" not in name}
    return {name for name in folders if "rr_moved" not in name}, files, links


def writers(out, work):
    src = work / "Files"
    tree(src)
    env = dict(os.environ, SOURCE_DATE_EPOCH=str(STAMP), LC_ALL="C.UTF-8")
    # libarchive gives files without data the block -16.
    run("bsdtar", "-c", "--format", "iso9660", "--uid", "0", "--gid", "0", "--options",
        "volume-id=BSDTAR", "-f", out / "bsdtar.iso", "-C", src, ".", env=env)
    # makefs calls its folder for moved ones ".rr_moved" and does not mark them.
    run("/usr/sbin/makefs", "-t", "cd9660", "-T", str(STAMP), "-o", "rockridge,label=MAKEFS",
        out / "makefs.iso", src, env=env)
    run("genisoimage", "-quiet", "-hfs", "-R", "-V", "MACPC", "-o", out / "mac-pc.iso", src, env=env)
    # A session that is to be written at sector 1000 of a disc.
    run("genisoimage", "-quiet", "-R", "-J", "-joliet-long", "-C", "0,1000", "-V", "SESSION",
        "-o", out / "later-session.iso", src, env=env)
    folders, files = expected(link=True)
    target = files.pop(LINK[0])
    for name in ("bsdtar.iso", "makefs.iso", "mac-pc.iso"):
        assert extracted(out / name, work / name) == (folders, files, {LINK[0]: target}), name
    for name, data in files.items():
        # isoinfo does not follow the link to a moved folder.
        if name.startswith("A/"):
            continue
        found = run("isoinfo", "-N", "1000", "-R", "-i", out / "later-session.iso",
                    "-x", f"/{name}", capture_output=True).stdout
        assert found == data, name
    packed = work / "Compressed"
    for name, data in compressed().items():
        (packed / name).parent.mkdir(parents=True, exist_ok=True)
        (packed / name).write_bytes(data)
    run("xorriso", "-zisofs", "version_2=on:block_size=64k", "-outdev", out / "zisofs2.iso",
        "-volid", "ZISOFS2", "-map", packed, "/", "-set_filter_r", "--zisofs", "/", "--",
        "-commit", env=env)
    assert extracted(out / "zisofs2.iso", work / "zisofs2") == ({"Data"}, compressed(), {})
    # A bridge disc with compressed files, which UDF shows as they are stored.
    run("mkzftree", packed, work / "Stored")
    (work / "Stored/Plain.txt").write_bytes(b"Not compressed.\n" * 200)
    for path in (work / "Stored").rglob("*"):
        os.utime(path, (STAMP, STAMP))
    run("genisoimage", "-quiet", "-R", "-z", "-udf", "-V", "BOTH", "-o",
        out / "bridge-zisofs.iso", work / "Stored", env=env)
    folders, files, links = extracted(out / "bridge-zisofs.iso", work / "bridge")
    assert files.pop("Plain.txt") == b"Not compressed.\n" * 200
    assert files == compressed()
    old = os.fsencode(work / "Old")
    os.makedirs(os.path.join(old, "Письма".encode("koi8-r")))
    names = ["Письма/Привет.txt", "Readme.txt"]
    for name in names:
        path = os.path.join(old, name.encode("koi8-r"))
        with open(path, "wb") as file:
            file.write(name.encode())
        os.utime(path, (STAMP, STAMP))
    run("genisoimage", "-quiet", "-R", "-input-charset", "iso8859-1", "-output-charset",
        "iso8859-1", "-V", "KOI8", "-o", out / "koi8.iso", old, env=dict(env, LC_ALL="C"))
    found = run("isoinfo", "-R", "-f", "-i", out / "koi8.iso", capture_output=True,
                env=dict(env, LC_ALL="C")).stdout
    assert all(b"/" + name.encode("koi8-r") + b"\n" in found for name in names), found
    for image in sorted(out.glob("*.iso")):
        print(image.name, image.stat().st_size, hashlib.sha256(image.read_bytes()).hexdigest())


MODES = {"Plain.txt": 0o644, "Fixed.txt": 0o444, "Run.sh": 0o755, "Own.txt": 0o600,
         "Special": 0o4755, "Shared": 0o2775}


def modes(out, work):
    src = work / "Modes"
    for name, mode in MODES.items():
        path = src / name
        path.parent.mkdir(parents=True, exist_ok=True)
        if name == "Shared":
            path.mkdir()
        else:
            path.write_text(f"{name}\n")
        path.chmod(mode)
        os.utime(path, (STAMP, STAMP))
    src.chmod(0o755)
    os.utime(src, (STAMP, STAMP))
    if os.uname().sysname == "Darwin":
        image = out / "modes-hdiutil-udf.iso"
        run("hdiutil", "makehybrid", "-quiet", "-udf", "-udf-volume-name", "MODES", "-o", image, src)
        mount = work / "mount"
        mount.mkdir()
        run("hdiutil", "attach", "-quiet", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint",
            mount, image)
        try:
            found = {path.name: oct(path.stat().st_mode & 0o7777) for path in mount.iterdir()}
        finally:
            run("hdiutil", "detach", "-quiet", mount)
        print(image.name, "mounted", dict(sorted(found.items())))
        return
    for name, options in {"modes": ["-R"], "modes-disc": ["-r"], "modes-disc-udf": ["-r", "-udf"]}.items():
        image = out / f"{name}.iso"
        run("genisoimage", "-quiet", *options, "-V", "MODES", "-o", image, src)
        for tool in ("bsdtar", "7z"):
            target = work / f"{name}-{tool}"
            target.mkdir()
            if tool == "bsdtar":
                run("bsdtar", "-xf", image, "-C", target)
            else:
                run("7z", "x", "-bd", "-y", f"-o{target}", image, stdout=subprocess.DEVNULL)
            found = {path.name: oct(path.stat().st_mode & 0o7777) for path in target.iterdir()}
            print(image.name, tool, dict(sorted(found.items())))


def pack(folder):
    """Compress each image to tests/fixtures/disk/optical-NAME.gz."""
    target = HERE.parents[1] / "tests" / "fixtures" / "disk"
    for image in sorted(folder.glob("*.i[sm][og]")):
        packed = target / f"optical-{image.name}.gz"
        with open(image, "rb") as f, gzip.GzipFile(packed, "wb", mtime=0) as g:
            shutil.copyfileobj(f, g)
        print(packed.name, packed.stat().st_size)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["linux", "macos", "hybrid", "writers", "modes",
                                           "check", "mounted", "pack"])
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    args.folder.mkdir(parents=True, exist_ok=True)
    if args.action in ("check", "mounted", "pack"):
        {"check": check, "mounted": mounted, "pack": pack}[args.action](args.folder)
        return
    with tempfile.TemporaryDirectory() as work:
        make = {"linux": linux, "macos": macos, "hybrid": hybrid, "writers": writers,
                "modes": modes}
        make[args.action](args.folder, Path(work))


if __name__ == "__main__":
    main()
