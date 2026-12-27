#!/usr/bin/env python3
"""Single-file stream interoperability with the reference tools (#80).

Both directions, for every format ArcForge writes or reads:

* ArcForge writes each format at its lowest, default and highest level, and
  the reference tool (CPython's zlib for zlib streams) decodes the result
  back to the input, byte for byte. ArcForge must write the same bytes twice.
* The reference tools compress fresh inputs, including concatenated members
  and frames, and ArcForge's `test` and `extract` read them back.
* zstd trains a dictionary and compresses with it, and ArcForge reads the
  frames with the dictionary given by `--sidecar` (#380).

Every CLI and tool invocation is a fresh process with stdin closed and a time
limit. Files stay in the requested new directory. The report records the
exact commands, exit codes and tool versions.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time
import zlib

TIMEOUT = 60

# format id -> (suffix, ArcForge levels to write or None, reference decoder,
# reference encoder). Decoders read stdin and write stdout.
FORMATS = {
    "gzip": ("gz", (1, 6, 9), ["gzip", "-d", "-c"], ["gzip", "-n", "-c"]),
    "zlib": ("zz", (1, 6, 9), None, None),
    "bzip2": ("bz2", (1, 9), ["bzip2", "-d", "-c"], ["bzip2", "-c"]),
    "xz": ("xz", (0, 6), ["xz", "-d", "-c"], ["xz", "-c"]),
    "lzip": ("lz", (0, 6), ["lzip", "-d", "-c"], ["lzip", "-c"]),
    "zstd": ("zst", (1, 2, 3), ["zstd", "-d", "-q", "-c"], ["zstd", "-q", "-c"]),
    "brotli": ("br", (0, 9, 11), ["brotli", "-d", "-c"], ["brotli", "-c"]),
    "lz4": ("lz4", None, None, ["lz4", "-z", "-q", "-c", "-"]),
    "lzop": ("lzo", None, None, ["lzop", "-q", "-c", "-"]),
    "lzma-alone": ("lzma", None, None, ["xz", "--format=lzma", "-c"]),
    "deflate-raw": ("deflate", None, None, None),
    "lzma2-raw": ("lzma2", None, None, ["xz", "--format=raw", "--lzma2=dict=8MiB", "-c"]),
    # -f: write output even when it is not smaller than the input.
    "compress": ("Z", None, None, ["compress", "-f", "-c"]),
}

VERSION = {
    "gzip": ["gzip", "--version"],
    "bzip2": ["bzip2", "--help"],
    "xz": ["xz", "--version"],
    "lzip": ["lzip", "--version"],
    "zstd": ["zstd", "--version"],
    "brotli": ["brotli", "--version"],
    "lz4": ["lz4", "--version"],
    "lzop": ["lzop", "--version"],
    "compress": ["compress", "-V"],
}

# More ways to write LZ4 (#1082). The last two have no checksum of the data.
LZ4_OPTIONS = {
    "linked": ["-BD"],
    "block-checks": ["-BX"],
    "linked-64k-blocks": ["-B4", "-BD", "-BX"],
    "independent-256k-blocks": ["-B5"],
    "best": ["-9"],
    "no-checks": ["--no-frame-crc"],
    "legacy": ["-l"],
}

# More ways to write lzop files (#1119). The last one has no checksum.
LZOP_OPTIONS = {
    "best": ["-9"],
    "all-checks": ["-CC"],
    "crc32": ["--crc32", "-CC", "-7"],
    "filter": ["--filter=4"],
    "no-checks": ["-F"],
}


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def digest(data):
    return sha256(data).hexdigest()


def payloads():
    text = "".join(f"{i:05d} single-file stream interoperability line\n" for i in range(4000)).encode()
    state = 2463534242
    noise = bytearray()
    for _ in range(200_000):
        state ^= (state << 13) & 0xFFFFFFFF
        state ^= state >> 17
        state ^= (state << 5) & 0xFFFFFFFF
        noise.append(state & 0xFF)
    return {"text.txt": text, "noise.bin": bytes(noise), "empty.txt": b""}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=False)
    started = time.monotonic()
    report = {
        "schema_version": 1,
        "platform": platform.platform(),
        "tools": {"python": sys.version, "zlib": zlib.ZLIB_RUNTIME_VERSION},
        "commands": [],
        "scenarios": [],
    }
    for name, command in VERSION.items():
        path = shutil.which(command[0])
        require(path is not None, f"{command[0]} is required")
        result = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=TIMEOUT)
        text = (result.stdout or result.stderr).decode(errors="replace").strip().splitlines()
        report["tools"][name] = text[0] if text else "unknown"

    def tool(argv, data):
        result = subprocess.run(argv, input=data, capture_output=True, timeout=TIMEOUT)
        report["commands"].append({"argv": argv, "exit_code": result.returncode})
        require(result.returncode == 0, f"{argv}: exit {result.returncode}: {result.stderr!r}")
        return result.stdout

    def arcforge(*argv, expected=0):
        argv = [str(cli), *map(str, argv)]
        result = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True, timeout=TIMEOUT)
        report["commands"].append({"argv": argv, "exit_code": result.returncode})
        require(result.returncode == expected,
                f"{argv}: expected {expected}, got {result.returncode}\n{result.stdout!r}\n{result.stderr!r}")
        return json.loads(result.stdout or result.stderr)["data"] if "--json" in argv else result.stdout

    inputs = directory / "inputs"
    inputs.mkdir()
    sources = payloads()
    for name, data in sources.items():
        (inputs / name).write_bytes(data)

    # ArcForge writes; the reference tool reads.
    written = directory / "written"
    written.mkdir()
    for format_id, (suffix, levels, decoder, _) in FORMATS.items():
        if levels is None:
            continue
        for name, data in sources.items():
            for level in levels:
                outputs = []
                for copy in ("a", "b"):
                    output = written / f"{name}.{level}{copy}.{suffix}"
                    created = arcforge("create", "--json", "--format", format_id, "--level", level,
                                       "--", output, inputs / name)
                    require(created["report"]["format"] == format_id, "reported format")
                    outputs.append(output.read_bytes())
                require(outputs[0] == outputs[1], f"{format_id} {level} {name}: deterministic output")
                if decoder is None:
                    decoded = zlib.decompress(outputs[0])
                else:
                    decoded = tool(decoder, outputs[0])
                require(decoded == data, f"{format_id} {level} {name}: the reference decoder reads it back")
                report["scenarios"].append({
                    "direction": "arcforge-writes", "format": format_id, "level": level, "input": name,
                    "input_sha256": digest(data), "output_sha256": digest(outputs[0]),
                    "decoder": "CPython zlib" if decoder is None else decoder[0], "result": "passed",
                })

    # The reference tool writes; ArcForge reads, including concatenations.
    read = directory / "read"
    read.mkdir()
    for format_id, (suffix, _, _, encoder) in FORMATS.items():
        for name, data in sources.items():
            if encoder is None:
                bits = -15 if format_id == "deflate-raw" else 15
                compressor = zlib.compressobj(9, wbits=bits)
                once = compressor.compress(data) + compressor.flush()
                cases = {"single": (once, data)}
            else:
                once = tool(encoder, data)
                cases = {"single": (once, data)}
                if format_id in ("gzip", "bzip2", "xz", "lzip", "zstd", "lz4", "lzop"):
                    cases["concatenated"] = (once + once, data + data)
                more = {"lz4": LZ4_OPTIONS, "lzop": LZOP_OPTIONS}.get(format_id, {})
                for case, options in more.items():
                    cases[case] = (tool([*encoder[:-1], *options, "-"], data), data)
            for case, (compressed, expected) in cases.items():
                path = read / f"{name}.{case}.{suffix}"
                path.write_bytes(compressed)
                # Formats without a check value test as unverified (exit 11).
                choice = ["--open-as", format_id] if format_id in ("deflate-raw", "lzma2-raw") else []
                unchecked = (bool(choice) or format_id in ("lzma-alone", "brotli", "compress")
                             or case in ("no-checks", "legacy"))
                tested = arcforge("test", "--json", *choice, "--", path, expected=11 if unchecked else 0)
                require(tested["report"]["damaged"] == 0, f"{format_id} {case} {name}: no damage")
                output = read / f"{name}.{case}.{suffix}.out"
                arcforge("extract", "--json", "--output", output, *choice, "--", path)
                files = [item for item in output.iterdir()]
                require(len(files) == 1, f"{format_id} {case} {name}: one extracted file")
                require(files[0].read_bytes() == expected, f"{format_id} {case} {name}: ArcForge reads it back")
                report["scenarios"].append({
                    "direction": "arcforge-reads", "format": format_id, "case": case, "input": name,
                    "compressed_sha256": digest(compressed), "payload_sha256": digest(expected),
                    "encoder": "CPython zlib" if encoder is None else encoder[0], "result": "passed",
                })

    # A dictionary from the reference tool, given with --sidecar (#380).
    dictionaries = directory / "dictionaries"
    samples = dictionaries / "samples"
    samples.mkdir(parents=True)
    text = sources["text.txt"]
    for index in range(200):
        (samples / f"{index}.txt").write_bytes(text[index * 97:index * 97 + 400 + index])
    dictionary = dictionaries / "trained.dict"
    tool(["zstd", "-q", "--train", "--maxdict=8192", "-o", str(dictionary),
          *sorted(str(path) for path in samples.iterdir())], None)
    dictionary_id = int.from_bytes(dictionary.read_bytes()[4:8], "little")
    sidecar = f"dictionary {dictionary_id}={dictionary}"
    for name, data in sources.items():
        compressed = tool(["zstd", "-q", "-D", str(dictionary), "-c"], data)
        path = dictionaries / f"{name}.zst"
        path.write_bytes(compressed)
        if compressed[4] & 3 == 0:
            # zstd names no dictionary in a frame it did not use one for.
            continue
        refused = arcforge("list", "--json", "--", path, expected=18)
        require(refused["open_failure"]["reference"] == f"dictionary {dictionary_id}",
                f"zstd dictionary {name}: the refusal names the dictionary")
        tested = arcforge("test", "--json", "--sidecar", sidecar, "--", path)
        require(tested["report"]["damaged"] == 0, f"zstd dictionary {name}: no damage")
        output = dictionaries / f"{name}.out"
        arcforge("extract", "--json", "--output", output, "--sidecar", sidecar, "--", path)
        files = list(output.iterdir())
        require(len(files) == 1 and files[0].read_bytes() == data,
                f"zstd dictionary {name}: ArcForge reads it back")
        report["scenarios"].append({
            "direction": "arcforge-reads", "format": "zstd", "case": "dictionary", "input": name,
            "compressed_sha256": digest(compressed), "payload_sha256": digest(data),
            "dictionary_sha256": digest(dictionary.read_bytes()), "encoder": "zstd", "result": "passed",
        })

    report["elapsed_seconds"] = round(time.monotonic() - started, 3)
    report["result"] = "passed"
    (directory / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({"result": report["result"], "scenarios": len(report["scenarios"]),
                      "commands": len(report["commands"]), "report": str(directory / "report.json")}, indent=2))


if __name__ == "__main__":
    main()
