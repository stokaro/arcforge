"""Generate original fixtures and exercise the Linux preview study's wire contract."""

import io
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import warnings
import zipfile


TITLE = "Café & Ångström — февраль.zip"
PAYLOAD = b"Contents must stay out of preview metadata."
HELPER = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug/examples/linux_archive_preview"


def archive(names):
    body = io.BytesIO()
    with zipfile.ZipFile(body, "w") as out, warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Duplicate name:", UserWarning)
        for name in names:
            out.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 11, 0, 0)), b"" if name.endswith("/") else PAYLOAD)
    return body.getvalue()


def flagged(*, encrypted=False):
    """Simulate metadata flags only. The payload is plain test data."""
    data = bytearray(archive(["Field notes.txt"]))
    directory = data.index(b"PK\1\2")
    for pos in (6, directory + 8):
        if encrypted:
            struct.pack_into("<H", data, pos, 1)
        else:
            struct.pack_into("<H", data, pos + 2, 99)
    return bytes(data)


def samples():
    yield TITLE, archive(["Notes.txt", "Plans/Tuesday.txt", "Plans/Archive/Report.pdf", "Plans/._hidden",
                          "Plans/Tuesday.txt", "Fonts/"])
    yield "Lookalikes.zip", archive(["A", "A", "A  ·  #1"])
    yield "Two.zip", archive(["February/Résumé.txt", "February/Сводка.txt"])
    yield "Empty.zip", archive([])
    yield "Names.zip", archive(["bad-ä/file", "a//b", "line\nbreak", "a\u202eb"]).replace(b"bad-\xc3\xa4", b"bad-\xff\xfe")
    yield "Encrypted flag.zip", flagged(encrypted=True)
    yield "Unknown codec.zip", flagged()
    yield "Damaged.zip", archive(["Note.txt"])[:-13]
    yield "Other.zip", b"Original text document"
    yield "Partial.zip", archive([f"record-{i:03}.txt" for i in range(260)])
    yield "Too many.zip", archive([f"entry-{i}.txt" for i in range(2049)])
    yield "Deep.zip", archive(["Read me", "Folder/" * 16 + "Page"])


def write_samples(folder):
    folder.mkdir()
    for name, data in samples():
        (folder / name).write_bytes(data)


