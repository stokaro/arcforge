"""Tests for the ouch benchmark driver's commands, round-trip checks and tables."""

import hashlib
import io
import os
from pathlib import Path
import stat
import sys
import tarfile
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))

import benchmark_ouch_comparison as bench  # noqa: E402


def make_tree(root):
    (root / "compiler" / "rustc" / "src").mkdir(parents=True)
    (root / "compiler" / "empty").mkdir()
    (root / "compiler" / "rustc" / "src" / "main.rs").write_bytes(b"fn main() {}\n")
    (root / "compiler" / "README.md").write_bytes(b"compiler\n")
    os.symlink("README.md", root / "compiler" / "LICENSE")


def write_tar(path, root, mode="w"):
    with tarfile.open(path, mode) as archive:
        archive.add(root / "compiler", arcname="compiler")


def write_zip(path, root, change=None):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for current, folders, files in os.walk(root / "compiler"):
            for name in sorted(folders + files):
                item = Path(current) / name
                arcname = item.relative_to(root).as_posix()
                if item.is_symlink():
                    info = zipfile.ZipInfo(arcname)
                    info.external_attr = (stat.S_IFLNK | 0o777) << 16
                    archive.writestr(info, os.readlink(item))
                elif item.is_dir():
                    archive.writestr(arcname + "/", b"")
                else:
                    data = item.read_bytes()
                    archive.writestr(arcname, change if change and arcname.endswith("main.rs") else data)


class Commands(unittest.TestCase):
    def test_each_case_times_arcforge_ouch_and_the_system_tool(self):
        found = {case.id: case for case in bench.cases()}
        self.assertEqual(tuple(found), bench.CASE_IDS)
        for case in found.values():
            tools = [row.tool for row in case.rows]
            self.assertEqual(tools.count("arcforge"), 1 if case.kind == "create" else 2, case.id)
            self.assertEqual(case.rows[0].command.split()[:2], ["afc", case.kind])
            self.assertIn("ouch", tools)
            self.assertIn("system", tools)
            names = [row.name for row in case.rows]
            self.assertEqual(len(names), len(set(names)), case.id)
            for row in case.rows:
                self.assertTrue(row.command.split()[0] in {"afc", "ouch", "tar", "zip", "unzip"}, row.command)
                self.assertIn(case.archive, row.command)

    def test_ouchs_own_commands_are_kept_word_for_word(self):
        commands = {row.command for case in bench.cases() for row in case.rows}
        for command in ("ouch compress rust output.tar", "tar -cvf output.tar rust",
                        "ouch decompress input.tar --dir output", "tar -xv -C output -f input.tar",
                        "ouch compress compiler output.tar.gz", "tar -cvzf output.tar.gz compiler",
                        "ouch decompress input.tar.gz --dir output", "tar -xvz -C output -f input.tar.gz",
                        "ouch compress compiler output.zip", "zip output.zip -r compiler",
                        "ouch decompress input.zip --dir output", "unzip input.zip -d output"):
            self.assertIn(command, commands)

    def test_every_command_that_prints_names_has_a_quiet_variant(self):
        for case in bench.cases():
            for tool in ("ouch", "system"):
                rows = [row for row in case.rows if row.tool == tool]
                self.assertEqual(sorted(row.prints_names for row in rows), [False, True], case.id)

    def test_extraction_starts_from_a_missing_or_empty_folder(self):
        for case in bench.cases():
            for row in case.rows:
                if case.kind == "extract":
                    self.assertTrue(row.prepare.startswith("rm -rf output"), row.prepare)
                    self.assertEqual("mkdir output" in row.prepare, " -C output " in row.command, row.command)
                else:
                    self.assertEqual(row.prepare, f"rm -f {case.archive}")

    def test_hyperfine_runs_ouchs_settings_without_a_shell(self):
        case = bench.cases()[1]
        argv = bench.hyperfine_argv(Path("/hf"), case, case.rows, Path("/raw"), 4, None)
        self.assertEqual(argv[argv.index("--warmup") + 1], "4")
        self.assertEqual(argv[argv.index("--shell") + 1], "none")
        self.assertNotIn("--runs", argv)
        self.assertEqual(argv[-len(case.rows):], [row.command for row in case.rows])
        names = [argv[index + 1] for index, item in enumerate(argv) if item == "--command-name"]
        prepares = [argv[index + 1] for index, item in enumerate(argv) if item == "--prepare"]
        self.assertEqual(names, [row.name for row in case.rows])
        self.assertEqual(prepares, [row.prepare for row in case.rows])
        self.assertIn("/raw/tar-extract.json", argv)


