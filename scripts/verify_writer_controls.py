"""Cross-check afc create with an independent 7-Zip, including encrypted listings."""

import argparse
import json
from pathlib import Path
import random
import subprocess
import tempfile


# Synthetic, public test input only.
PASSWORD = "fixture-only"


def run(directory, command, *, data=b"", success=True):
    result = subprocess.run(
        command, cwd=directory, input=data, capture_output=True, timeout=180, check=False
    )
    if (result.returncode == 0) != success:
        raise RuntimeError(
            f"{command[:3]} exited {result.returncode}\n"
            f"{result.stderr.decode(errors='replace')}"
        )
    return result.stdout


def read_back(directory, reader, archive, sources, *, encrypted=False, private=False):
    key = f"-p{PASSWORD}" if encrypted else "-p-"
    listing = [reader, "l", "-slt", "-sccUTF-8", archive]
    visible = run(directory, [*listing, "-p-"], success=not private)
    if private and any(name.encode() in visible for name in sources):
        raise AssertionError("an encrypted name was visible")
    full = run(directory, [*listing, key]) if private else visible
    records = {}
    for part in full.decode("utf-8").replace("\r\n", "\n").split("\n\n"):
        fields = dict(line.split(" = ", 1) for line in part.splitlines() if " = " in line)
        if "Path" in fields and "Size" in fields:
            name = fields["Path"]
            if name in records:
                raise AssertionError(f"duplicate entry {name}")
            records[name] = fields
    if records.keys() != sources.keys():
        raise AssertionError((archive, records.keys(), sources.keys()))
    if encrypted:
        run(directory, [reader, "t", "-p-", archive], success=False)
    run(directory, [reader, "t", key, archive])
    out = Path(archive).name + ".extracted"
    run(directory, [reader, "x", key, "-o" + out, archive])
    for name, original in sources.items():
        if (directory / out / name).read_bytes() != original:
            raise AssertionError(f"{archive} changed {name}")
        expected = "+" if encrypted else "-"
        if records[name].get("Encrypted") != expected:
            raise AssertionError((archive, records[name]))
    return records


def verify(cli, reader, directory):
    # The first two inputs just fit together. The final file exceeds the
    # grouping target and crosses two independent LZMA2 input chunks.
    rng = random.Random(802)
    data = {
        "a.bin": rng.randbytes(600000),
        "b.bin": b"one two three\n" * 50000,
        "c.bin": rng.randbytes(2 * 1024 * 1024 + 431),
    }
    for name, payload in data.items():
        (directory / name).write_bytes(payload)

    def create(name, options, sources, *, encrypted=False, private=False, each=False):
        args = ["--each", name, "--format", "zip"] if each else [name]
        password = []
        if encrypted:
            password.append("--password-stdin")
            if private:
                password.append("--encrypt-names")
        command = [cli, "create", "--json", *args, *options, *password, *sources]
        stdin = (PASSWORD + "\n").encode() if encrypted else b""
        plan = json.loads(run(directory, [*command, "--dry-run"], data=stdin))["data"]
        destination = directory / name
        published = any(destination.iterdir()) if each else destination.exists()
        if plan["blocked"] is not None or published:
            raise AssertionError(f"unexpected plan for {name}: {plan['blocked']}")
        if plan["encrypted"] != encrypted or plan.get("names_encrypted", False) != private:
            raise AssertionError(f"wrong password policy for {name}")
        settings = plan["compression_plan"]
        if settings["volume_bytes"]["availability"] != "unavailable":
            raise AssertionError(f"unexpected split output for {name}")
        run(directory, command, data=stdin)
        if each:
            for source, payload in sources.items():
                records = read_back(
                    directory, reader, f"{name}/{source}.zip", {source: payload}
                )
                if records[source]["Method"] != "Store":
                    raise AssertionError(records[source])
            print(name, "individual ZIP files read back")
            return None
        records = read_back(
            directory, reader, name, sources, encrypted=encrypted, private=private
        )
        print(name, [(r["Method"], r.get("Block")) for r in records.values()], flush=True)
        return records

    for threads, solid in [(1, False), (2, True), (4, True)]:
        options = ["--level", "1", "--dictionary-size", "4KiB", "--threads", str(threads)]
        if solid:
            options += ["--solid", "--solid-block-size", "1300001"]
        records = create(
            f"worker-{threads}.7z", options, data, encrypted=solid, private=threads == 4
        )
        blocks = [records[file]["Block"] for file in data]
        if blocks != (["0", "0", "1"] if solid else ["0", "1", "2"]):
            raise AssertionError(blocks)
        for record in records.values():
            if "LZMA2:12" not in record["Method"]:
                raise AssertionError(record)

    large = {"c.bin": data["c.bin"]}
    records = create("bounded.7z", ["--dictionary-size", "16MiB", "--level", "9"], large)
    if "LZMA2:22" not in records["c.bin"]["Method"]:
        raise AssertionError("dictionary did not shrink to the next power of two")
    grouped = ["--level", "0", "--solid", "--solid-block-size", "1"]
    stored = create("plain.7z", grouped, data)
    if any(r["Method"] != "Copy" for r in stored.values()) or len(
        {r["Block"] for r in stored.values()}
    ) != len(data):
        raise AssertionError("expected separate Copy blocks")
    packed = create("grouped.7z", [*grouped[:-1], "1300001"], data)
    if [packed[name]["Block"] for name in data] != ["0", "0", "1"] or any(
        row["Method"] != "Copy" for row in packed.values()
    ):
        raise AssertionError("expected two Copy blocks")
    archive = create("visible.zip", ["--level", "6"], data, encrypted=True)
    if not all(
        "AES-256" in row["Method"] and "Deflate" in row["Method"]
        for row in archive.values()
    ):
        raise AssertionError("expected AES-256 and Deflate")
    (directory / "individual").mkdir()
    create("individual", ["--compression", "stored"], data, each=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("reader", type=Path, help="7zz or 7z executable")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="arcforge-writers-") as root:
        verify(args.cli.resolve(strict=True), args.reader.resolve(strict=True), Path(root))


if __name__ == "__main__":
    main()
