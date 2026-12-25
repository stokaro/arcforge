#!/usr/bin/env python3
"""Generate public fixtures and compare the Rust experiment with the packaged CLI."""

import argparse
import json
import os
import platform
import statistics
import subprocess
import tarfile
import time
import warnings
import zipfile
from pathlib import Path


def make_zip(path, entries, *, comment=b""):
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_STORED) as archive:
        archive.comment = comment
        for name, payload in entries:
            entry = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, payload)


def fixtures(directory):
    duplicate = directory / ("duplicates \u03a9.zip" if os.name == "nt" else os.fsdecode(b"duplicates \\ ' $\xff\n.zip"))
    if platform.system() == "Darwin":
        # Darwin filesystems can reject non-UTF-8 byte paths. The Linux run
        # requires that fixture; here preserve the shell-sensitive characters.
        duplicate = directory / "duplicates \\ ' $\u03a9\n.zip"
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Duplicate name:")
        make_zip(duplicate, [("same.txt", b"first"), ("same.txt", b"second")])
    unicode = directory / "-unicode \u00e9.zip"
    make_zip(
        unicode, [("\u00e9.txt", b"unicode"), ("unselected.txt", b"skip")],
        comment=b"ArcForge automation conversion fixture",
    )
    streaming = directory / "streaming.zip"
    payload = b"x" * 100_000
    make_zip(streaming, [("first.txt", b"first"), ("payload.bin", payload), ("later.txt", b"later")])
    data = streaming.read_bytes()
    assert data.count(payload) == 1
    corrupt = directory / "bad-crc.zip"
    with corrupt.open("xb") as output:
        output.write(data.replace(payload, b"y" * len(payload)))
    return [duplicate, unicode, streaming, corrupt]


def invoke(args, expected_status=0):
    result = subprocess.run(args, capture_output=True, timeout=30, check=False)
    if result.returncode != expected_status:
        raise RuntimeError(
            f"{Path(args[0]).name} exited {result.returncode}, expected {expected_status}\n"
            f"{result.stdout.decode(errors='replace')}\n{result.stderr.decode(errors='replace')}"
        )
    return result


def baseline(cli, sources, directory, run=invoke):
    directory.mkdir()
    assert json.loads(run([cli, "doctor", "--json"]).stdout)["data"]["ready_for_archive_operations"]
    for source, entry, name, payload in [
        (sources[0], 1, "same.txt", b"second"),
        (sources[1], 0, "\u00e9.txt", b"unicode"),
    ]:
        listing = json.loads(run([cli, "list", "--json", "--filename-encoding", "utf-8", "--", source]).stdout)
        output = directory / str(entry)
        result = run(
            [
                cli, "extract", "--json", "--filename-encoding", "utf-8",
                "--metadata-revision", listing["data"]["metadata_revision"], "--entry", str(entry),
                "--output", output, "--", source,
            ]
        )
        assert json.loads(result.stdout)["data"]["report"]["completed_entries"] == [entry]
        assert list(output.iterdir()) == [output / name]
        assert (output / name).read_bytes() == payload


def verify_conversion(cli, source, directory, typed):
    usage = invoke([cli, "convert", "--json"], expected_status=2)
    assert not usage.stdout
    error = json.loads(usage.stderr)
    assert error["kind"] == "error" and error["data"]["exit_code"] == 2
    assert error["data"]["error"]["kind"] == "usage"

    output = directory / "cli-converted.tar"
    command = [
        cli, "convert", "--json", "--output", output,
        "--filename-encoding", "utf-8",
    ]
    reviewed = json.loads(invoke([*command, "--dry-run", "--", source]).stdout)
    assert reviewed["kind"] == "conversion_review"
    review = reviewed["data"]
    assert review["blocked_by"] == ["comments"] and not output.exists()
    for field in ("entries", "effects", "blocked_by"):
        assert review[field] == typed["review"][field]
    for part in ("source", "destination"):
        for field in ("format", "provider"):
            assert review[part][field] == typed["review"][part][field]

    denied = invoke([*command, "--", source], expected_status=4)
    assert not denied.stdout and not output.exists()
    assert json.loads(denied.stderr)["data"]["error"]["kind"] == "unsupported"

    completed = json.loads(invoke([*command, "--allow-comment-loss", "--", source]).stdout)
    assert completed["kind"] == "conversion"
    assert not completed["data"]["blocked_by"]
    written = completed["data"]["written"]
    assert {field: written[field] for field in ("files", "folders")} == typed["written"]

    expected = {"\u00e9.txt": b"unicode", "unselected.txt": b"skip"}
    for converted in (directory / "typed" / "converted.tar", output):
        with tarfile.open(converted, "r:") as archive:
            members = archive.getmembers()
            assert len(members) == len(expected) and all(member.isfile() for member in members)
            assert {member.name: archive.extractfile(member).read() for member in members} == expected
    return {"target": "tar-pax", "independent_reader": "Python tarfile", "comment_loss_required": True}


