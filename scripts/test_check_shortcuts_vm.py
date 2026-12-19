"""Tests of check_shortcuts_vm.py's case table, parsing and report, which need no VM."""

from __future__ import annotations

import datetime
import io
import json
import plistlib
import random
import re
import sqlite3
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_shortcuts_vm as check  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
README = ROOT / "screenshots/shortcuts/README.md"
INTENTS_SWIFT = ROOT / "crates/shortcuts-macos/swift/Intents.swift"


def intent_parameters() -> dict:
    """Each intent's parameter names, from the extension's Swift source."""
    source = INTENTS_SWIFT.read_text()
    found = {}
    for match in re.finditer(r"struct (\w+Intent): AppIntent.*?\n}\n", source, re.S):
        found[match.group(1)] = set(re.findall(r"@Parameter\((?:[^()]|\([^()]*\))*\)\s*var (\w+):", match.group(0)))
    return found


def passing_run(**changes) -> check.Run:
    values = {"exit": 0, "seconds": 2.0, "kind": "text", "text": "done", "size": 4}
    values.update(changes)
    return check.Run(**values)


class CaseTableTest(unittest.TestCase):
    def test_names_are_unique_shortcut_names(self):
        names = [case.name for case in check.CASES]
        self.assertEqual(len(names), len(set(names)))
        for name in names:
            self.assertRegex(name, r"^af-[a-z0-9-]+$")

    def test_every_readme_row_has_a_case_and_every_case_a_row(self):
        rows = check.readme_rows(README.read_text())
        self.assertGreaterEqual(len(rows), 15)
        covered = {case.row for case in check.CASES}
        self.assertEqual([row for row in rows if row not in covered], [])
        self.assertEqual(sorted(covered - set(rows) - set(check.EXTRA_ROWS)), [])
        self.assertIn(f"{check.ROW_INSTALL}:", README.read_text())

    def test_cases_run_in_the_readme_order(self):
        rows = check.readme_rows(README.read_text())
        order = [rows.index(case.row) for case in check.CASES if case.row in rows]
        self.assertEqual(order, sorted(order))

    def test_steps_use_the_intents_parameters(self):
        parameters = intent_parameters()
        self.assertEqual(set(parameters), set(check.INTENTS.values()))
        for case in check.CASES:
            for index, (kind, values) in enumerate(case.steps):
                with self.subTest(case=case.name, step=index):
                    self.assertLessEqual(set(values), parameters[check.INTENTS[kind]])
                    if check.PREVIOUS in values.values():
                        self.assertGreater(index, 0)
                        self.assertIn(case.steps[index - 1][0], check.RESULT_NAMES)

    def test_a_case_says_what_it_expects(self):
        for case in check.CASES:
            with self.subTest(case=case.name):
                self.assertTrue(case.message or case.any_message or case.exists or case.absent, "nothing to check")
                if case.exit:
                    self.assertTrue(case.message or case.any_message, "a failure needs its message")
                self.assertTrue(set(case.editions) <= {"free", "full"})
                self.assertFalse(case.interrupt_after and case.interrupt_on_stage)
                if case.interrupt_after or case.interrupt_on_stage:
                    self.assertTrue(case.canceled)
                self.assertEqual(bool(case.retry_on), case.retry_seconds > 0)

    def test_editions_pick_their_cases(self):
        free = {case.name for case in check.cases_for("free")}
        full = {case.name for case in check.cases_for("full")}
        self.assertIn("af-7z", free)
        self.assertNotIn("af-7z", full)
        self.assertEqual(free - {"af-7z", "af-preset"}, full)

    def test_the_removal_runs_after_the_other_cases(self):
        setups = [case.setup for case in check.CASES]
        self.assertEqual(setups[-2:], ["remove-app", "reinstall-app"])
        self.assertEqual(set(setups[:-2]), {None})


