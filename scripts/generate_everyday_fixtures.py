#!/usr/bin/env python3
"""Write the archives of tests/fixtures/everyday-corpus.txt.

They are small files that everyday programs write and that ArcForge did not
read: from pipes, with names in UTF-8 without a mark, with links, with data in
front or behind (#1109 to #1117). Each line of the output is

    <name> <zlib data as hexadecimal digits>

Run it on Debian 13 with zip, 7zip, libarchive-tools, tar, python3,
libarchive-zip-perl, fp-utils (chmcmd), cpio, xz-utils, squashfs-tools,
util-linux-extra (mkfs.cramfs), e2fsprogs, rpm, wimtools and a JDK:

    python3 -I scripts/generate_everyday_fixtures.py > tests/fixtures/everyday-corpus.txt
"""

import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

TIME = 1_700_000_000


def version(command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    lines = [line for line in result.stdout.decode(errors="replace").splitlines() if line.strip()]
    return next((line for line in lines if any(c.isdigit() for c in line)), "").strip()


class Work:
    def __init__(self):
        os.umask(0o022)
        self.folder = tempfile.mkdtemp()
        self.out = os.path.join(self.folder, "out")
        self.tree = os.path.join(self.folder, "tree")
        os.mkdir(self.out)
        os.mkdir(self.tree)

    def write(self, path, data):
        path = os.path.join(self.tree, path)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as file:
            file.write(data)
        os.chmod(path, 0o644)

    def settle(self):
        """Give everything one time, folders after what is in them."""
        for folder, folders, files in os.walk(self.tree, topdown=False):
            for name in files + folders:
                path = os.path.join(folder, name)
                os.utime(path, (TIME, TIME), follow_symlinks=False)

    def run(self, name, command):
        """Run a shell command in the tree, with the output file as $A."""
        path = os.path.join(self.out, name)
        environment = dict(os.environ, A=path, LC_ALL="C.UTF-8", TZ="UTC", SOURCE_DATE_EPOCH=str(TIME))
        subprocess.run(["bash", "-euc", command], cwd=self.tree, env=environment,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True)
        with open(path, "rb") as file:
            self.emit(name, file.read())

    def emit(self, name, data):
        print(name, zlib.compress(data, 9).hex())


def apple_double(name, value):
    """The file that macOS writes for one extended attribute of another file."""
    name = name.encode() + b"\0"
    data_at = 120 + (11 + len(name) + 3) // 4 * 4
    end = data_at + len(value)
    head = struct.pack(">II16sH", 0x00051607, 0x00020000, b"Mac OS X".ljust(16), 2)
    head += struct.pack(">III", 9, 50, end - 50) + struct.pack(">III", 2, end, 0)
    head += bytes(34) + b"ATTR" + struct.pack(">IIII", 0, end, data_at, len(value)) + bytes(12)
    head += struct.pack(">HH", 0, 1) + struct.pack(">IIHB", data_at, len(value), 0, len(name)) + name
    return head.ljust(data_at, b"\0") + value


def finder(files):
    """A ZIP as Compress in the Finder and `ditto -c -k --sequesterRsrc` of
    macOS 15 lay it out. The files are made up here, because macOS adds an
    attribute to each file that names the program that wrote it."""
    out, central = bytearray(), bytearray()
    for name, data in files:
        raw, folder = name.encode(), name.endswith("/")
        packer = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed = b"" if folder else packer.compress(data) + packer.flush()
        fixed = struct.pack("<HHHHH", 10 if folder else 20, 0 if folder else 8, 0 if folder else 8, 0xB1AA, 0x576E)
        sizes = struct.pack("<III", zlib.crc32(data), len(packed), len(data))
        times = struct.pack("<II", TIME, TIME)
        central += b"PK\x01\x02" + struct.pack("<H", 0x0315) + fixed + sizes
        central += struct.pack("<HHHHHII", len(raw), 12, 0, 0, 0, (0o40755 if folder else 0o100644) << 16 | 0x4000, len(out))
        central += raw + b"UX" + struct.pack("<H", 8) + times
        out += b"PK\x03\x04" + fixed + bytes(12) + struct.pack("<HH", len(raw), 16)
        out += raw + b"UX" + struct.pack("<H", 12) + times + struct.pack("<HH", 501, 20) + packed
        if not folder:
            out += b"PK\x07\x08" + sizes
    end = struct.pack("<HHHHIIH", 0, 0, len(files), len(files), len(central), len(out), 0)
    return bytes(out + central) + b"PK\x05\x06" + end


def pipes(work):
    """#1109: what is read from a pipe or a terminal has the type of a pipe."""
    work.run("zip-pipe.zip", "printf 'sql\\n' | zip -q $A -")
    work.run("7z-pipe-unnamed.zip", "printf 'sql\\n' | 7z a -si $A")
    work.run("7z-pipe-unnamed.7z", "printf 'sql\\n' | 7z a -si -t7z $A")
    work.run("7z-pipe.7z", "printf 'sql\\n' | 7z a -sidump.sql $A")
    os.mkfifo(os.path.join(work.tree, "real-pipe"))
    work.settle()
    work.run("bsdtar-real-pipe.7z", "bsdtar --format=7zip -cf $A a.txt real-pipe")
    os.unlink(os.path.join(work.tree, "real-pipe"))


def names(work):
    """#1110: names in UTF-8 without the flag that says so."""
    work.write("n/\u00e9t\u00e9.txt", b"summer\n")
    work.write("n/\u65e5\u672c\u8a9e.txt", b"Japanese\n")
    work.settle()
    work.run("zip-utf8.zip", "cd n; zip -q $A *")
    work.run("perl-utf8.zip", "cd n; perl -MArchive::Zip -e "
             "'my $z = Archive::Zip->new; $z->addFile($_) for @ARGV; $z->writeToFileNamed($ENV{A})' *")
    shutil.rmtree(os.path.join(work.tree, "n"))
    note = apple_double("com.example.note", b"invented")
    work.emit("finder.zip", finder([
        ("\u0424\u043e\u0442\u043e/", b""),
        ("\u0424\u043e\u0442\u043e/re\u0301sume\u0301.txt", b"decomposed\n"),
        ("__MACOSX/", b""),
        ("__MACOSX/\u0424\u043e\u0442\u043e/", b""),
        ("__MACOSX/\u0424\u043e\u0442\u043e/._re\u0301sume\u0301.txt", note),
        ("\u0424\u043e\u0442\u043e/\u0401\u043b\u043a\u0430.txt", b"composed\n"),
        ("__MACOSX/\u0424\u043e\u0442\u043e/._\u0401\u043b\u043a\u0430.txt", note),
    ]))


def around(work):
    """#1114: `./` before names, sizes of 8 bytes, and data around a ZIP."""
    work.write("d/b.txt", b"world\n")
    work.settle()
    work.run("bsdtar-dot.zip", "bsdtar --format=zip -cf $A .")
    work.run("bsdtar-dot.7z", "bsdtar --format=7zip -cf $A .")
    work.run("bsdtar-stdout.zip", "bsdtar --format=zip -cf - a.txt > $A")
    work.run("bsdtar-zip64.zip", "bsdtar --format=zip --options zip:zip64 -cf $A a.txt")
    work.write("app/__main__.py", b"print(1)\n")
    work.settle()
    work.run("zipapp.pyz", "python3 -m zipapp app -p '/usr/bin/env python3' -o $A")
    shutil.rmtree(os.path.join(work.tree, "app"))
    work.run("script-adjusted.zip", "zip -q $A.part a.txt d/b.txt; "
             "{ printf '#!/bin/sh\\nexit 0\\n'; cat $A.part; } > $A; zip -qA $A")
    work.run("script.zip", "{ printf '#!/bin/sh\\nexit 0\\n'; cat ${A%/*}/script-adjusted.zip.part; } > $A")
    with open(os.path.join(work.out, "script-adjusted.zip.part"), "rb") as file:
        packed = file.read()
    # A Chrome extension of version 3 has the length of its header, which holds
    # the signatures, and a module of a JDK has four bytes.
    header = b"\x12\x04test"
    work.emit("extension.crx", b"Cr24" + struct.pack("<II", 3, len(header)) + header + packed)
    work.emit("module.jmod", b"JM\x01\x00" + packed)
    work.emit("picture-and.zip", b"\x89PNG\r\n\x1a\n" + bytes(64) + packed)
    shutil.rmtree(os.path.join(work.tree, "d"))


def paths(work):
    """#1115: paths from the root, with doubled separators and with `..`."""
    work.write("d/b.txt", b"world\n")
    work.settle()
    tar = "tar -b1 --owner=0 --group=0 --numeric-owner"
    work.run("tar-absolute.tar", tar + " -P --transform 's,^,/,' -cf $A a.txt d")
    work.run("tar-doubled.tar", tar + " -cf $A d//b.txt a.txt")
    work.run("tar-parent.tar", tar + " -P --transform 's,^d,../d,' -cf $A d/b.txt a.txt")
    work.run("7z-absolute.7z", "rm -rf /tmp/arcforge-everyday; mkdir /tmp/arcforge-everyday; "
             "cp -p a.txt /tmp/arcforge-everyday; 7z a -spf $A /tmp/arcforge-everyday/a.txt a.txt; "
             "rm -r /tmp/arcforge-everyday")
    shutil.rmtree(os.path.join(work.tree, "d"))


def links(work):
    """#1111: symbolic links in 7z."""
    work.write("d/b.txt", b"world\n")
    for target, name in (("a.txt", "link"), ("d", "folder"), ("../a.txt", "d/up"), ("/etc/hosts", "root")):
        os.symlink(target, os.path.join(work.tree, name))
    work.settle()
    work.run("7z-links.7z", "7z a -snl $A a.txt d folder link root")
    work.run("bsdtar-links.7z", "bsdtar --format=7zip -cf $A a.txt d folder link root")
    for name in ("link", "folder", "root"):
        os.unlink(os.path.join(work.tree, name))
    shutil.rmtree(os.path.join(work.tree, "d"))


def help_file(work):
    """#1096: more files in a CHM than fit on one page of its directory."""
    names = [f"page-{index:02}-{'x' * 100}.html" for index in range(60)]
    for index, name in enumerate(names):
        work.write("help/" + name, f"<html><body>text {index}</body></html>\n".encode())
    project = "[OPTIONS]\nCompiled file=out.chm\nDefault topic=" + names[0] + "\n[FILES]\n"
    work.write("help/p.hhp", (project + "\n".join(names) + "\n").encode())
    work.settle()
    work.run("chmcmd-pages.chm", "cd help; chmcmd p.hhp; mv out.chm $A")
    shutil.rmtree(os.path.join(work.tree, "help"))


def tars(work):
    """#1113: labels, volumes, no members and holes."""
    tar = "tar --owner=0 --group=0 --numeric-owner"
    work.write("v/one.bin", b"one\n" * 1000)
    work.write("v/two.txt", b"two\n")
    work.write("v/three.txt", b"three\n" * 700)
    work.settle()
    work.run("tar-label.tar", tar + " -b1 -V Backup -cf $A a.txt")
    work.run("tar-label.tar.gz", tar + " -b1 -V Backup -cf - a.txt | gzip -n > $A")
    work.run("tar-label-posix.tar", tar + " -b1 --format=posix -V Backup -cf $A a.txt")
    work.run("tar-empty.tar", tar + " -cf $A -T /dev/null")
    work.run("tar-empty.tar.gz", tar + " -cf - -T /dev/null | gzip -n > $A")
    for name, options in (("gnu", ""), ("label", "-V Set"), ("posix", "--format=posix")):
        folder = os.path.join(work.folder, "volumes-" + name)
        os.mkdir(folder)
        files = " ".join(f"-f {folder}/{name}-{number}.tar" for number in range(1, 13))
        subprocess.run(["bash", "-euc", f"{tar} -b2 -M -L4 {options} -c {files} v"], cwd=work.tree,
                       stdin=subprocess.DEVNULL, check=True, env=dict(os.environ, LC_ALL="C.UTF-8"))
        for volume in sorted(os.listdir(folder)):
            with open(os.path.join(folder, volume), "rb") as file:
                work.emit("volume-" + volume, file.read())
    for name, options in (("gnu", "--format=gnu"), ("pax", "--format=posix"),
                          ("pax-0.1", "--format=posix --sparse-version=0.1")):
        work.run(f"tar-sparse-{name}.tar", "truncate -s 64M disk.img; "
                 "printf x | dd of=disk.img bs=1 seek=33554432 conv=notrunc 2>/dev/null; "
                 "touch -d @1700000000 disk.img; "
                 + tar + f" -b1 -S {options} -cf $A disk.img; rm disk.img")
    shutil.rmtree(os.path.join(work.tree, "v"))


def volume_breaks(work):
    """#1113: volumes that end between members, or inside a long name, a set like
    another one, and a label that only looks like that of a volume."""
    tar = "tar --owner=0 --group=0 --numeric-owner --no-recursion"
    records = "--pax-option=delete=atime,delete=ctime"
    for folder, letters in (("v", "123"), ("w", "456")):
        for name, letter, size in zip(("one.bin", "two.bin", "three.bin"), letters, (30000, 9000, 12000)):
            work.write(f"{folder}/{name}", letter.encode() * size)
    work.write("v/whole.bin", b"7" * 19968)
    work.write("v/" + "long-name-" * 12, b"long\n")
    work.write("v/pad.bin", b"8" * 3072)
    work.write("v/less.bin", b"9" * 2560)
    os.symlink("one.bin", os.path.join(work.tree, "v/link"))
    os.mkdir(os.path.join(work.tree, "v/sub"))
    work.settle()
    long_name = "v/" + "long-name-" * 12
    three = "{0}/one.bin {0}/two.bin {0}/three.bin"
    for name, options, members in (
        ("between", "-L20", three.format("v")),
        ("other", "-L20", three.format("w")),
        ("between-label", "-L20 -V Set", three.format("v")),
        ("between-posix", f"-L20 --format=posix {records}", three.format("v")),
        # Only a folder and a link follow, which nothing announces.
        ("folder", "-L20", "v/whole.bin v/sub v/link"),
        # The second volume starts inside the long name.
        ("name", "-b1 -L4", f"v/pad.bin {long_name} v/link"),
        ("name-label", "-b1 -L4 -V Set", f"v/less.bin {long_name} v/link"),
    ):
        folder = os.path.join(work.folder, "breaks-" + name)
        os.mkdir(folder)
        files = " ".join(f"-f {folder}/{name}-{number}.tar" for number in range(1, 13))
        subprocess.run(["bash", "-euc", f"{tar} -M {options} -c {files} {members}"], cwd=work.tree,
                       stdin=subprocess.DEVNULL, check=True, env=dict(os.environ, LC_ALL="C.UTF-8"))
        for volume in sorted(os.listdir(folder)):
            with open(os.path.join(folder, volume), "rb") as file:
                work.emit("volume-" + volume, file.read())
    work.run("tar-label-volume.tar", tar + " -b1 -V 'Photos Volume 2' -cf $A a.txt")
    work.run("tar-label-volume-posix.tar", tar + f" -b1 --format=posix {records} -V 'Photos Volume 2' -cf $A a.txt")
    for folder in "vw":
        shutil.rmtree(os.path.join(work.tree, folder))


CPIO = "find . | LC_ALL=C sort | cpio --quiet -o -H newc --reproducible -R 0:0"


def start_images(work):
    """#1117: images that start Linux have several CPIO archives, one after the other."""
    # Two archives for the processor, which a system can also change a file with.
    work.write("early/kernel/x86/microcode/AuthenticAMD.bin", b"amd\n")
    work.write("early/etc/release", b"early\n")
    work.write("early/one", b"a link of the first\n")
    work.write("early2/kernel/x86/microcode/GenuineIntel.bin", b"intel\n")
    work.write("main/init", b"#!/bin/sh\n")
    work.write("main/etc/release", b"main\n")
    work.write("main/three", b"a link of the last\n")
    work.write("main/usr/bin/tool", b"tool\n")
    for source, name in (("early/one", "early/two"), ("main/three", "main/four")):
        os.link(os.path.join(work.tree, source), os.path.join(work.tree, name))
    os.symlink("/usr/bin", os.path.join(work.tree, "main/bin"))
    work.settle()
    early, second, late = (f"(cd {folder}; {CPIO})" for folder in ("early", "early2", "main"))
    zeros = "head -c 1536 /dev/zero"
    work.run("initrd.img", f"({early}; {second}; {zeros}; {late} | gzip -n) > $A")
    work.run("initrd-late.img", f"({late} | gzip -n; {zeros}; {early}; {second} | xz --check=crc32) > $A")
    # A later archive has a file below a link of the first one, and no folder.
    os.symlink("../usr", os.path.join(work.tree, "main/etc/up"))
    work.write("more/bin/new", b"new\n")
    work.write("more/etc/up/more", b"more\n")
    work.settle()
    pack = "cpio --quiet -o -H newc --reproducible -R 0:0"
    work.run("initrd-links.img", f"({late}; (cd more; printf 'bin/new\\netc/up/more\\n' | {pack})) > $A")
    for folder in ("early", "early2", "main", "more"):
        shutil.rmtree(os.path.join(work.tree, folder))


def next_archives(work):
    """#1117: what can follow an archive of such an image, in each format that Linux unpacks."""
    work.write("next/etc/next", b"the next archive\n" * 8)
    work.write("next/usr/lib/one.txt", b"one\n" * 30)
    work.write("next/usr/lib/two.txt", b"two\n" * 30)
    work.write("text", b"no archive\n" * 20)
    work.settle()
    programs = {"gz": "gzip -n9", "bz2": "bzip2 -9", "xz": "xz --check=crc32", "zst": "zstd -q --check -19",
                "lz4": "lz4 -q -9", "legacy.lz4": "lz4 -q -l -9", "lzma": "xz --format=lzma", "lzo": "lzop -q -9"}
    for suffix, program in programs.items():
        work.run(f"next.{suffix}", f"(cd next; {CPIO}) | {program} > $A")
        work.run(f"text.{suffix}", f"{program} < text > $A")
    shutil.rmtree(os.path.join(work.tree, "next"))
    os.remove(os.path.join(work.tree, "text"))


def root_links(work):
    """#1117: links that start at the top of a file system."""
    work.write("root/usr/bin/tool", b"tool\n")
    os.makedirs(os.path.join(work.tree, "root/usr/sbin"))
    os.mkdir(os.path.join(work.tree, "root/etc"))
    for target, name in (("/usr/bin/tool", "usr/sbin/start"), ("/usr/bin", "bin"), ("/", "etc/top"),
                         ("/proc/mounts", "etc/mtab"), ("tool", "usr/bin/same"), ("../../x", "etc/out")):
        os.symlink(target, os.path.join(work.tree, "root", name))
    work.settle()
    work.run("root-links.cpio", f"cd root; {CPIO} > $A")
    # Everything belongs to root, without the rights of root.
    work.run("root-links.squashfs", "mksquashfs root $A -quiet -no-progress -noappend -all-root "
             "-b 4096 -no-xattrs -nopad")
    work.run("root-links.cramfs", "mkfs.cramfs root $A")
    work.run("root-links.ext2", "/usr/sbin/mke2fs -q -t ext2 -b 1024 -N 32 -m 0 -E root_owner=0:0 "
             "-U clear -d root $A 64k")
    work.run("root-links.deb", "cp -a root deb; mkdir deb/DEBIAN; printf 'Package: links\\nVersion: 1\\n"
             "Architecture: all\\nMaintainer: Nobody <nobody@example.com>\\nDescription: Links\\n' > deb/DEBIAN/control; "
             "touch -d @1700000000 deb/DEBIAN/control deb/DEBIAN deb; dpkg-deb -Zgzip --root-owner-group -b deb $A; rm -r deb")
    work.run("root-links.rpm", "printf 'Name: links\\nVersion: 1\\nRelease: 1\\nSummary: Links\\nLicense: MIT\\n"
             "BuildArch: noarch\\nAutoReqProv: no\\n%%description\\nLinks\\n%%files\\n%%defattr(-,root,root)\\n/bin\\n/etc\\n/usr\\n' "
             "> links.spec; cp -a root buildroot; "
             "rpmbuild --quiet -bb --buildroot $PWD/buildroot --define \"_topdir $PWD/rpm\" --define '_buildhost example.com' "
             "--define 'use_source_date_epoch_as_buildtime 1' --define 'clamp_mtime_to_source_date_epoch 1' "
             "--define '__os_install_post %{nil}' --define '_binary_payload w9.gzdio' --define '__spec_install_pre true' "
             "links.spec; mv rpm/RPMS/noarch/*.rpm $A; rm -rf rpm buildroot links.spec")
    shutil.rmtree(os.path.join(work.tree, "root"))


def delta_image(work):
    """#1116: a WIM that has only what another one does not have."""
    work.write("image/kept.txt", b"kept\n" * 40)
    work.write("image/sub/also.txt", b"also kept\n")
    work.settle()
    work.run("base.wim", "wimlib-imagex capture image $A")
    work.write("image/new.txt", b"new\n")
    work.settle()
    work.run("delta.wim", "wimlib-imagex capture image $A --delta-from=${A%/*}/base.wim")
    shutil.rmtree(os.path.join(work.tree, "image"))


def main():
    print("# Archives of everyday programs, for the tests of #1109 to #1115.")
    print("# Written by scripts/generate_everyday_fixtures.py.")
    for name, command in (
        ("zip", ["zip", "-v"]),
        ("7-Zip", ["7z"]),
        ("bsdtar", ["bsdtar", "--version"]),
        ("GNU tar", ["tar", "--version"]),
        ("Python", ["python3", "--version"]),
    ):
        print(f"# tool {name}: {version(command)}")
    work = Work()
    work.write("a.txt", b"hello\n")
    work.settle()
    pipes(work)
    names(work)
    around(work)
    paths(work)
    links(work)
    help_file(work)
    tars(work)
    volume_breaks(work)
    start_images(work)
    next_archives(work)
    root_links(work)
    delta_image(work)
    shutil.rmtree(work.folder)


if __name__ == "__main__":
    main()