class RoundTrip(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)
        make_tree(self.root)
        self.expected = bench.tree_inventory(self.root / "compiler", "compiler")

    def tearDown(self):
        self.directory.cleanup()

    def test_the_input_inventory_has_files_folders_and_links(self):
        self.assertEqual(self.expected["compiler/LICENSE"], ("link", "README.md"))
        self.assertEqual(self.expected["compiler/empty"], ("dir", ""))
        self.assertEqual(self.expected["compiler/rustc/src/main.rs"],
                         ("file", hashlib.sha256(b"fn main() {}\n").hexdigest()))

    def test_tar_and_gzip_readers_reproduce_the_tree(self):
        write_tar(self.root / "a.tar", self.root)
        write_tar(self.root / "a.tar.gz", self.root, "w:gz")
        for name, form in (("a.tar", "tar"), ("a.tar.gz", "tar.gz")):
            found, details = bench.archive_details(self.root / name, form)
            self.assertEqual(bench.differences(self.expected, found)["count"], 0, name)
            self.assertEqual(details["bytes"], (self.root / name).stat().st_size)
        self.assertEqual(details["gzip_os"], 255)

    def test_metadata_covers_files_and_empty_folders_and_ignores_link_targets(self):
        path = self.root / "compiler"
        for member in [path, *path.rglob("*")]:
            if not member.is_symlink():
                member.chmod(0o750 if member.is_dir() else 0o440)
                os.utime(member, (1_500_000_000, 1_500_000_000))
        archive = self.root / "input.tar.gz"
        write_tar(archive, self.root, "w:gz")
        records = bench.archive_metadata(archive, "tar.gz")
        self.assertNotIn("compiler/LICENSE", records)
        check = bench.extracted_metadata(self.root, records)
        self.assertEqual(check["dir"]["mtime_checked"], 4)
        self.assertEqual(check["file"]["mode_checked"], 2)
        self.assertEqual(check["mismatches"], 0)
        shifted = 1_500_000_000_500_000_000
        os.utime(path / "empty", ns=(shifted, shifted))
        (path / "README.md").chmod(0o640)
        check = bench.extracted_metadata(self.root, records)
        self.assertEqual(check["dir"]["mtime_mismatches"], 1)
        self.assertEqual(check["file"]["mode_mismatches"], 1)
        self.assertEqual(check["mismatches"], 2)

    def test_tar_metadata_reads_fractional_pax_seconds_before_rounding(self):
        path = self.root / "decimal.tar"
        with tarfile.open(path, "w", format=tarfile.PAX_FORMAT) as out:
            for name, value in (("after", "1700000000.999999999"), ("before", "-1.25")):
                entry = tarfile.TarInfo(name)
                entry.pax_headers = {"mtime": value}
                out.addfile(entry)
        records = bench.archive_metadata(path, "tar")
        self.assertEqual(records["after"][1], 1_700_000_000)
        self.assertEqual(records["before"][1], -2)

    def test_zip_uses_explicit_utc_and_safe_permissions(self):
        path = self.root / "input.zip"
        entry = zipfile.ZipInfo("compiler/README.md")
        entry.create_system = 3
        entry.external_attr = (stat.S_IFREG | 0o4666) << 16
        entry.extra = bytes.fromhex("34 12 01 00 04 55 54 05 00 01 00 2f 68 59")
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr(entry, b"compiler\n")
        records = bench.archive_metadata(path, "zip")
        target = self.root / entry.filename
        os.utime(target, (1_500_000_000, 1_500_000_000))
        target.chmod(0o644)
        check = bench.extracted_metadata(self.root, records)
        self.assertEqual(check["file"]["mtime_checked"], 1)
        self.assertEqual(check["file"]["mode_checked"], 1)
        self.assertEqual(check["mismatches"], 0)
        self.assertIsNone(bench.zip_utc(b""))
        self.assertIsNone(bench.zip_utc(bytes.fromhex("55 54 05 00 01 00 00 00 80")))
        with self.assertRaises(ValueError):
            bench.zip_utc(bytes.fromhex("55 54 05 00 01 00"))

    def test_zip_reader_reproduces_the_tree_and_counts_methods(self):
        write_zip(self.root / "a.zip", self.root)
        found, details = bench.archive_details(self.root / "a.zip", "zip")
        self.assertEqual(bench.differences(self.expected, found)["count"], 0)
        self.assertEqual(sum(details["zip_methods"].values()), 6)

    def test_a_changed_file_is_reported(self):
        write_zip(self.root / "b.zip", self.root, change=b"fn main() { panic!() }\n")
        found, _ = bench.archive_details(self.root / "b.zip", "zip")
        mismatch = bench.differences(self.expected, found)
        self.assertEqual(mismatch["count"], 1)
        self.assertEqual(mismatch["first"][0]["path"], "compiler/rustc/src/main.rs")

    def test_a_missing_empty_folder_is_reported(self):
        os.rmdir(self.root / "compiler" / "empty")
        write_tar(self.root / "c.tar", self.root)
        found, _ = bench.archive_details(self.root / "c.tar", "tar")
        self.assertEqual(bench.differences(self.expected, found)["first"][0]["path"], "compiler/empty")

    def test_a_damaged_gzip_trailer_is_an_error(self):
        write_tar(self.root / "d.tar.gz", self.root, "w:gz")
        data = bytearray((self.root / "d.tar.gz").read_bytes())
        data[-8] ^= 0xFF
        (self.root / "d.tar.gz").write_bytes(bytes(data))
        with self.assertRaises((OSError, EOFError, tarfile.TarError)):
            bench.archive_details(self.root / "d.tar.gz", "tar.gz")

    def test_unsafe_and_duplicate_members_are_refused(self):
        found = {}
        with self.assertRaises(ValueError):
            bench.add_member(found, "../escape", ("file", "x"))
        bench.add_member(found, "a/b", ("file", "x"))
        with self.assertRaises(ValueError):
            bench.add_member(found, "a/b", ("file", "y"))
        self.assertEqual(found["a"], ("dir", ""))

    def test_an_extracted_tree_must_hold_only_the_input_folder(self):
        output = self.root / "output"
        output.mkdir()
        os.symlink(self.root / "compiler", output / "compiler")
        (output / "stray").write_bytes(b"")
        with self.assertRaises(ValueError):
            bench.extracted_inventory(output, "compiler")

    def test_tar_dialects(self):
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w", format=tarfile.GNU_FORMAT) as archive:
            archive.add(self.root / "compiler" / "README.md", arcname="README.md")
        self.assertEqual(bench.tar_dialect(buffer.getvalue()[:512]), "GNU")
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w", format=tarfile.PAX_FORMAT) as archive:
            archive.add(self.root / "compiler" / "README.md", arcname="README.md")
        self.assertEqual(bench.tar_dialect(buffer.getvalue()[:512]), "POSIX ustar or pax")