class ShortcutTest(unittest.TestCase):
    def case(self, name: str) -> check.Case:
        return next(case for case in check.CASES if case.name == name)

    def test_actions_name_the_app_intents(self):
        actions = check.shortcut_actions(self.case("af-make-check"))
        self.assertEqual([action["WFWorkflowActionIdentifier"] for action in actions],
                         ["com.stokaro.arcforge.CreateArchiveIntent", "com.stokaro.arcforge.TestArchiveIntent"])
        create = actions[0]["WFWorkflowActionParameters"]
        self.assertEqual(create["AppIntentDescriptor"],
                         {"AppIntentIdentifier": "CreateArchiveIntent", "BundleIdentifier": "com.stokaro.arcforge",
                          "Name": "ArcForge"})
        self.assertEqual(create["format"], "zip")
        self.assertEqual(create["files"][0]["fileLocation"],
                         {"relativeSubpath": "in/Photos", "WFFileLocationType": "Documents"})
        self.assertEqual(create["folder"]["filename"], "out")

    def test_a_later_action_takes_the_earlier_result(self):
        actions = check.shortcut_actions(self.case("af-extract-chain"))
        archive = actions[1]["WFWorkflowActionParameters"]["archive"]
        self.assertEqual(archive["Value"]["OutputName"], "Archive")
        self.assertEqual(archive["Value"]["OutputUUID"], actions[0]["WFWorkflowActionParameters"]["UUID"])
        self.assertIs(actions[1]["WFWorkflowActionParameters"]["keepBoth"], True)

    def test_uuids_are_stable_and_distinct(self):
        first = check.shortcut_actions(self.case("af-make-check"))
        again = check.shortcut_actions(self.case("af-make-check"))
        self.assertEqual(first, again)
        uuids = [step["WFWorkflowActionParameters"]["UUID"] for case in check.CASES
                 for step in check.shortcut_actions(case)]
        self.assertEqual(len(uuids), len(set(uuids)))

    def test_every_shortcut_serializes(self):
        for case in check.CASES:
            data = plistlib.dumps(check.shortcut_actions(case), fmt=plistlib.FMT_BINARY)
            self.assertEqual(plistlib.loads(data), check.shortcut_actions(case))

    def test_no_password_is_in_a_shortcut(self):
        for case in check.CASES:
            text = json.dumps(check.shortcut_actions(case))
            self.assertNotIn("secret", text)
            self.assertNotIn("password", text.lower())


class DatabaseTest(unittest.TestCase):
    """write_shortcuts against a reduced copy of the Shortcuts schema."""

    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.database = Path(self.folder.name) / "Shortcuts.sqlite"
        connection = sqlite3.connect(self.database)
        connection.create_function("NSCoreDataDATriggerInsertUpdatedAffectedObjectValue", 5, lambda *values: None)
        connection.executescript("""
            CREATE TABLE ZSHORTCUT (Z_PK INTEGER PRIMARY KEY, Z_OPT INTEGER, ZNAME VARCHAR, ZACTIONS INTEGER,
                ZTOMBSTONED INTEGER, ZACTIONCOUNT INTEGER, ZHASSHORTCUTINPUTVARIABLES INTEGER,
                ZMODIFICATIONDATE TIMESTAMP, ZWORKFLOWSUBTITLE VARCHAR);
            CREATE TABLE ZSHORTCUTACTIONS (Z_PK INTEGER PRIMARY KEY, Z_OPT INTEGER, ZDATA BLOB);
            CREATE TRIGGER touched AFTER UPDATE ON ZSHORTCUT BEGIN
                SELECT NSCoreDataDATriggerInsertUpdatedAffectedObjectValue('ZSHORTCUT', 1, NEW.Z_PK, 'a', 0);
            END;
            INSERT INTO ZSHORTCUTACTIONS VALUES (11, 1, x''), (12, 1, x''), (13, 1, x''), (14, 1, x'');
            INSERT INTO ZSHORTCUT (Z_PK, Z_OPT, ZNAME, ZACTIONS, ZTOMBSTONED) VALUES
                (1, 1, 'New Shortcut', 11, 1), (2, 1, 'Comment', 12, NULL), (3, 1, 'Mine', 13, 0),
                (4, 1, 'Comment 1', 14, 0);
        """)
        connection.commit()
        connection.close()

    def tearDown(self):
        self.folder.cleanup()

    def test_fills_the_blanks_in_order(self):
        actions = check.shortcut_actions(check.CASES[0])
        rows = check.write_shortcuts(self.database, {"af-one": actions, "af-two": actions[:1]},
                                     now=check.CORE_DATA_EPOCH + 100)
        self.assertEqual(rows, {"af-one": 2, "af-two": 4})
        connection = sqlite3.connect(self.database)
        shortcuts = connection.execute(
            "SELECT Z_PK, ZNAME, ZACTIONCOUNT, ZMODIFICATIONDATE, ZWORKFLOWSUBTITLE, Z_OPT FROM ZSHORTCUT "
            "ORDER BY Z_PK").fetchall()
        self.assertEqual(shortcuts, [(1, "New Shortcut", None, None, None, 1),
                                     (2, "af-one", 2, 100, "2 actions", 2),
                                     (3, "Mine", None, None, None, 1),
                                     (4, "af-two", 1, 100, "1 actions", 2)])
        data, version = connection.execute("SELECT ZDATA, Z_OPT FROM ZSHORTCUTACTIONS WHERE Z_PK = 12").fetchone()
        connection.close()
        self.assertEqual(plistlib.loads(data), actions)
        self.assertEqual(version, 2)

    def test_refuses_without_enough_blanks(self):
        with self.assertRaisesRegex(RuntimeError, "2 blank shortcuts for 3 cases"):
            check.write_shortcuts(self.database, {"a": [], "b": [], "c": []})


