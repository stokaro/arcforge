#!/usr/bin/env python3
"""Generate the package reference corpus: AR, CPIO, DEB, RPM, XAR and PKG (#85).

Every archive is written by the format's own tools and read back by them;
ArcForge is never used. No single system has all the tools, so the script
runs once on each of three and joins the parts:

    debian   GNU ar, GNU cpio, dpkg-deb, rpmbuild 4.x, bsdtar
    fedora   rpmbuild 6.x (package format 6), rpmsign, xar, and one public
             package of 1999 in RPM format 3
    macos    Apple ar, ditto, xar, pkgbuild, productbuild

    python3 -I generate_package_fixtures.py debian > debian.part
    python3 -I generate_package_fixtures.py fedora rootfiles-5.2-5.noarch.rpm > fedora.part
    python3 -I generate_package_fixtures.py macos fedora.part > macos.part
    python3 -I generate_package_fixtures.py join *.part \\
        > tests/fixtures/package-corpus.txt

Run the first two as root in throwaway containers, as docs/packages.md
records, so that owners and devices are stored. Nothing is installed: the
tools only build and extract files in temporary folders. Lines of a part:

    # tool <name>: <version line>
    # expect <fixture> <kind> <mode> <size> <sha256> <json path> <json target>
    # expect-as <fixture> <fixture with the same members>
    <fixture> <format> <hex>

`expect` lines are what the format's own reader made of the archive. <format>
is the format record the archive opens as when nothing is chosen.
"""

import hashlib
import json
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import zlib

FIXED_TIME = 1_700_000_000
NAME = "arcforge-fixture"
SHARE = f"usr/share/{NAME}"
LONG = "a-file-name-that-is-longer-than-the-sixteen-bytes-of-an-ar-header.txt"

README = b"ArcForge package fixture\nWritten by the format's own tools, never by ArcForge.\n"
DATA = b"".join(hashlib.sha256(b"arcforge %d" % i).digest() for i in range(24))
FILES = {
    f"usr/bin/{NAME}": (b"#!/bin/sh\necho fixture\n", 0o755),
    f"etc/{NAME}.conf": (b"setting=1\n", 0o640),
    f"{SHARE}/README.txt": (README, 0o644),
    f"{SHARE}/Empty.txt": (b"", 0o644),
    f"{SHARE}/data.bin": (DATA, 0o600),
    f"{SHARE}/Привет.txt": ("Привет из пакета.\n".encode(), 0o644),
}
DIRECTORIES = ["etc", "usr", "usr/bin", "usr/share", SHARE]
SYMLINK = (f"usr/bin/{NAME}-link", NAME)
HARD_LINK = (f"{SHARE}/README-hard.txt", f"{SHARE}/README.txt")

# Red Hat Linux 6.2's public-domain rootfiles package, written by RPM 2.92:
# https://legacy.redhat.com/pub/redhat/linux/6.2/en/os/i386/RedHat/RPMS/
V3_SHA256 = "430a8d97d0e9ba83942da9b414bbf2b4c293f26f499a684ada9a4b76c0a4692b"

# A script that must never run: it would leave a file behind.
SCRIPT = "#!/bin/sh\n# {name}\ntouch /tmp/arcforge-fixture-script-ran\n"

tools = []
rows = []
expected = []


def run(command, ignored=(), **options):
    """Run a tool and return its output; its failure fails the script."""
    result = subprocess.run(
        command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False, **options
    )
    if result.returncode not in (0, *ignored):
        sys.exit(f"{command}: {result.stderr.decode(errors='replace')}")
    return result.stdout


