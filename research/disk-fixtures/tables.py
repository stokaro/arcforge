"""Build partitioned images with the usual tools, and hybrid ISO images.

sfdisk and xorriso say where the partitions and boot images are. Their answers
are the record that the tests compare with. No image keeps the code of a boot
loader: the ones of grub-mkrescue get zeros in its place.
"""

import argparse
import gzip
import json
from pathlib import Path
import re
import subprocess
import tempfile

SECTOR = 512
SIZE = 4 << 20


def run(*command, data=None):
    done = subprocess.run([str(part) for part in command], input=data, check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return done.stdout.decode()


def partitions(image):
    table = json.loads(run("sfdisk", "-J", image))["partitiontable"]
    unit = table.get("sectorsize", SECTOR)
    rows = [{"number": int(re.search(r"(\d+)$", row["node"]).group(1)),
             "at": row["start"] * unit, "size": row["size"] * unit,
             "name": row.get("name", "")} for row in table["partitions"]]
    return {"table": table["label"], "partitions": rows}


def boot_images(image):
    text = run("xorriso", "-indev", image, "-report_el_torito", "plain")
    pattern = r"El Torito boot img :\s+(\d+)\s+(\S+)\s+\S+\s+\S+\s+\S+\s+\S+\s+(\d+)\s+(\d+)"
    return [{"number": int(n), "platform": {"UEFI": "EFI"}.get(kind, kind),
             "loaded": int(sectors) * SECTOR, "at": int(place) * 2048}
            for n, kind, sectors, place in re.findall(pattern, text)]


def empty(image, size=SIZE):
    with image.open("xb") as file:
        file.truncate(size)
    return image


def tables(work):
    image = empty(work / "sfdisk-16.img")
    run("sfdisk", "-q", image, data=b"label: gpt\nlabel-id: 11111111-2222-4333-8444-555555555555\n"
        b"table-length: 16\n1MiB,1MiB,,\n,,\n")
    image = empty(work / "sfdisk-1024.img")
    run("sfdisk", "-q", image, data=b"label: gpt\nlabel-id: 11111111-2222-4333-8444-555555555556\n"
        b"table-length: 1024\n1MiB,1MiB,,\n,,\n")
    image = empty(work / "sgdisk.img")
    run("sgdisk", "-n", "1:0:+1M", "-t", "1:0700", "-c", "1:Field", "-n", "3:0:0", "-t", "3:8300",
        "-c", "3:Notes", image)
    run("sgdisk", "-v", image)
    hybrid = empty(work / "sgdisk-hybrid.img")
    hybrid.write_bytes(image.read_bytes())
    run("sgdisk", "-h", "1", hybrid)
    image = empty(work / "parted.img")
    run("parted", "-s", image, "mklabel", "gpt", "mkpart", "Данные", "fat32", "1MiB", "2MiB",
        "mkpart", "root", "ext4", "2MiB", "100%")


def fat(image):
    """A small file system that a computer could start from."""
    run("mkfs.fat", "-C", "-i", "12345678", image, "64")
    note = image.with_suffix(".txt")
    note.write_text("Start here.\n")
    run("mcopy", "-i", image, note, "::START.TXT")


def discs(work):
    tree = work / "tree"
    (tree / "boot").mkdir(parents=True)
    (tree / "Guide.txt").write_text("Read the field notes.\n")
    # The four bytes that xorriso looks for in a program that starts from a
    # USB stick, too, and a system area without code.
    program = bytearray(b"No program.".ljust(6000, b"\0"))
    program[64:68] = bytes.fromhex("fbc07870")
    (tree / "boot/start.bin").write_bytes(program)
    (work / "area.bin").write_bytes(bytes(432))
    fat(tree / "boot/efi.img")
    base = ["xorriso", "-as", "mkisofs", "-quiet", "-R", "-V", "STATION",
            "--modification-date=2026010100000000"]
    bios = ["-b", "boot/start.bin", "-c", "boot/catalog", "-no-emul-boot", "-boot-load-size", "4",
            "-boot-info-table"]
    run(*base, *bios, "-eltorito-alt-boot", "-e", "boot/efi.img", "-no-emul-boot",
        "-isohybrid-gpt-basdat", "-isohybrid-mbr", work / "area.bin",
        "-o", work / "isohybrid.iso", tree)
    run(*base, "-append_partition", "2", "0xef", tree / "boot/efi.img", "-appended_part_as_gpt",
        "-e", "--interval:appended_partition_2:all::", "-no-emul-boot",
        "-o", work / "appended.iso", tree)
    run(*base, "-hfsplus", "-apm-block-size", "2048", *bios, "-o", work / "apple.iso", tree)
    rescue = work / "grub.iso"
    run("grub-mkrescue", "--install-modules=normal", "--modules=", "--locales=", "--fonts=",
        "--themes=", "-o", rescue, tree, "--", "-volid", "STATION")
    # Keep what grub-mkrescue laid out, and nothing of GRUB itself.
    data = bytearray(rescue.read_bytes())
    listing = run("xorriso", "-indev", rescue, "-find", "/", "-type", "f", "-exec", "report_lba")
    for start, size, name in re.findall(r"File data lba:\s+\d+ ,\s+(\d+) ,\s+\d+ ,\s+(\d+) , '(.*)'",
                                        listing):
        if name != "/Guide.txt":
            at = int(start) * 2048
            data[at:at + int(size)] = bytes(int(size))
    data[:446] = bytes(446)
    small = (tree / "boot/efi.img").read_bytes()
    for image in boot_images(rescue):
        data[image["at"]:image["at"] + len(small)] = small
    rescue.write_bytes(data)
    # The names of its folders stay.
    assert b"GNU GRUB" not in data and b"Exiting GRUB" not in data


def main(out):
    out.mkdir()
    record = {}
    with tempfile.TemporaryDirectory(prefix="tables-") as folder:
        work = Path(folder)
        tables(work)
        discs(work)
        for image in sorted([*work.glob("*.img"), *work.glob("*.iso")]):
            row = {} if image.name == "apple.iso" else partitions(image)
            if image.suffix == ".iso":
                row["boot"] = boot_images(image)
            record[image.name] = row
            print(image.name, image.stat().st_size, row)
            with (out / f"{image.name}.gz").open("xb") as file:
                with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                    stream.write(image.read_bytes())
    text = json.dumps(record, indent=2, ensure_ascii=False) + "\n"
    (out / "tables.json").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    main(parser.parse_args().out)