class OutputTest(unittest.TestCase):
    def test_parse_output(self):
        self.assertEqual(check.parse_output(b"", 0), ("none", ""))
        self.assertEqual(check.parse_output(b"Error: Running was cancelled\n", 29),
                         ("error", "Running was cancelled"))
        text = "“Photos.zip” is intact: 6 entries checked.\n".encode()
        self.assertEqual(check.parse_output(text, len(text)), ("text", "“Photos.zip” is intact: 6 entries checked."))
        self.assertEqual(check.parse_output(b"PK\x03\x04\x14\x00\x00", 1 << 30), ("file", f"{1 << 30} bytes"))
        self.assertEqual(check.parse_output(b"plain", 1 << 20), ("file", f"{1 << 20} bytes"))
        self.assertEqual(check.parse_output(b"\xff\xfe", 2), ("file", "2 bytes"))
        progress = b"Running\rError: Running was cancelled\n"
        self.assertEqual(check.parse_output(progress, len(progress)), ("error", "Running was cancelled"))
        self.assertEqual(check.parse_output(b"Error: Running", 1 << 20), ("error", "Running"))

    def test_blank_names(self):
        self.assertTrue(check.is_blank("Comment"))
        self.assertTrue(check.is_blank("Comment 12"))
        self.assertFalse(check.is_blank("Comment it"))
        self.assertFalse(check.is_blank("New Shortcut"))
        self.assertFalse(check.is_blank("af-make-check"))

    def test_parse_log_and_job_times(self):
        entries = [
            {"timestamp": "2026-12-19 10:00:00.000000+0100", "eventMessage": "create starts with 1 files format=tar.bz2"},
            {"timestamp": "2026-12-19 10:03:16.800000+0100", "eventMessage": "create ends: completed , 1 outputs, 0 missing"},
            {"timestamp": "2026-12-19 10:04:00.000000+0100", "eventMessage": "extract starts with 1 files"},
            {"timestamp": "2026-12-19 10:04:01.400000+0100", "eventMessage": check.CANCEL_LINE},
            {"timestamp": "bad", "eventMessage": "ignored"},
        ]
        events = check.parse_log(json.dumps(entries))
        self.assertEqual(len(events), 4)
        self.assertEqual(events[0][0].utcoffset(), datetime.timedelta(hours=1))
        self.assertEqual(check.job_seconds(events), 196.8)
        self.assertEqual(check.cancel_seconds(events), 1.4)
        self.assertEqual(check.parse_log(""), [])
        self.assertEqual(check.parse_log("not json"), [])

    def test_damage_breaks_one_entry(self):
        words = "archive folder photo trip summer beach".split()
        generator = random.Random(7)
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("Photos/a.txt", " ".join(generator.choice(words) for _ in range(5000)))
            archive.writestr("Photos/b.txt", "beach " * 2000)
        damaged = check.damage(buffer.getvalue(), "Photos/a.txt")
        self.assertEqual(len(damaged), len(buffer.getvalue()))
        with zipfile.ZipFile(io.BytesIO(damaged)) as archive:
            self.assertEqual(archive.read("Photos/b.txt"), b"beach " * 2000)
            with self.assertRaises(Exception):
                archive.read("Photos/a.txt")
        with self.assertRaisesRegex(RuntimeError, "no Photos/c.txt"):
            check.damage(buffer.getvalue(), "Photos/c.txt")


class EvaluateTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.documents = Path(self.folder.name)
        for name in ("out", "ex"):
            (self.documents / name).mkdir()

    def tearDown(self):
        self.folder.cleanup()

    def failed(self, checks: list) -> list:
        return [entry["check"] for entry in checks if not entry["ok"]]

    def test_a_good_run_passes(self):
        case = check.Case("af-x", "row", (), message="ok in “{documents}/ex”", exists=("out/a.zip",),
                          absent=("ex/b",), unchanged=("ex",))
        (self.documents / "out/a.zip").write_bytes(b"zip")
        before = {"ex": check.tree(self.documents / "ex")}
        run = passing_run(text=f"ok in “{self.documents}/ex”.")
        self.assertEqual(self.failed(check.evaluate(case, run, self.documents, before, [], False)), [])

    def test_each_difference_fails(self):
        case = check.Case("af-x", "row", (), exit=1, message=("one", "two"), exists=("out/a.zip",),
                          absent=("ex/b",), unchanged=("ex",))
        before = {"ex": check.tree(self.documents / "ex")}
        (self.documents / "ex/b").mkdir()
        (self.documents / "ex/.arcforge-shortcuts-1-1").mkdir()
        (self.documents / "ex/.DS_Store").write_bytes(b"")
        run = passing_run(text="one", timed_out=True)
        checks = check.evaluate(case, run, self.documents, before, [], True)
        self.assertEqual(self.failed(checks), ["finished", "exit status", "message", "out/a.zip exists",
                                               "ex/b absent", "ex unchanged", "no hidden files left",
                                               "ArcForge itself did not start"])
        unchanged = next(entry for entry in checks if entry["check"] == "ex unchanged")
        self.assertIn(".arcforge-shortcuts-1-1", unchanged["detail"])

    def test_any_message_takes_one_of_its_texts(self):
        case = check.Case("af-x", "row", (), exit=1, any_message=("first", "second"))
        checks = check.evaluate(case, passing_run(exit=1, kind="error", text="the second one"), self.documents, {},
                                [], False)
        self.assertEqual(self.failed(checks), [])
        checks = check.evaluate(case, passing_run(exit=1, kind="error", text="other"), self.documents, {}, [], False)
        self.assertEqual(self.failed(checks), ["message"])

    def test_cancel_and_long_job_checks_read_the_log(self):
        case = check.Case("af-x", "row", (), exit=1, message="Running was cancelled", canceled=True,
                          cancel_within=2, min_job_seconds=65)
        start = datetime.datetime(2026, 12, 19, 10, tzinfo=datetime.timezone.utc)
        events = [(start, "extract starts with 1 files"),
                  (start + datetime.timedelta(seconds=3), check.CANCEL_LINE),
                  (start + datetime.timedelta(seconds=4), "extract ends: canceled canceled, 0 outputs, 0 missing")]
        run = passing_run(exit=1, kind="error", text="Running was cancelled")
        checks = check.evaluate(case, run, self.documents, {}, events, False)
        self.assertEqual(self.failed(checks), ["canceled within 2 s of the start",
                                               "the job ran past 65 s and completed"])
        self.assertEqual(self.failed(check.evaluate(case, run, self.documents, {}, [], False)),
                         ["the extension saw the stop", "the job ended canceled", "canceled within 2 s of the start",
                          "the job ran past 65 s and completed"])