class Package(unittest.TestCase):
    def test_the_sidecar_must_match(self):
        with tempfile.TemporaryDirectory() as directory:
            package = Path(directory) / "arcforge-0.1.0-x86_64-unknown-linux-gnu.tar.gz"
            package.write_bytes(b"package")
            sidecar = package.with_name(package.name + ".sha256")
            sidecar.write_text(f"{hashlib.sha256(b'package').hexdigest()}  {package.name}\n")
            self.assertEqual(bench.check_sidecar(package), hashlib.sha256(b"package").hexdigest())
            sidecar.write_text(f"{'0' * 64}  {package.name}\n")
            with self.assertRaises(ValueError):
                bench.check_sidecar(package)


def summary(mean, low, high):
    def metric(value):
        return {"mean": value, "stddev": value / 100, "min": value, "max": value, "count": 10}

    wall = {"mean": mean, "stddev": 0.01, "min": low, "max": high, "count": 10}
    return {"time_wall_clock": wall, "time_cpu": metric(mean * 2), "time_user": metric(mean * 1.5),
            "time_system": metric(mean / 2), "memory_peak_resident": metric(8 << 20)}


class Tables(unittest.TestCase):
    def test_relative_time_is_against_the_fastest_command(self):
        export = {"results": [
            {"name": "afc", "command": "afc create output.tar rust", "summary": summary(0.5, 0.45, 0.55)},
            {"name": "tar", "command": "tar -cvf output.tar rust", "summary": summary(0.25, 0.24, 0.27)},
        ]}
        rows = bench.summarize(export)
        self.assertEqual([round(row["relative"], 2) for row in rows], [2.0, 1.0])
        self.assertAlmostEqual(rows[0]["cpu_per_wall"], 2.0)
        record = {"id": "tar-create", "rows": [
            {"command": "afc create output.tar rust", "validation": {"round_trip": True, "bytes": 1234567},
             "timing": rows[0]},
            {"command": "tar -cvf output.tar rust", "validation": {"round_trip": True, "bytes": 1234568},
             "timing": rows[1]},
            {"command": "ouch compress rust output.tar", "validation": {"round_trip": False, "bytes": 99}},
        ]}
        table = bench.results_table([record]).splitlines()
        self.assertEqual(table[2], "| TAR create | `afc create output.tar rust` | 500.0 ms ± 10.0 ms | 450.0 ms "
                                   "| 550.0 ms | 2.00 | 2.00 | 1,234,567 |")
        self.assertEqual(table[4], "| TAR create | `ouch compress rust output.tar` | failed round trip | | | | | 99 |")

    def test_extraction_rows_show_the_shared_archive_size(self):
        export = {"results": [{"name": "afc", "command": "afc extract input.zip -o output",
                               "summary": summary(1.5, 1.4, 1.6)}]}
        row = bench.summarize(export)[0]
        record = {"id": "zip-extract", "archive_bytes": 4096, "rows": [
            {"command": "afc extract input.zip -o output", "validation": {"round_trip": True}, "timing": row}]}
        self.assertEqual(bench.results_table([record]).splitlines()[2],
                         "| ZIP extract | `afc extract input.zip -o output` | 1.500 s ± 10.0 ms | 1.400 s | 1.600 s "
                         "| 1.00 | 2.00 | 4,096 |")


if __name__ == "__main__":
    unittest.main()
