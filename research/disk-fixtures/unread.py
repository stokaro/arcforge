"""Make an image of each kind that ArcForge only names, with the program that
usually writes it, and keep the start of it. Nothing is mounted. Debian trixie
with btrfs-progs, xfsprogs, erofs-utils, f2fs-tools, reiserfsprogs, jfsutils,
nilfs-tools, util-linux, makefs, genromfs, mtd-utils, cryptsetup-bin,
android-sdk-libsparse-utils, mkbootimg, u-boot-tools, device-tree-compiler,
mame-tools, ewf-tools and qemu-utils. A test writes the label of LVM, because
pvcreate needs the device mapper."""

import argparse
import gzip
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

# As much as ArcForge looks at.
HEAD = 0x11000
MIB = 1 << 20


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    out = parser.parse_args().out.absolute()
    out.mkdir()
    env = dict(os.environ, LC_ALL="C", PATH="/usr/sbin:/sbin:" + os.environ["PATH"])
    failed = []
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        source = work / "files"
        source.mkdir()
        (source / "note.txt").write_text("Blue notes.\n")

        def make(name, size, *command, stdin=b"", keep=HEAD):
            image = work / f"{name}.img"
            if size:
                with image.open("wb") as file:
                    file.truncate(size)
            command = [str(image) if part == "@" else str(part) for part in command]
            done = subprocess.run(command, input=stdin, env=env, cwd=work,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            if done.returncode or not image.exists():
                failed.append(name)
                print(name, "failed:", done.stdout.decode(errors="replace")[-300:])
                return
            with image.open("rb") as file, (out / f"{name}.gz").open("wb") as raw:
                with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as packed:
                    packed.write(file.read(keep))

        uuid = "00000000-1111-4222-8333-444444444444"
        make("btrfs", 128 * MIB, "mkfs.btrfs", "-U", uuid, "@")
        make("xfs", 300 * MIB, "mkfs.xfs", "-m", f"uuid={uuid}", "@")
        make("erofs", 0, "mkfs.erofs", "-U", uuid, "-T", "0", "@", source)
        make("f2fs", 64 * MIB, "mkfs.f2fs", "-U", uuid, "@")
        make("reiserfs", 64 * MIB, "mkfs.reiserfs", "-ff", "-u", uuid, "@")
        make("jfs", 32 * MIB, "mkfs.jfs", "-q", "@")
        make("nilfs2", 256 * MIB, "mkfs.nilfs2", "@")
        for version in (1, 2, 3):
            make(f"minix{version}", 4 * MIB, "mkfs.minix", f"-{version}", "@")
        for version in (1, 2):
            make(f"ufs{version}", 0, "makefs", "-t", "ffs", "-o", f"version={version}",
                 "-M", "4m", "-T", "0", "@", source)
        make("romfs", 0, "genromfs", "-d", source, "-f", "@")
        make("jffs2", 0, "mkfs.jffs2", "-r", source, "-o", "@")
        make("jffs2-big", 0, "mkfs.jffs2", "-b", "-r", source, "-o", "@")
        make("ubifs", 0, "mkfs.ubifs", "-m", "2048", "-e", "126976", "-c", "100",
             "-r", source, "-o", "@")
        (work / "ubi.ini").write_text(
            f"[data]\nmode=ubi\nimage={work / 'ubifs.img'}\nvol_id=0\nvol_type=dynamic\n"
            "vol_name=data\nvol_flags=autoresize\n")
        make("ubi", 0, "ubinize", "-m", "2048", "-p", "128KiB", "-Q", "1", "-o", "@", "ubi.ini")
        make("swap", 1 * MIB, "mkswap", "-U", uuid, "@")
        make("swap-64k", 1 * MIB, "mkswap", "-U", uuid, "-p", "65536", "@")
        for version in (1, 2):
            make(f"luks{version}", 32 * MIB, "cryptsetup", "luksFormat", "--batch-mode", "--uuid",
                 uuid, "--type", f"luks{version}", "--pbkdf", "pbkdf2", "--pbkdf-force-iterations",
                 "1000", "--key-file", "-", "@", stdin=b"a key", keep=512)
        plain = work / "plain.img"
        plain.write_bytes(bytes(MIB) + b"A" * 4096 + bytes(MIB))
        make("android-sparse", 0, "img2simg", plain, "@")
        kernel = work / "kernel"
        kernel.write_bytes(b"No kernel.\n" * 200)
        for version in (0, 2, 3, 4):
            make(f"android-boot{version}", 0, "mkbootimg", "--kernel", kernel, "--ramdisk", kernel,
                 *(["--dtb", kernel] if version == 2 else []),
                 "--header_version", version, "-o", "@")
        make("uboot", 0, "mkimage", "-A", "arm", "-O", "linux", "-T", "kernel", "-C", "none",
             "-n", "Sample", "-d", kernel, "@")
        (work / "tree.dts").write_text('/dts-v1/;\n/ { model = "Sample"; };\n')
        make("device-tree", 0, "dtc", "-O", "dtb", "-o", "@", "tree.dts")
        make("chd", 0, "chdman", "createraw", "-i", plain, "-o", "@", "-hs", "4096", "-us", "512")
        make("qed", 0, "qemu-img", "create", "-f", "qed", "@", "4M")
        make("parallels", 0, "qemu-img", "create", "-f", "parallels", "@", "4M")
        subprocess.run(["ewfacquire", "-u", "-t", work / "disk", "-f", "encase6", plain], env=env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if (work / "disk.E01").exists():
            shutil.move(work / "disk.E01", work / "encase.img")
        make("encase", 0, "true")
    for path in sorted(out.iterdir()):
        print(path.name, path.stat().st_size)
    assert not failed, failed


if __name__ == "__main__":
    main()