def check_path(record, path):
    source = record["source"]
    if os.name == "nt":
        raw = str(path).encode("utf-16-le", errors="surrogatepass")
        expected = [int.from_bytes(raw[i:i + 2], "little") for i in range(0, len(raw), 2)]
        assert source == {"encoding": "windows_utf16", "units": expected}
    else:
        assert source == {"encoding": "unix_bytes", "units": list(os.fsencode(path))}


def median_ms(function, repetitions):
    timings = []
    for index in range(repetitions):
        start = time.perf_counter()
        function(index)
        timings.append((time.perf_counter() - start) * 1000)
    return round(statistics.median(timings), 2)


def capture_rss():
    system = platform.system()
    prefix = ["/usr/bin/time", "-l"] if system == "Darwin" else ["/usr/bin/time", "-f", "%M"]
    measurements = []

    def run(args):
        result = invoke([*prefix, *args])
        lines = result.stderr.decode().splitlines()
        if system == "Darwin":
            rss_bytes = next(int(line.split()[0]) for line in lines if "maximum resident set size" in line)
        else:
            rss_bytes = int(lines[-1]) * 1024
        measurements.append(rss_bytes)
        return result

    return run, measurements


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", type=Path, required=True)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True, help="new evidence directory")
    parser.add_argument("--repeat", type=int, choices=range(1, 31), default=5, metavar="1..30")
    parser.add_argument("--rss", action="store_true", help="measure child peak RSS with native time")
    args = parser.parse_args()
    if args.rss and platform.system() not in {"Darwin", "Linux"}:
        parser.error("--rss requires the macOS or GNU /usr/bin/time")
    cli = args.cli.resolve(strict=True)
    probe = args.probe.resolve(strict=True)
    directory = args.directory.absolute()
    directory.mkdir()
    source_dir = directory / "input"
    source_dir.mkdir()
    sources = fixtures(source_dir)
    originals = [path.read_bytes() for path in sources]
    main_result = invoke([probe, *sources, directory / "typed"])
    (directory / "typed.jsonl").write_bytes(main_result.stdout)
    records = [json.loads(line) for line in main_result.stdout.splitlines()]
    assert records[0]["event"] == "capabilities"
    assert records[-1]["event"] == "conversion"
    assert any(
        item["name"] == "convert" and item["availability"] == "implemented"
        for item in records[0]["commands"]
    )
    inventories = [record for record in records if record["event"] == "inventory"]
    assert len(inventories) == 2
    for record, path in zip(inventories, sources[:2], strict=True):
        check_path(record, path)
    jobs = {event["job"]["id"]: event["job"] for event in records if event["event"] == "terminal"}
    assert {job: value["terminal"]["state"] for job, value in jobs.items()} == {
        "duplicate": "completed",
        "unicode": "completed",
        "cancel": "cancelled",
        "corrupt": "completed",
        "client_disconnected": "completed",
        "source_changed": "rejected",
        "destination_exists": "rejected",
        "limit_exceeded": "rejected",
        "deadline_exceeded": "rejected",
    }
    assert [
        (item["entry_id"], item["reason"]) for item in jobs["corrupt"]["terminal"]["detail"]["skipped"]
    ] == [(1, "damaged")]
    # A second reader can build a job view from exactly the same terminal record.
    assert all(set(job["terminal"]) == {"state", "detail"} for job in jobs.values())
    baseline(cli, sources, directory / "cli")
    conversion = verify_conversion(cli, sources[1], directory, records[-1])

    metrics = {
        "conversion": conversion,
        "platform": platform.system(),
        "arch": platform.machine(),
        "python": platform.python_version(),
        "repeat": args.repeat,
        "cli_version_ms": median_ms(lambda _: invoke([cli, "version"]), args.repeat),
        "cli_two_archive_batch_ms": median_ms(
            lambda i: baseline(cli, sources, directory / f"cli-{i}"), args.repeat
        ),
        "typed_version_ms": median_ms(lambda _: invoke([probe, "--version"]), args.repeat),
        "typed_two_archive_batch_ms": median_ms(
            lambda i: invoke([probe, "--batch-only", *sources, directory / f"typed-batch-{i}"]), args.repeat
        ),
        "typed_full_scenarios_ms": median_ms(
            lambda i: invoke([probe, *sources, directory / f"typed-{i}"]), args.repeat
        ),
        "cli_bytes": cli.stat().st_size,
        "probe_bytes": probe.stat().st_size,
        "cancelled_output_bytes": jobs["cancel"]["terminal"]["detail"]["incomplete"]["bytes_written"],
        "corrupt_output_bytes": jobs["corrupt"]["terminal"]["detail"]["bytes_written"],
    }
    if args.rss:
        run, measurements = capture_rss()
        baseline(cli, sources, directory / "rss-cli", run=run)
        metrics["cli_max_child_rss_bytes"] = max(measurements)
        run([probe, "--batch-only", *sources, directory / "rss-probe"])
        metrics["probe_batch_rss_bytes"] = measurements[-1]
    assert [path.read_bytes() for path in sources] == originals
    text = json.dumps(metrics, indent=2) + "\n"
    (directory / "metrics.json").write_text(text, encoding="utf-8")
    print(text, end="")


if __name__ == "__main__":
    main()