class Preview(unittest.TestCase):
    def setUp(self):
        session = tempfile.TemporaryDirectory()
        self.addCleanup(session.cleanup)
        self.root = Path(session.name)
        self.sample = self.root / "sample"
        write_samples(self.sample)

    def read(self, name):
        path = self.sample / name
        before = path.stat()
        result = subprocess.run([HELPER.resolve(), path.as_uri()], capture_output=True, check=True, timeout=5,
                                env={"TMPDIR": str(self.root)}, cwd=self.root)
        self.assertEqual(result.stderr, b"")
        self.assertLessEqual(len(result.stdout), 1 << 20)
        self.assertNotIn(PAYLOAD, result.stdout)
        self.assertEqual(path.stat().st_mtime_ns, before.st_mtime_ns)
        self.assertEqual(list(self.root.iterdir()), [self.sample])
        data = json.loads(result.stdout)
        self.assertEqual(data["version"], 1)
        return data

    def test_exact_record_ids_and_hidden_counts_survive_a_round_trip(self):
        original = (self.sample / TITLE).read_bytes()
        reply = self.read(TITLE)
        self.assertEqual(reply["state"]["kind"], "complete")
        self.assertEqual((reply["loaded"], reply["total"], reply["visible"]), (6, 6, 5))
        rows = reply["rows"]
        self.assertEqual(len(rows), 8)
        self.assertEqual([r["entry"] for r in rows if r["label"] == "Tuesday.txt"], [1, 4])
        report = next(r for r in rows if r["entry"] == 2)
        folder = rows[report["parent"]]
        self.assertEqual((folder["label"], rows[folder["parent"]]["label"]), ("Archive", "Plans"))
        self.assertIsNone(folder["modified"])
        self.assertIsNone(folder["size"])
        self.assertEqual(report["size"], str(len(PAYLOAD)))
        self.assertEqual([r["entry"] for r in rows if r["hidden"]], [3])
        self.assertEqual((self.sample / TITLE).read_bytes(), original)

    def test_metacharacters_and_non_ascii_names_arrive_literally(self):
        path = "α & 50% 'β' — Říjen # %2F ? +.zip"
        (self.sample / path).write_bytes(archive(["Two.txt"]))
        self.assertEqual(self.read(path)["rows"][0]["label"], "Two.txt")

    @unittest.skipUnless(sys.platform.startswith("linux"), "Linux byte filenames")
    def test_linux_helper_preserves_non_utf8_filenames(self):
        path = os.fsdecode(b"literal & % \xff.zip")
        (self.sample / path).write_bytes(archive(["One.txt"]))
        self.assertEqual(self.read(path)["rows"][0]["label"], "One.txt")

    def test_only_canonical_local_file_uris_are_accepted(self):
        valid = (self.sample / "Two.zip").as_uri()
        for bad in (valid.replace("file://", "file://elsewhere"), "https://example.invalid/Two.zip",
                    "file:///tmp/%G0.zip", "file:///tmp/%", "file:///tmp/%00.zip", "file:////host/file",
                    valid + "?x", valid + "#p", valid.replace("/Two", "/%2E%2e/Two"),
                    valid.replace("/Two", "%2FTwo")):
            with self.subTest(bad=bad):
                result = subprocess.run([HELPER.resolve(), bad], capture_output=True, timeout=5)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, b"")

    def test_names_are_display_text_and_unstructured_records_stay_at_the_root(self):
        reply = self.read("Names.zip")
        self.assertEqual(reply["total"], 4)
        self.assertTrue(all(r["parent"] is None for r in reply["rows"]))
        self.assertEqual([r["entry"] for r in reply["rows"] if r["unstructured"]], [0, 1])
        for row in reply["rows"]:
            self.assertNotRegex(row["label"], "[\n\u202e]")

    def test_listing_does_not_promote_payload_capabilities(self):
        for name, encrypted in (("Encrypted flag.zip", True), ("Unknown codec.zip", False)):
            with self.subTest(name=name):
                row = self.read(name)["rows"][0]
                self.assertEqual(row["encrypted"], encrypted)
                self.assertEqual(row["payload"]["kind"], "unavailable")

    def test_partial_is_distinct_from_empty_or_unavailable(self):
        self.assertEqual(self.read("Empty.zip")["state"]["kind"], "empty")
        for name, count, total in (("Partial.zip", 256, 260), ("Deep.zip", 1, 2)):
            result = self.read(name)
            self.assertEqual(result["state"]["kind"], "partial")
            self.assertEqual((result["loaded"], result["total"]), (count, total))
        for name in ("Other.zip", "Damaged.zip", "Too many.zip"):
            self.assertEqual(self.read(name)["state"]["kind"], "unavailable")
        self.assertEqual(self.read("Too many.zip")["state"]["reason"]["kind"], "limit")

    def test_a_link_fifo_or_large_file_is_not_read(self):
        (self.sample / "Link.zip").symlink_to(self.sample / TITLE)
        os.mkfifo(self.sample / "Pipe.zip")
        with (self.sample / "Large.zip").open("xb") as stream:
            stream.truncate((64 << 20) + 1)
        for name in ("Link.zip", "Pipe.zip", "Large.zip"):
            reply = self.read(name)
            self.assertEqual(reply["state"]["kind"], "unavailable")
            self.assertEqual(reply["rows"], [])
        self.assertEqual(self.read("Large.zip")["state"]["reason"]["kind"], "limit")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--fixtures":
        write_samples(Path(sys.argv[2]))
    else:
        unittest.main()
