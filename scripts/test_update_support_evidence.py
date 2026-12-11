"""Tests for update_support_evidence.py: what it refuses to record."""

import contextlib
import io
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import update_support_evidence as update  # noqa: E402

REVISION = "a" * 40
TARGETS = [
    item["target"]
    for item in json.loads((update.ROOT / "release" / "targets.json").read_text(encoding="utf-8"))["targets"]
]
ZIP_CASES = ["zip/reference/list", "zip/reference/test", "zip/inputs/create"]
EMPTY = {"schema": update.EVIDENCE_SCHEMA, "version": 1, "sets": []}


def case(identifier):
    item = {"id": identifier, "operation": identifier.rsplit("/", 1)[1], "outcome": "passed"}
    if item["operation"] == "create":
        item["independent_reader"] = {"name": "CPython zipfile", "version": "3", "outcome": "passed"}
    return item


def report(target):
    cases = [case(identifier) for identifier in [*ZIP_CASES, "gzip/reference/list"]]
    return {
        "schema": update.REPORT_SCHEMA,
        "version": 1,
        "manifest_sha256": "b" * 64,
        "source": {"revision": REVISION, "dirty": False},
        "target": target,
        "passed": len(cases),
        "failed": 0,
        "evidence": [
            {"id": "zip", "inputs_sha256": "c" * 64, "cases": ZIP_CASES},
            {"id": "split-zip", "inputs_sha256": "d" * 64, "cases": []},
        ],
        "cases": cases,
    }


class Fixture(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)
        self.evidence = self.folder / "evidence.json"
        self.evidence.write_text(json.dumps(EMPTY), encoding="utf-8")
        self.reports = {target: report(target) for target in TARGETS}
        for patch in (
            mock.patch.object(update, "EVIDENCE", self.evidence),
            mock.patch.object(update, "ROOT", self.folder),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def paths(self):
        paths = []
        for target, value in self.reports.items():
            path = self.folder / f"{target}.json"
            path.write_text(json.dumps(value), encoding="utf-8")
            paths.append(str(path))
        return paths

    def run_script(self, *arguments):
        """The script's exit message, or None when it finished."""
        with (
            mock.patch.object(sys, "argv", ["update_support_evidence.py", *arguments]),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            try:
                update.main()
            except SystemExit as stopped:
                return str(stopped)
        return None

    def recorded(self):
        return {item["id"]: item for item in json.loads(self.evidence.read_text(encoding="utf-8"))["sets"]}

    def assert_refused(self, message, *arguments):
        problem = self.run_script(*(arguments or self.paths()))
        self.assertIsNotNone(problem, "the reports were recorded")
        self.assertIn(message, problem)
        self.assertEqual(self.recorded(), {}, "nothing is recorded from refused reports")


class ReportTests(Fixture):
    def test_records_every_set_on_every_release_target(self):
        self.assertIsNone(self.run_script(*self.paths()))
        recorded = self.recorded()
        self.assertEqual(sorted(recorded), ["split-zip", "zip"])
        self.assertEqual(recorded["zip"]["targets"], sorted(TARGETS))
        self.assertEqual(recorded["zip"]["revision"], REVISION)
        self.assertNotIn("translated", recorded["zip"])
        self.assertIsNone(self.run_script("--check", *self.paths()))

    def test_records_the_target_that_ran_translated(self):
        self.reports["x86_64-apple-darwin"]["translation"] = "rosetta-2"
        self.assertIsNone(self.run_script(*self.paths()))
        self.assertEqual(
            self.recorded()["zip"]["translated"], {"x86_64-apple-darwin": "rosetta-2"}
        )

    def test_refuses_a_report_without_one_of_the_sets(self):
        self.reports["x86_64-unknown-linux-gnu"]["evidence"].pop()
        self.assert_refused("split-zip")

    def test_refuses_one_target_of_six(self):
        self.reports = {"aarch64-apple-darwin": self.reports["aarch64-apple-darwin"]}
        self.assert_refused("x86_64-pc-windows-msvc")

    def test_refuses_a_report_without_the_cases_of_a_set(self):
        value = self.reports["aarch64-apple-darwin"]
        value["cases"] = [item for item in value["cases"] if not item["id"].startswith("zip")]
        value["passed"] = len(value["cases"])
        self.assert_refused("zip/reference/list")

    def test_refuses_a_set_whose_write_no_independent_reader_read(self):
        for reader in (None, {"name": "", "version": "", "outcome": "unavailable", "reason": "missing"}):
            with self.subTest(reader=reader):
                for item in self.reports["x86_64-unknown-linux-gnu"]["cases"]:
                    if item["id"] == "zip/inputs/create":
                        item["independent_reader"] = reader
                self.assert_refused("zip/inputs/create")

    def test_refuses_a_failed_case_the_totals_do_not_show(self):
        self.reports["x86_64-unknown-linux-gnu"]["cases"][3]["outcome"] = "failed"
        self.assert_refused("gzip/reference/list")

    def test_refuses_reports_that_disagree(self):
        self.reports["x86_64-unknown-linux-gnu"]["manifest_sha256"] = "e" * 64
        self.assert_refused("manifest")


class RunTests(Fixture):
    def from_run(self, conclusion):
        def fake(command, **options):
            if command[:3] == ["gh", "run", "view"]:
                fields = {
                    "url": "https://github.com/stokaro/arcforge/actions/runs/1",
                    "conclusion": conclusion,
                    "headSha": REVISION,
                }
                wanted = command[command.index("--json") + 1].split(",")
                output = json.dumps({name: fields[name] for name in wanted})
                if "--jq" in command:
                    output = fields["url"] + "\n"
                return subprocess.CompletedProcess(command, 0, output, "")
            folder = pathlib.Path(command[command.index("--dir") + 1])
            for target, value in self.reports.items():
                (folder / f"conformance-{target}").mkdir()
                path = folder / f"conformance-{target}" / f"{target}.json"
                path.write_text(json.dumps(value), encoding="utf-8")
            return subprocess.CompletedProcess(command, 0, "", "")

        return mock.patch.object(subprocess, "run", side_effect=fake)

    def test_records_a_successful_run_with_its_address(self):
        with self.from_run("success"):
            self.assertIsNone(self.run_script("--from-run", "1"))
        self.assertEqual(
            self.recorded()["zip"]["runs"], ["https://github.com/stokaro/arcforge/actions/runs/1"]
        )

    def test_refuses_a_run_that_did_not_succeed(self):
        for conclusion in ("failure", "cancelled", ""):
            with self.subTest(conclusion=conclusion), self.from_run(conclusion):
                self.assert_refused("success", "--from-run", "1")


if __name__ == "__main__":
    unittest.main()