def tool(name, command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    tools.append(f"# tool {name}: {result.stdout.decode(errors='replace').strip().splitlines()[0]}")


def build_tree(root, hard_link=True, symlink=True):
    for directory in DIRECTORIES:
        os.makedirs(os.path.join(root, directory), exist_ok=True)
    for path, (data, mode) in FILES.items():
        with open(os.path.join(root, path), "wb") as handle:
            handle.write(data)
        os.chmod(os.path.join(root, path), mode)
    if symlink:
        os.symlink(SYMLINK[1], os.path.join(root, SYMLINK[0]))
    if hard_link:
        os.link(os.path.join(root, HARD_LINK[1]), os.path.join(root, HARD_LINK[0]))
    set_times(root)


def set_times(root):
    """One modification time everywhere, folders after what is in them."""
    for top, directories, files in os.walk(root, topdown=False):
        for name in files + directories:
            os.utime(os.path.join(top, name), (FIXED_TIME, FIXED_TIME), follow_symlinks=False)
    os.utime(root, (FIXED_TIME, FIXED_TIME))


def listing(root):
    """The paths below root, as a package lists them: sorted, folders first."""
    found = []
    for top, directories, files in os.walk(root):
        directories.sort()
        for name in sorted(directories + files):
            found.append(os.path.relpath(os.path.join(top, name), root))
    return sorted(found)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def expect(fixture, kind, mode, data, path, target=""):
    size, check = ("-", "-") if data is None else (len(data), digest(data))
    permissions = "-" if mode is None else f"{mode:04o}"
    expected.append(
        f"# expect {fixture} {kind} {permissions} {size} {check} "
        f"{json.dumps(path, ensure_ascii=False)} {json.dumps(target, ensure_ascii=False)}"
    )


def expect_tree(fixture, root, prefix=""):
    """What a tool extracted into root."""
    for path in listing(root):
        full = os.path.join(root, path)
        facts = os.lstat(full)
        mode = stat.S_IMODE(facts.st_mode)
        name = prefix + path
        if stat.S_ISLNK(facts.st_mode):
            expect(fixture, "symlink", None, None, name, os.readlink(full))
        elif stat.S_ISDIR(facts.st_mode):
            expect(fixture, "directory", mode, None, name)
        elif stat.S_ISREG(facts.st_mode):
            with open(full, "rb") as handle:
                expect(fixture, "file", mode, handle.read(), name)
        else:
            expect(fixture, "special", mode, None, name)


def add(fixture, record, path):
    with open(path, "rb") as handle:
        rows.append(f"{fixture} {record} {handle.read().hex()}")


def folder(work, name):
    path = os.path.join(work, name)
    os.makedirs(path)
    return path


def ar_members(work, ar):
    source = folder(work, f"ar-{os.path.basename(ar)}-input")
    members = {"short.txt": b"short\n", "odd.txt": b"odd length\n\n\n", LONG: README}
    for name, data in members.items():
        with open(os.path.join(source, name), "wb") as handle:
            handle.write(data)
        os.chmod(os.path.join(source, name), 0o644)
    set_times(source)
    return source, members


def ar_archive(work, fixture, command, names, source, reader):
    path = os.path.join(work, fixture)
    run([*command, path, *names], cwd=source)
    target = folder(work, f"{fixture}-out")
    run([reader, "x", path], cwd=target)
    expect_tree(fixture, target)
    add(fixture, "ar", path)
    return path


def debian(work):
    environment = dict(os.environ, LC_ALL="C.UTF-8", SOURCE_DATE_EPOCH=str(FIXED_TIME))
    os.environ.update(environment)
    tool("gnu-ar", ["ar", "--version"])
    tool("gnu-cpio", ["cpio", "--version"])
    tool("dpkg-deb", ["dpkg-deb", "--version"])
    tool("rpmbuild-4", ["rpmbuild", "--version"])
    tool("bsdtar", ["bsdtar", "--version"])
    tool("xz", ["xz", "--version"])
    tool("zstd", ["zstd", "--version"])

    # AR.
    source, _ = ar_members(work, "gnu")
    ar_archive(work, "common.a", ["ar", "rcD"], ["short.txt", "odd.txt"], source, "ar")
    ar_archive(work, "gnu-long.a", ["ar", "rcU"], ["short.txt", LONG, "odd.txt"], source, "ar")
    # GNU ar p reads the original files through the thin archive.
    run(["ar", "rcTD", "thin.a", "short.txt", "odd.txt"], cwd=source)
    add("thin.a", "ar", os.path.join(source, "thin.a"))
    for name in ("odd.txt", "short.txt"):
        expect("thin.a", "file", 0o644, run(["ar", "p", "thin.a", name], cwd=source), name)
    with open(os.path.join(source, "symbol.s"), "w") as handle:
        handle.write(".globl arcforge_symbol\narcforge_symbol:\n.byte 1\n")
    run(["as", "-o", "symbol.o", "symbol.s"], cwd=source)
    # The same member name twice: `ar q` appends without replacing.
    path = os.path.join(work, "gnu-symbols-duplicate.a")
    run(["ar", "qcD", path, "symbol.o", "short.txt"], cwd=source)
    with open(os.path.join(source, "short.txt"), "wb") as handle:
        handle.write(b"the second member of this name\n")
    run(["ar", "qD", path, "short.txt"], cwd=source)
    run(["ranlib", "-D", path])
    for count, name in [("1", "symbol.o"), ("1", "short.txt"), ("2", "short.txt")]:
        target = folder(work, f"duplicate-{name}-{count}")
        run(["ar", "xN", count, path, name], cwd=target)
        with open(os.path.join(target, name), "rb") as handle:
            expect("gnu-symbols-duplicate.a", "file", 0o644, handle.read(), name)
    add("gnu-symbols-duplicate.a", "ar", path)
    # bsdtar writes 4.4BSD names: the name is the first bytes of the data.
    path = os.path.join(work, "bsd-long.a")
    run(["bsdtar", "--format=arbsd", "--uid", "0", "--gid", "0", "-cf", path, "odd.txt", LONG], cwd=source)
    target = folder(work, "bsd-long-out")
    run(["bsdtar", "-xpf", path, "-C", target])
    expect_tree("bsd-long.a", target)
    add("bsd-long.a", "ar", path)

    # CPIO.
    tree = folder(work, "cpio-input")
    build_tree(tree)
    os.mkfifo(os.path.join(tree, "etc/fixture-pipe"), 0o644)
    os.mknod(os.path.join(tree, "etc/fixture-null"), stat.S_IFCHR | 0o644, os.makedev(1, 3))
    set_times(tree)
    names = "".join(f"{name}\0" for name in [".", *listing(tree)]).encode()
    archives = {}
    for layout in ("newc", "crc", "odc", "bin"):
        fixture = f"{layout}.cpio"
        path = os.path.join(work, fixture)
        data = run(["cpio", "-0", "-o", "--quiet", "--reproducible", "-R", "0:0", "-H", layout],
                   cwd=tree, input=names)
        with open(path, "wb") as handle:
            handle.write(data)
        archives[layout] = path
    # GNU cpio reads the old binary layout of the other byte order and does
    # not write it: swap the bytes of each header of its own archive.
    with open(archives["bin"], "rb") as handle:
        data = bytearray(handle.read())
    at = 0
    while True:
        header = struct.unpack_from("<13H", data, at)
        name_size, size = header[10], header[11] << 16 | header[12]
        name = bytes(data[at + 26 : at + 25 + name_size])
        struct.pack_into(">13H", data, at, *header)
        at += 26 + name_size + name_size % 2 + size + size % 2
        if name == b"TRAILER!!!":
            break
    archives["bin-swapped"] = os.path.join(work, "bin-swapped.cpio")
    with open(archives["bin-swapped"], "wb") as handle:
        handle.write(data)
    compressors = {
        "gz": ["gzip", "-9nc"], "bz2": ["bzip2", "-9c"], "xz": ["xz", "-6c", "-T1"],
        "lzma": ["xz", "--format=lzma", "-6c"], "zst": ["zstd", "-19", "-c", "-q"],
    }
    for suffix, command in compressors.items():
        path = os.path.join(work, f"newc.cpio.{suffix}")
        with open(path, "wb") as handle:
            handle.write(run([*command, archives["newc"]]))
    for layout, path in archives.items():
        fixture = os.path.basename(path)
        target = folder(work, f"{fixture}-out")
        with open(path, "rb") as handle:
            run(["cpio", "-idm", "--quiet"], cwd=target, stdin=handle)
        expect_tree(fixture, target)
        add(fixture, "cpio", path)
        if layout == "newc":
            for suffix in compressors:
                compressed = f"newc.cpio.{suffix}"
                expect_tree(compressed, target)
                add(compressed, "cpio", os.path.join(work, compressed))

    # DEB.
    package = folder(work, "deb-input")
    build_tree(package)
    control = folder(package, "DEBIAN")
    with open(os.path.join(control, "control"), "w", encoding="utf-8") as handle:
        handle.write(
            f"Package: {NAME}\nVersion: 1:1.2.3-4\nArchitecture: all\n"
            "Maintainer: ArcForge Fixtures <fixtures@example.invalid>\n"
            "Installed-Size: 12\nDepends: libc6 (>= 2.36)\nSection: misc\nPriority: optional\n"
            "Homepage: https://example.invalid/fixture\n"
            "Description: package for reader tests\n"
            " The second line of the description.\n .\n Привет.\n"
        )
    with open(os.path.join(control, "conffiles"), "w") as handle:
        handle.write(f"/etc/{NAME}.conf\n")
    with open(os.path.join(control, "md5sums"), "w", encoding="utf-8") as handle:
        for path in sorted(FILES):
            handle.write(f"{hashlib.md5(FILES[path][0]).hexdigest()}  {path}\n")
    for name in ("control", "conffiles", "md5sums"):
        os.chmod(os.path.join(control, name), 0o644)
    for name in ("postinst", "prerm"):
        with open(os.path.join(control, name), "w") as handle:
            handle.write(SCRIPT.format(name=name))
        os.chmod(os.path.join(control, name), 0o755)
    set_times(package)
    debs = {
        "xz.deb": ["-Zxz"], "gzip.deb": ["-Zgzip"], "zstd.deb": ["-Zzstd"],
        "stored.deb": ["-Znone", "--uniform-compression"],
        "old-format.deb": ["--deb-format=0.939000", "-Zgzip"],
    }
    paths = {}
    for fixture, options in debs.items():
        paths[fixture] = os.path.join(work, fixture)
        run(["dpkg-deb", "--root-owner-group", *options, "-b", package, paths[fixture]])
    # dpkg-deb no longer writes bzip2 and lzma members and still reads them,
    # and a _gpgorigin member is how debsigs stores a signature.
    parts = folder(work, "deb-parts")
    run(["ar", "x", paths["stored.deb"]], cwd=parts)
    run(["bzip2", "-9k", "data.tar"], cwd=parts)
    run(["xz", "--format=lzma", "-6k", "data.tar"], cwd=parts)
    run(["gzip", "-9nk", "control.tar"], cwd=parts)
    with open(os.path.join(parts, "_gpgorigin"), "wb") as handle:
        handle.write(b"not a real signature: this file tests that one is shown, not checked\n")
    for fixture, members in {
        "bzip2.deb": ["debian-binary", "control.tar.gz", "data.tar.bz2"],
        "lzma-signed.deb": ["debian-binary", "control.tar.gz", "data.tar.lzma", "_gpgorigin"],
    }.items():
        paths[fixture] = os.path.join(work, fixture)
        run(["ar", "rcDS", paths[fixture], *members], cwd=parts)
    for fixture, path in paths.items():
        target = os.path.join(work, f"{fixture}-out")
        run(["dpkg-deb", "-R", path, target])
        data_control = os.path.join(work, f"{fixture}-control")
        shutil.move(os.path.join(target, "DEBIAN"), data_control)
        expect_tree(fixture, data_control, "Package Data/")
        expect_tree(fixture, target)
        add(fixture, "deb", path)

    # libarchive writes the two XAR encodings that the xar tools of today
    # are built without.
    tree = folder(work, "xar-input")
    build_tree(tree)
    for encoding in ("lzma", "xz"):
        fixture = f"libarchive-{encoding}.xar"
        path = os.path.join(work, fixture)
        run(["bsdtar", "--format=xar", "--options", f"xar:compression={encoding}", "-cf", path,
             *sorted(os.listdir(tree))], cwd=tree)
        target = folder(work, f"{fixture}-out")
        run(["bsdtar", "-xpf", path, "-C", target])
        expect_tree(fixture, target)
        add(fixture, "xar", path)

    rpms(work, {
        "v4-xz.rpm": ("w2.xzdio", []), "v4-gzip.rpm": ("w9.gzdio", []),
        "v4-bzip2.rpm": ("w9.bzdio", []), "v4-lzma.rpm": ("w2.lzdio", []),
        "v4-zstd.rpm": ("w9.zstdio", []), "v4-stored.rpm": ("w.ufdio", []),
    })


def sign(work, path):
    """Sign with a key made for this and thrown away: nothing trusts it."""
    home = folder(work, "gnupg")
    os.chmod(home, 0o700)
    os.environ["GNUPGHOME"] = home
    run(["gpg", "--batch", "--passphrase", "", "--quick-generate-key", "ArcForge Fixtures", "ed25519"])
    run(["rpmsign", "--define", "_openpgp_sign_id ArcForge Fixtures",
         "--define", "_gpg_name ArcForge Fixtures", "--addsign", path])


def rpms(work, payloads, signed=()):
    source = folder(work, "rpm-input")
    build_tree(source)
    spec = os.path.join(work, "fixture.spec")
    files = [f"%dir /{SHARE}", f"/{SHARE}/*", f"/{SYMLINK[0]}", f"/usr/bin/{NAME}",
             f"%config(noreplace) %attr(0640,root,root) /etc/{NAME}.conf",
             f"%ghost /{SHARE}/ghost.log"]
    with open(spec, "w", encoding="utf-8") as handle:
        handle.write(
            f"Name: {NAME}\nEpoch: 1\nVersion: 1.2.3\nRelease: 4\nSummary: Package for reader tests\n"
            "License: MIT\nURL: https://example.invalid/fixture\nVendor: ArcForge Fixtures\n"
            "Packager: ArcForge Fixtures <fixtures@example.invalid>\nGroup: Development/Tools\n"
            "BuildArch: noarch\nAutoReqProv: no\nRequires: bash\n\n"
            "%description\nThe first line of the description.\nПривет.\n\n"
            "%install\nmkdir -p %{buildroot}\n"
            f"cp -a {source}/. %{{buildroot}}/\ntouch %{{buildroot}}/{SHARE}/ghost.log\n\n"
            f"%post\n# post\ntouch /tmp/arcforge-fixture-script-ran\n\n"
            f"%preun -p <lua>\nprint('preun')\n\n%postun -p /sbin/ldconfig\n\n"
            f"%files\n" + "\n".join(files) + "\n"
        )
    for fixture, (payload, extra) in payloads.items():
        output = os.path.join(work, f"{fixture}-rpms")
        run(["rpmbuild", "-bb", "--define", f"_topdir {work}/{fixture}-top",
             "--define", f"_rpmdir {output}", "--define", f"_binary_payload {payload}",
             "--define", f"_source_payload {payload}", "--define", "_buildhost fixtures.invalid",
             "--define", "use_source_date_epoch_as_buildtime 1",
             "--define", "clamp_mtime_to_source_date_epoch 1",
             "--define", "__os_install_post %{nil}",
             "--define", "_build_id_links none", *extra, spec])
        [path] = [os.path.join(top, name) for top, _, names in os.walk(output) for name in names]
        if fixture in signed:
            sign(work, path)
        expect_rpm(work, fixture, path)
        add(fixture, "rpm", path)


def expect_rpm(work, fixture, path):
    target = folder(work, f"{fixture}-out")
    payload = run(["rpm2cpio", path])
    run(["cpio", "-idm", "--quiet", "--no-absolute-filenames"], cwd=target, input=payload)
    # The folders cpio made for paths whose folder the package does not own.
    owned = {line.split(" ", 1)[1].lstrip("/"): line.split(" ", 1)[0]
             for line in run(["rpm", "-qp", "--nosignature", "--qf",
                              "[%{FILEFLAGS:fflags}| %{FILENAMES}\n]", path]).decode().splitlines()}
    for name in listing(target):
        if name not in owned:
            continue
        full = os.path.join(target, name)
        facts = os.lstat(full)
        mode = stat.S_IMODE(facts.st_mode)
        if stat.S_ISLNK(facts.st_mode):
            expect(fixture, "symlink", None, None, name, os.readlink(full))
        elif stat.S_ISDIR(facts.st_mode):
            expect(fixture, "directory", mode, None, name)
        else:
            with open(full, "rb") as handle:
                expect(fixture, "file", mode, handle.read(), name)


def fedora(work):
    os.environ.update(LC_ALL="C.UTF-8", SOURCE_DATE_EPOCH=str(FIXED_TIME))
    tool("rpmbuild-6", ["rpmbuild", "--version"])
    tool("xar", ["xar", "--version"])
    six = ["--define", "_rpmformat 6"]
    rpms(work, {"v6-zstd.rpm": ("w9.zstdio", six), "v6-gzip-signed.rpm": ("w9.gzdio", six)},
         signed=("v6-gzip-signed.rpm",))
    old = sys.argv[2]
    with open(old, "rb") as handle:
        if digest(handle.read()) != V3_SHA256:
            sys.exit(f"{old} is not the package this corpus names")
    tools.append("# tool rpm-2: RPM 2.92, rootfiles-5.2-5 of Red Hat Linux 6.2")
    expect_rpm(work, "v3-rootfiles.rpm", old)
    add("v3-rootfiles.rpm", "rpm", old)
    tree = folder(work, "xar-input")
    build_tree(tree)
    for fixture, options in {
        "stored.xar": ["--compression=none"],
        "gzip-sha256.xar": ["--compression=gzip", "--toc-cksum", "sha256", "--file-cksum", "sha256"],
        "bzip2-sha512.xar": ["--compression=bzip2", "--toc-cksum", "sha512", "--file-cksum", "sha512"],
    }.items():
        xar_archive(work, fixture, options, tree)


def xar_archive(work, fixture, options, tree):
    path = os.path.join(work, fixture)
    run(["xar", "-cf", path, "--distribution", *options, *sorted(os.listdir(tree))], cwd=tree)
    add(fixture, "xar", path)
    return path


def read_xar(work, fixture, path):
    """Apple's xar reads every XAR: the one of Linux does not extract the
    names that it writes in Base64 itself."""
    target = folder(work, f"{fixture}-out")
    run(["/usr/bin/xar", "-xf", path, "-C", target])
    expect_tree(fixture, target)


def read_foreign_xars(work, part):
    with open(part, encoding="utf-8") as handle:
        for line in handle:
            if line.startswith("#") or line.split(" ")[1] != "xar":
                continue
            fixture, _, data = line.split()
            path = os.path.join(work, fixture)
            with open(path, "wb") as output:
                output.write(bytes.fromhex(data))
            read_xar(work, fixture, path)


def without_account(path):
    """Replace the account that ran pkgbuild in the table of contents.

    The table records who owned the parts while the package was built. The
    heap starts with the table's SHA-1 digest, so that changes with it;
    nothing else in the heap moves. pkgutil reads the result below."""
    with open(path, "rb") as handle:
        data = handle.read()
    header_size = struct.unpack_from(">H", data, 4)[0]
    stored, _, algorithm = struct.unpack_from(">QQI", data, 8)
    if algorithm != 1:
        sys.exit(f"{path}: expected a SHA-1 table checksum")
    table = zlib.decompress(data[header_size : header_size + stored]).decode()
    for field, value in (("user", "root"), ("uid", "0"), ("group", "wheel"), ("gid", "0")):
        table = re.sub(f"<{field}>[^<]*</{field}>", f"<{field}>{value}</{field}>", table)
    packed = zlib.compress(table.encode(), 9)
    heap = hashlib.sha1(packed).digest() + data[header_size + stored + 20 :]
    header = data[:8] + struct.pack(">QQI", len(packed), len(table.encode()), 1) + data[28:header_size]
    with open(path, "wb") as handle:
        handle.write(header + packed + heap)


def macos(work):
    os.environ.update(LC_ALL="en_US.UTF-8", COPYFILE_DISABLE="1")
    system = run(["sw_vers", "-productVersion"]).decode().strip()
    for name in ("ar", "ditto", "pkgbuild", "productbuild"):
        tools.append(f"# tool apple-{name}: macOS {system}")
    tool("apple-xar", ["/usr/bin/xar", "--version"])
    source, _ = ar_members(work, "apple")
    with open(os.path.join(source, "symbol.c"), "w") as handle:
        handle.write("int arcforge_symbol(void) { return 1; }\n")
    run(["cc", "-c", "-o", "a-long-object-name.o", "symbol.c"], cwd=source)
    ar_archive(work, "apple-symbols.a", ["/usr/bin/ar", "rc"], ["a-long-object-name.o", LONG],
               source, "/usr/bin/ar")
    tree = folder(work, "mac-input")
    build_tree(tree)
    run(["xattr", "-cr", tree])
    path = os.path.join(work, "ditto.cpgz")
    run(["ditto", "-c", "-z", "--norsrc", "--noextattr", "--noacl", tree, path])
    target = folder(work, "ditto-out")
    run(["ditto", "-x", "-z", path, target])
    expect_tree("ditto.cpgz", target)
    add("ditto.cpgz", "cpio", path)
    read_xar(work, "apple-gzip.xar",
             xar_archive(work, "apple-gzip.xar", ["--compression=gzip"], tree))
    read_foreign_xars(work, sys.argv[2])

    scripts = folder(work, "pkg-scripts")
    for name in ("preinstall", "postinstall"):
        with open(os.path.join(scripts, name), "w") as handle:
            handle.write(SCRIPT.format(name=name))
        os.chmod(os.path.join(scripts, name), 0o755)
    set_times(scripts)
    component = os.path.join(work, "component.pkg")
    run(["pkgbuild", "--root", tree, "--identifier", "invalid.example.fixture", "--version", "1.2.3",
         "--install-location", "/opt/fixture", "--scripts", scripts, component])
    # The newer payload: XZ blocks in pbzx, which needs macOS 10.10 to install.
    newer = os.path.join(work, "component-pbzx.pkg")
    run(["pkgbuild", "--root", tree, "--identifier", "invalid.example.fixture", "--version", "1.2.3",
         "--compression", "latest", "--min-os-version", "10.15", newer])
    product = os.path.join(work, "product.pkg")
    run(["productbuild", "--package", component, "--identifier", "invalid.example.product",
         "--version", "2.0", product])
    for fixture, path in {"component.pkg": component, "component-pbzx.pkg": newer,
                          "product.pkg": product}.items():
        without_account(path)
        target = os.path.join(work, f"{fixture}-out")
        run(["pkgutil", "--expand-full", path, target])
        expect_tree(fixture, target)
        add(fixture, "pkg", path)


def join(parts):
    print("# Package reference corpus: AR, CPIO, DEB, RPM, XAR and PKG (#85).")
    print("# Regenerate with scripts/generate_package_fixtures.py; see docs/packages.md.")
    lines = []
    for part in parts:
        with open(part, encoding="utf-8") as handle:
            lines += handle.read().splitlines()
    print("\n".join(line for line in lines if line.startswith("# tool ")))
    # Fixtures with the same members share one list.
    members = {}
    for line in lines:
        if line.startswith("# expect "):
            _, _, fixture, facts = line.split(" ", 3)
            members.setdefault(fixture, []).append(facts)
    first = {}
    for fixture, facts in members.items():
        same = first.setdefault(tuple(facts), fixture)
        if same != fixture:
            print(f"# expect-as {fixture} {same}")
            continue
        for fact in facts:
            print(f"# expect {fixture} {fact}")
    print("\n".join(line for line in lines if not line.startswith("#")))


def main():
    stage = sys.argv[1] if len(sys.argv) > 1 else ""
    if stage == "join":
        join(sys.argv[2:])
        return
    stages = {"debian": debian, "fedora": fedora, "macos": macos}
    if stage not in stages:
        sys.exit(__doc__)
    os.umask(0o022)
    work = tempfile.mkdtemp(prefix="arcforge-packages-")
    try:
        stages[stage](work)
    finally:
        if "ARCFORGE_KEEP_WORK" in os.environ:
            print(work, file=sys.stderr)
        else:
            shutil.rmtree(work)
    for lines in (tools, expected, rows):
        if lines:
            print("\n".join(lines))


if __name__ == "__main__":
    main()
