"""Build ArcForge's Apple Archive fixtures on macOS, with no user files or installation."""

import argparse
import hashlib
from pathlib import Path
import struct
import subprocess
import tempfile
import zlib


def run(*args):
    subprocess.run(args, check=True)


def data(root):
    return {f.relative_to(root): f.read_bytes() for f in root.rglob("*")
            if f.is_file() and not f.is_symlink()}


def produce(output, work, name, algo, tree, block):
    target = output / (name + ".aar")
    run("/usr/bin/aa", "archive", "-a", algo, "-b", str(block), "-d", tree, "-o", target,
        "-exclude-field", "attr,xat,acl", "-include-field", "mod,siz,cks,sh1,sh2,sh3,sh5")
    run("/usr/bin/aa", "list", "-i", target, "-v")
    extracted = work / name
    run("/usr/bin/aa", "extract", "-i", target, "-d", extracted)
    assert data(extracted) == data(tree)
    return target.read_bytes()


def package(payload):
    """Wrap the original aa stream in a small XAR, with no host metadata or BOM."""
    info = b'<pkg-info identifier="invalid.example.aa" version="1" install-location="/Example"/>'
    entries, offset = [], 32
    for i, (name, body) in enumerate((("PackageInfo", info), ("Payload", payload)), 1):
        entries.append(
            f'<file id="{i}"><name>{name}</name><type>file</type><data>'
            f'<offset>{offset}</offset><length>{len(body)}</length><size>{len(body)}</size>'
            f'<encoding style="application/octet-stream"/>'
            f'<archived-checksum style="sha256">{hashlib.sha256(body).hexdigest()}</archived-checksum>'
            f'<extracted-checksum style="sha256">{hashlib.sha256(body).hexdigest()}</extracted-checksum>'
            '</data></file>'
        )
        offset += len(body)
    table = ('<xar><toc><checksum style="sha256"><offset>0</offset><size>32</size></checksum>' + ''.join(entries) + '</toc></xar>').encode()
    toc = zlib.compress(table)
    return struct.pack(">4sHHQQI", b"xar!", 28, 1, len(toc), len(table), 3) + toc + hashlib.sha256(toc).digest() + info + payload


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-cli", type=Path, help="compare every regular file and link with an ArcForge CLI build")
    parser.add_argument("output", type=Path, help="a new, empty directory")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        tree = work / "tree"
        docs = tree / "Documents"
        docs.mkdir(parents=True)
        (docs / "Notes.txt").write_bytes(b"Blue color\n")
        (docs / "Empty").touch()
        (docs / "Shortcut").symlink_to("Notes.txt")
        for path in (tree, *tree.rglob("*")):
            if not path.is_symlink():
                path.chmod(0o755 if path.is_dir() else 0o644)
        produce(output, work, "plain", "raw", tree, 65536)
        (docs / "Pattern.bin").write_bytes(b"0123456789" * 200)
        (docs / "Pattern.bin").chmod(0o644)
        small = produce(output, work, "short", "lzfse", tree, 65536)
        assert small[28:32] == b"bvxn"
        (docs / "Pattern.bin").write_bytes(b"0123456789" * 20000)
        for alg in ("lzfse", "lzma", "lz4", "zlib"):
            raw = produce(output, work, alg, alg, tree, 65536)
            if alg == "lzfse":
                assert raw[28:32] == b"bvx2"
                (output / "example.pkg").write_bytes(package(raw))
                unwrapped = work / "unwrapped"
                unwrapped.mkdir()
                run("/usr/bin/xar", "-xf", output / "example.pkg", "-C", unwrapped)
                assert (unwrapped / "Payload").read_bytes() == raw
                expanded = work / "component"
                run("/usr/sbin/pkgutil", "--expand", output / "example.pkg", expanded)
                assert (expanded / "Payload").read_bytes() == raw
                run("/usr/bin/aa", "extract", "-i", expanded / "Payload", "-d", work / "example")
                assert data(work / "example") == data(tree)
        produce(output, work, "linked", "lz4", tree, 1048576)
        for mode, extra in (("default", []), ("latest", ["--min-os-version", "14.0",
                                                            "--compression", "latest"])):
            reference = work / (mode + ".pkg")
            run("/usr/bin/pkgbuild", "--root", tree, "--identifier", "invalid.example.aa",
                "--version", "1", "--install-location", "/Example", *extra, reference)
            expanded = work / ("reference-" + mode)
            run("/usr/sbin/pkgutil", "--expand-full", reference, expanded)
            assert data(expanded / "Payload") == data(work / "lzfse")
        print("Matched the files from aa, xar and both pkgbuild reference packages.")
        if args.check_cli:
            for archive in sorted(output.iterdir()):
                dest = work / (archive.name + ".result")
                subprocess.run([args.check_cli.resolve(), "extract", "--json", "--output", dest,
                                archive], check=True, stdout=subprocess.DEVNULL)
                extracted = dest / "Example" if archive.suffix == ".pkg" else dest
                reference = work / archive.stem
                assert data(extracted) == data(reference)
                assert (extracted / "Documents/Shortcut").readlink() == Path("Notes.txt")
                if archive.suffix == ".pkg":
                    for mode in ("default", "latest"):
                        expected = work / ("reference-" + mode) / "Payload"
                        assert data(extracted) == data(expected)
                        assert (expected / "Documents/Shortcut").readlink() == Path("Notes.txt")
                print(archive.name, len(data(extracted)), "files and the relative link match")


if __name__ == "__main__":
    main()