class ReportTest(unittest.TestCase):
    def report(self, **changes) -> dict:
        report = {
            "install": [{"check": "registered after the first open", "ok": True, "detail": ""}],
            "comparisons": [{"check": "Photos.zip is byte-identical to the CLI's", "ok": True, "detail": "4d81"}],
            "cases": [{"name": "af-make-check", "exit": 0, "seconds": 3.2, "output": "“Photos.zip” is intact",
                       "checks": [{"check": "exit status", "ok": True, "detail": "0, expected 0"}]}],
        }
        report.update(changes)
        return report

    def test_a_clean_report_passes(self):
        report = self.report()
        self.assertTrue(check.report_ok(report))
        rows = check.summarize(report)
        self.assertEqual([row[:2] for row in rows], [("registered after the first open", "pass"),
                                                     ("Photos.zip is byte-identical to the CLI's", "pass"),
                                                     ("af-make-check", "pass")])
        text = check.table(rows)
        self.assertTrue(text.splitlines()[0].startswith("case"))
        self.assertIn("af-make-check", text)

    def test_any_failure_fails_the_report(self):
        failed_case = self.report()
        failed_case["cases"][0]["checks"].append({"check": "message", "ok": False, "detail": "text: 'other'"})
        self.assertFalse(check.report_ok(failed_case))
        self.assertEqual(check.summarize(failed_case)[-1][1:2], ("FAIL",))
        self.assertIn("message: text: 'other'", check.summarize(failed_case)[-1][4])
        failed_install = self.report(install=[{"check": "registered", "ok": False, "detail": ""}])
        self.assertFalse(check.report_ok(failed_install))
        self.assertFalse(check.report_ok(self.report(error="RuntimeError: no blanks")))
        self.assertEqual(check.summarize(self.report(error="RuntimeError: no blanks"))[-1][:2], ("check", "FAIL"))
        self.assertFalse(check.report_ok(self.report(cases=[])))

    def test_readme_rows_reads_only_the_runs_table(self):
        text = ("## Example\n\n| Shortcut | Result |\n| --- | --- |\n| other | x |\n\n"
                "## Runs from the `shortcuts` command\n\nIntro.\n\n| Shortcut | Result |\n| --- | --- |\n"
                "| First run | Exit 0, \"a | b\" |\n| Second | Exit 1 |\n\nAfter.\n\n## Next\n\n| Late | x |\n")
        self.assertEqual(check.readme_rows(text), ["First run", "Second"])


class HostTest(unittest.TestCase):
    def test_only_a_disposable_mac_runs_the_guest(self):
        self.assertTrue(check.disposable_mac({"ARCFORGE_DISPOSABLE_MAC": "1"}))
        self.assertFalse(check.disposable_mac({}))
        self.assertFalse(check.disposable_mac({"ARCFORGE_DISPOSABLE_MAC": "yes"}))

    def test_find_package(self):
        with tempfile.TemporaryDirectory() as folder:
            dist = Path(folder)
            with self.assertRaises(SystemExit):
                check.find_package(dist)
            package = dist / "arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip"
            package.write_bytes(b"")
            (dist / "arcforge-cli-0.1.0-dev-aarch64-apple-darwin.zip").write_bytes(b"")
            self.assertEqual(check.find_package(dist), package)
            self.assertEqual(check.find_package(package), package)
            (dist / "arcforge-0.2.0-aarch64-apple-darwin-free.zip").write_bytes(b"")
            with self.assertRaises(SystemExit):
                check.find_package(dist)


if __name__ == "__main__":
    unittest.main()
