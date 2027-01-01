#!/usr/bin/env python3
"""Check ArcForge's Shortcuts actions in a disposable macOS test VM.

The check reproduces the table "Runs from the `shortcuts` command" in
screenshots/shortcuts/README.md, and the install, removal and CLI
comparisons after it. Every row of that table has a case in CASES; a new
action or a new behavior adds a row there.

    vm 15|26|27 ...  on a developer Mac: for each macOS version, clone its
                  golden image with scripts/macos_test_vm.py, copy the
                  package and this check into the clone, run `guest` there,
                  copy the report out and delete the clone
    guest         in the VM: install the app, write the test files and the
                  shortcuts, run every case and write report.json
    cases         print the cases and the README rows they reproduce

Example, after `cargo xtask package --target aarch64-apple-darwin --variant
free --release`:

    python3 scripts/check_shortcuts_vm.py --host vcluster-buster vm 26 15 \\
      --package dist-free/arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip

The results go to target/shortcuts-vm/macos-VERSION (or --output): vm.json
from macos_test_vm.py, and report/report.json, report/extension.log and
report/prompts.json from the guest. The check prints a table of the cases
and exits nonzero when any case or check fails.

`guest` changes the Mac it runs on: it installs into /Applications,
writes into ~/Documents, adds shortcuts by writing the Shortcuts database,
and presses buttons in Shortcuts' consent windows. It runs only where
ARCFORGE_DISPOSABLE_MAC=1 says the Mac is disposable, which `vm` sets in
the clone.

The test shortcuts are written into ~/Library/Shortcuts/Shortcuts.sqlite.
This is for test machines only. Shortcuts imports only signed .shortcut
files, and signing one needs an Apple Account, which the test VMs do not
have. The app must make each shortcut itself, so that its library lists
it, so the check first makes blank shortcuts in the Shortcuts window (New
Shortcut, one Comment action) and then replaces their names and actions.

Python 3.9 or later; no third-party modules. The interface helper,
check_shortcuts_vm_ui.swift, is compiled in the VM.
"""

from __future__ import annotations

import argparse
import dataclasses
import datetime
import hashlib
import json
import os
from pathlib import Path
import plistlib
import random
import re
import shlex
import shutil
import signal
import sqlite3
import subprocess
import sys
import threading
import time
import uuid
import zipfile
import zlib

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = Path(__file__).resolve()
UI_HELPER = SCRIPT.with_name("check_shortcuts_vm_ui.swift")

APP_BUNDLE_ID = "com.stokaro.arcforge"
EXTENSION_ID = "com.stokaro.arcforge.shortcuts"
INSTALLED = Path("/Applications/ArcForge.app")
EXTENSION_PATH = INSTALLED / "Contents/Extensions/ArcForgeShortcuts.appex"
LOG_SUBSYSTEM = "com.stokaro.arcforge.shortcuts"
GUEST_DIR = "arcforge-shortcuts-check"
STAGE_PREFIX = ".arcforge-shortcuts-"
BLOB_BYTES = 1500 << 20
BLANK_NAME = "Comment"
CONSENT_BUTTONS = ("Always Allow", "Allow", "OK")
CANCEL_LINE = "Shortcuts stopped waiting; the job is canceled"
CANCEL_REQUEST = "Shortcuts requested cancellation"
# The time macOS gives an extension without an activity, measured for #73.
EXTENSION_LIMIT_SECONDS = 65

PREVIOUS = "@previous"
INTENTS = {
    "create": "CreateArchiveIntent",
    "extract": "ExtractArchiveIntent",
    "test": "TestArchiveIntent",
}
# The name of each action's result, which a later action refers to.
RESULT_NAMES = {"create": "Archive", "extract": "Extracted Folder"}
FILE_PARAMETERS = {"files", "folder", "archive"}

# The README describes these runs in prose after its table.
ROW_INSTALL = "Install and removal"
# Not in the README table: a Create Archive action whose Format is empty,
# as it is when the action is added. On the shortcut's first run on macOS
# 26, Shortcuts waits before it asks for any access and never goes on;
# with a Format, once the access was granted, or on macOS 15, the action
# runs. Check a fresh shortcut to catch a regression in the metadata default.
ROW_FORMAT_EMPTY = "Create Archive with Format left empty, on the shortcut's first run"
ROW_LONG_ZIP = "ZIP level 9 of the three large files in the free edition"
EXTRA_ROWS = (ROW_INSTALL, ROW_FORMAT_EMPTY, ROW_LONG_ZIP)


def create(*files: str, folder: str = "out", **options) -> tuple:
    return ("create", {"files": list(files or ("in/Photos",)), "folder": folder, **options})


def extract(archive: str, folder: str = "ex", **options) -> tuple:
    return ("extract", {"archive": archive, "folder": folder, **options})


def test(archive: str, **options) -> tuple:
    return ("test", {"archive": archive, **options})


def create_in_result() -> tuple:
    return create("in/Photos/trip/notes.md", folder=PREVIOUS, format="zip", name="Report.zip")


@dataclasses.dataclass(frozen=True)
class Case:
    """One shortcut, run once, and what must be true afterwards.

    Paths are relative to ~/Documents. `message` is text the output must
    contain, or a tuple of such texts; {documents} stands for the full path
    of ~/Documents. The output must contain one of `any_message`, where
    macOS words a result in more than one way. `unchanged` folders must
    hold the same paths afterwards. While the output contains one of
    `retry_on`, the shortcut runs again every 5 seconds for up to
    `retry_seconds`, and with `open_app_if_stuck` once more as long after
    opening ArcForge once.
    """

    name: str
    row: str
    steps: tuple
    exit: int = 0
    message: str | tuple | None = None
    any_message: tuple = ()
    exists: tuple = ()
    absent: tuple = ()
    unchanged: tuple = ()
    editions: tuple = ("free", "full")
    interrupt_after: float | None = None
    interrupt_on_stage: str | None = None
    canceled: bool = False
    cancel_within: float | None = None
    min_job_seconds: float | None = None
    setup: str | None = None
    retry_on: tuple = ()
    retry_seconds: float = 0
    open_app_if_stuck: bool = False
    cleanup: tuple = ()
    timeout: float = 180


# How Shortcuts reports an action whose app is gone, in its own words and
# not always the same: the first, on macOS 15 the second some seconds
# later, and at times the third.
NOT_INSTALLED = ("This action requires ArcForge to be installed.",
                 "The shortcut could not be run because an action could not be found.",
                 "(WFActionErrorDomain error 16.)")
PHOTOS = ("Photos/a.txt", "Photos/trip/b.bin", "Photos/trip/notes.md", "Photos/empty")
NOT_EXTRACTED = ("“Photos/a.txt” is damaged", "Nothing was kept. 1 item was not extracted.")
PASSWORD = ("“enc.zip” is protected with a password. The Shortcuts actions cannot ask for one "
            "or read saved passwords yet. Open it in ArcForge instead.")

CASES = (
    Case("af-make-check", "Create Archive (ZIP) of `in/Photos` into `out`, then Test Archive",
         (create(format="zip"), test(PREVIOUS)),
         message="“Photos.zip” is intact: 6 entries checked.", exists=("out/Photos.zip",)),
    Case("af-make-tgz", "The same with Format `tar.gz`",
         (create(format="tar.gz"), test(PREVIOUS)),
         message="“Photos.tar.gz” is intact: 6 entries checked.", exists=("out/Photos.tar.gz",)),
    Case("af-extract", "Extract Archive of `out/Photos.zip` into `ex`",
         (extract("out/Photos.zip"),),
         exists=tuple(f"ex/Photos-extracted/{path}" for path in PHOTOS)),
    Case("af-extract-both", "The same with Keep Both, then once more without it",
         (extract("out/Photos.zip", keepBoth=True),),
         exists=tuple(f"ex/Photos-extracted 2/{path}" for path in PHOTOS)),
    Case("af-extract-again", "The same with Keep Both, then once more without it",
         (extract("out/Photos.zip"),), exit=1,
         message=("“Photos-extracted” already exists in “{documents}/ex”. Nothing was written. "
                  "Choose another name, or turn on Keep Both."),
         unchanged=("ex",)),
    Case("af-extract-chain", "Create Archive with Keep Both, its result into Extract Archive",
         (create(format="zip", keepBoth=True), extract(PREVIOUS, keepBoth=True),
          create_in_result(), test(PREVIOUS)), message="“Report.zip” is intact",
         exists=("out/Photos 2.zip", "ex/Photos 2-extracted/Photos/a.txt", "ex/Photos 2-extracted/Report.zip")),
    Case("af-damaged-test", "Test Archive of `damaged.zip`, Stop If Damaged on, then off",
         (test("in/damaged.zip"),), exit=1,
         message="“damaged.zip” is damaged: 1 entry failed the check: Photos/a.txt."),
    Case("af-damaged-test-go", "Test Archive of `damaged.zip`, Stop If Damaged on, then off",
         (test("in/damaged.zip", stopIfDamaged=False),),
         message="“damaged.zip” is damaged: 1 entry failed the check: Photos/a.txt."),
    Case("af-damaged-extract", "Extract Archive of `damaged.zip`",
         (extract("in/damaged.zip"),), exit=1, message=NOT_EXTRACTED,
         absent=("ex/damaged-extracted",), unchanged=("ex",)),
    Case("af-damaged-partial", "The same with Keep Partial Result",
         (extract("in/damaged.zip", keepPartial=True),), exit=1,
         message=("The rest is in “damaged-extracted”;", "missing: Photos/a.txt"),
         exists=("ex/damaged-extracted/Photos",), absent=("ex/damaged-extracted/Photos/a.txt",)),
    Case("af-encrypted-extract", "Extract Archive and Test Archive of `enc.zip`",
         (extract("in/enc.zip"), create_in_result()), exit=1, message=PASSWORD,
         absent=("ex/enc-extracted",), unchanged=("ex",)),
    Case("af-encrypted-test", "Extract Archive and Test Archive of `enc.zip`",
         (test("in/enc.zip"),), exit=1, message=PASSWORD),
    Case("af-7z", "Format `7z` in the free edition",
         (create(format="7z"),), exit=1,
         message="7z archives are made by ArcForge Pro. Choose ZIP or TAR.",
         absent=("out/Photos.7z",), unchanged=("out",), editions=("free",)),
    Case("af-preset", "A Preset in the free edition",
         (create(preset="Mine"),), exit=1,
         message="Presets are part of ArcForge Pro. Leave Preset empty, or choose the options in the action.",
         unchanged=("out",), editions=("free",)),
    Case("af-badname", "Archive Name `../escape.zip`",
         (create(format="zip", name="../escape.zip"),), exit=1,
         message="“../escape.zip” cannot be the name of the archive",
         absent=("escape.zip",), unchanged=("out",)),
    Case("af-format-empty", ROW_FORMAT_EMPTY, (create(name="Default.zip"),),
         exists=("out/Default.zip",), timeout=60),
    Case("af-big", "ZIP level 9 of the 1.5 GB file, interrupted after 8 seconds",
         (create("in/big", format="zip", level=9),), exit=1, message="Running was cancelled",
         interrupt_after=8, canceled=True, absent=("out/big.zip",), unchanged=("out",)),
    Case("af-big-extract",
         "Extraction of a 4.7 GB stored ZIP, interrupted 0.5 seconds after its hidden folder appeared",
         (extract("in/big3.zip"),), exit=1, message="Running was cancelled",
         interrupt_on_stage="ex", canceled=True, cancel_within=3, absent=("ex/big3-extracted",), unchanged=("ex",),
         cleanup=("in/big3.zip",)),
    Case("af-long", "TAR, bzip2 of the 1.5 GB file",
         (create("in/big", format="tar.bz2"),),
         exists=("out/big.tar.bz2",), min_job_seconds=EXTENSION_LIMIT_SECONDS,
         cleanup=("out/big.tar.bz2",), timeout=1200, editions=("full",)),
    Case("af-long-zip", ROW_LONG_ZIP,
         (create("in/big3", format="zip", level=9),),
         exists=("out/big3.zip",), min_job_seconds=EXTENSION_LIMIT_SECONDS,
         cleanup=("out/big3.zip",), timeout=1200, editions=("free",)),
    Case("af-test-removed", ROW_INSTALL, (test("out/Photos.zip"),), exit=1, any_message=NOT_INSTALLED,
         setup="remove-app"),
    # Shortcuts can take some seconds after pluginkit to see the action
    # again, and at times does not until ArcForge is opened; the report's
    # "opened_app" says when that was needed.
    Case("af-test-reinstalled", ROW_INSTALL, (test("out/Photos.zip"),),
         message="“Photos.zip” is intact: 6 entries checked.", setup="reinstall-app",
         retry_on=NOT_INSTALLED, retry_seconds=30, open_app_if_stuck=True),
)


def expected_texts(case: Case) -> tuple:
    if case.message is None:
        return ()
    return case.message if isinstance(case.message, tuple) else (case.message,)


def cases_for(edition: str) -> list:
    return [case for case in CASES if edition in case.editions]


# --- Shortcuts -------------------------------------------------------------


def file_reference(path: str) -> dict:
    """A file or folder in ~/Documents, as a shortcut stores a chosen one."""
    name = path.rsplit("/", 1)[-1]
    return {"displayName": name, "filename": name,
            "fileLocation": {"relativeSubpath": path, "WFFileLocationType": "Documents"}}


def step_uuid(case: str, index: int) -> str:
    return str(uuid.uuid5(uuid.NAMESPACE_URL, f"arcforge-shortcuts-check/{case}/{index}")).upper()


def shortcut_actions(case: Case) -> list:
    """The actions of a case's shortcut, as WFWorkflowActions entries."""
    actions = []
    for index, (kind, parameters) in enumerate(case.steps):
        intent = INTENTS[kind]
        values = {}
        for key, value in parameters.items():
            if value == PREVIOUS:
                previous_kind = case.steps[index - 1][0]
                values[key] = {
                    "Value": {"Type": "ActionOutput", "OutputName": RESULT_NAMES[previous_kind],
                              "OutputUUID": step_uuid(case.name, index - 1)},
                    "WFSerializationType": "WFTextTokenAttachment",
                }
            elif key == "files":
                values[key] = [file_reference(path) for path in value]
            elif key in FILE_PARAMETERS:
                values[key] = file_reference(value)
            else:
                values[key] = value
        actions.append({
            "WFWorkflowActionIdentifier": f"{APP_BUNDLE_ID}.{intent}",
            "WFWorkflowActionParameters": {
                "AppIntentDescriptor": {"AppIntentIdentifier": intent, "BundleIdentifier": APP_BUNDLE_ID,
                                        "Name": "ArcForge"},
                "UUID": step_uuid(case.name, index),
                **values,
            },
        })
    return actions


SHORTCUTS_PROCESSES = ("Shortcuts", "BackgroundShortcutRunner", "siriactionsd", "ShortcutsViewService")
CORE_DATA_EPOCH = 978307200


def write_shortcuts(database: Path, shortcuts: dict, now: float | None = None) -> dict:
    """Replace blank shortcuts with `shortcuts` (name to actions).

    Test machines only: see the module notes. The blanks are the shortcuts
    named BLANK_NAME, "BLANK_NAME 1" and so on that Shortcuts made. Returns
    each name's row.
    """
    connection = sqlite3.connect(str(database), timeout=30)
    # Core Data's triggers call this function, which only the app defines.
    connection.create_function("NSCoreDataDATriggerInsertUpdatedAffectedObjectValue", 5, lambda *values: None)
    try:
        blanks = connection.execute(
            "SELECT Z_PK, ZACTIONS FROM ZSHORTCUT WHERE (ZNAME = ? OR ZNAME GLOB ?) "
            "AND IFNULL(ZTOMBSTONED, 0) = 0 ORDER BY Z_PK", (BLANK_NAME, f"{BLANK_NAME} [0-9]*"),
        ).fetchall()
        if len(blanks) < len(shortcuts):
            raise RuntimeError(f"{len(blanks)} blank shortcuts for {len(shortcuts)} cases")
        stamp = (now if now is not None else time.time()) - CORE_DATA_EPOCH
        rows = {}
        for (row, actions_row), (name, actions) in zip(blanks, shortcuts.items()):
            data = plistlib.dumps(actions, fmt=plistlib.FMT_BINARY)
            connection.execute("UPDATE ZSHORTCUTACTIONS SET ZDATA = ?, Z_OPT = Z_OPT + 1 WHERE Z_PK = ?",
                               (data, actions_row))
            connection.execute(
                "UPDATE ZSHORTCUT SET ZNAME = ?, ZACTIONCOUNT = ?, ZHASSHORTCUTINPUTVARIABLES = 0, "
                "ZMODIFICATIONDATE = ?, ZWORKFLOWSUBTITLE = ?, Z_OPT = Z_OPT + 1 WHERE Z_PK = ?",
                (name, len(actions), stamp, f"{len(actions)} actions", row),
            )
            rows[name] = row
        connection.commit()
        return rows
    finally:
        connection.close()


# --- Results ---------------------------------------------------------------


@dataclasses.dataclass
class Run:
    exit: int | None
    seconds: float
    kind: str
    text: str
    size: int
    timed_out: bool = False
    interrupted: bool = False


def parse_output(head: bytes, size: int) -> tuple:
    """What `shortcuts run` wrote: ("error"|"text"|"file"|"none", text).

    An error is "Error: MESSAGE". A text result is written as it is; a file
    result is the file's bytes. Text that a carriage return wrote over, such
    as a progress line, is left out.
    """
    if size == 0:
        return "none", ""
    if b"\0" not in head and size == len(head):
        try:
            text = head.decode("utf-8")
        except UnicodeDecodeError:
            text = None
        if text is not None:
            text = "\n".join(line.rsplit("\r", 1)[-1] for line in text.split("\n")).strip()
            if text.startswith("Error: "):
                return "error", text[len("Error: "):].strip()
            return "text", text
    if head.startswith(b"Error: "):
        return "error", head[len(b"Error: "):].decode("utf-8", "replace").strip()
    return "file", f"{size} bytes"


def tree(root: Path) -> list:
    """The paths below root, sorted; Finder's .DS_Store files are left out."""
    if not root.exists():
        return []
    return sorted(str(path.relative_to(root)) for path in root.rglob("*") if path.name != ".DS_Store")


def leftovers(documents: Path) -> list:
    """Hidden files the actions left in their output folders."""
    found = []
    for folder in ("out", "ex"):
        directory = documents / folder
        if directory.is_dir():
            found += [f"{folder}/{entry.name}" for entry in directory.iterdir()
                      if entry.name.startswith(".") and entry.name not in (".DS_Store", ".localized")]
    return sorted(found)


def parse_log(text: str) -> list:
    """The extension's log entries from `log show --style json`: (time, message)."""
    try:
        entries = json.loads(text) if text.strip() else []
    except json.JSONDecodeError:
        return []
    events = []
    for entry in entries:
        stamp = entry.get("timestamp", "")
        try:
            moment = datetime.datetime.strptime(stamp, "%Y-%m-%d %H:%M:%S.%f%z")
        except ValueError:
            continue
        events.append((moment, entry.get("eventMessage", "")))
    return events


def job_seconds(events: list) -> float | None:
    """Time spent creating the one archive in either long-running case."""
    start = None
    for moment, message in events:
        if match := re.match(r"^(create|extract|test) starts\b", message):
            start = moment if match[1] == "create" else None
        elif start and re.match(r"^(create|extract|test) ends:", message):
            if message == "create ends: completed , 1 outputs, 0 missing":
                return (moment - start).total_seconds()
            start = None
    return None


def cancellation(events: list, operation: str) -> tuple:
    """Request time and terminal result of the same single-action shortcut."""
    start = None
    requested = elapsed = None
    ended = False
    for moment, message in events:
        if match := re.match(r"^(create|extract|test) starts\b", message):
            start = moment if match[1] == operation else None
            requested = elapsed = None
            ended = False
        elif start and re.match(r"^(create|extract|test) ends:", message):
            ended = (requested is not None and moment >= requested and
                     message == f"{operation} ends: canceled canceled, 0 outputs, 0 missing")
            start = None
        elif start and requested is None and moment >= start and message in (CANCEL_LINE, CANCEL_REQUEST):
            requested = moment
            elapsed = (moment - start).total_seconds()
    return elapsed, ended


def verify_large_zip(documents: Path) -> bool:
    """Read the ZIP64 directory and verify each payload before removing the archive."""
    names = {f"big3/blob{n}.bin" for n in (1, 2, 3)}
    try:
        with zipfile.ZipFile(documents / "out/big3.zip") as archive:
            files = [entry for entry in archive.infolist() if entry.filename != "big3/"]
            if len(files) != len(names) or {entry.filename for entry in files} != names:
                return False
            for entry in files:
                original = documents / "in" / entry.filename
                if entry.file_size != BLOB_BYTES or original.stat().st_size != BLOB_BYTES:
                    return False
                with archive.open(entry) as member, original.open("rb") as source:
                    for block in iter(lambda: member.read(1 << 20), b""):
                        if block != source.read(len(block)):
                            return False
                    if source.read(1):
                        return False
    except (OSError, EOFError, RuntimeError, zipfile.BadZipFile, zlib.error):
        return False
    return True


def evaluate(case: Case, run: Run, documents: Path, before: dict, events: list, app_started: bool) -> list:
    """The checks of one case, each {"check", "ok", "detail"}."""
    checks = []

    def check(name: str, ok: bool, detail: str = "") -> None:
        checks.append({"check": name, "ok": bool(ok), "detail": detail})

    if run.timed_out:
        check("finished", False, f"still running after {case.timeout:.0f} s")
    check("exit status", run.exit == case.exit, f"{run.exit}, expected {case.exit}")
    for part in expected_texts(case):
        expected = part.format(documents=documents)
        check("message", expected in run.text, f"{run.kind}: {run.text[:300]!r}")
    if case.any_message:
        check("message", any(text in run.text for text in case.any_message), f"{run.kind}: {run.text[:300]!r}")
    for path in case.exists:
        check(f"{path} exists", (documents / path).exists())
    if case.name == "af-long-zip":
        check("all three ZIP members match their sources", verify_large_zip(documents))
    if case.name in ("af-encrypted-extract", "af-encrypted-test"):
        action = case.steps[0][0]
        jobs = [line for _, line in events if re.match(r"^(create|extract|test) (starts\b|ends:)", line)]
        check("password unavailable stopped the shortcut",
              len(jobs) == 2 and jobs[0].startswith(f"{action} starts ")
              and jobs[1] == f"{action} ends: failed password_unavailable, 0 outputs, 0 missing",
              ", ".join(jobs))
    for path in case.absent:
        check(f"{path} absent", not (documents / path).exists())
    for folder in case.unchanged:
        after = tree(documents / folder)
        added = sorted(set(after) - set(before.get(folder, [])))
        removed = sorted(set(before.get(folder, [])) - set(after))
        check(f"{folder} unchanged", not added and not removed, f"added {added[:5]}, removed {removed[:5]}")
    left = leftovers(documents)
    check("no hidden files left", not left, ", ".join(left[:5]))
    if case.canceled:
        seconds, ended = cancellation(events, case.steps[0][0])
        check("sent the interrupt", run.interrupted)
        check("the extension saw the stop", seconds is not None)
        check("the job ended canceled", ended)
        if case.cancel_within is not None:
            check(f"canceled within {case.cancel_within:g} s of the start", seconds is not None
                  and seconds <= case.cancel_within, f"{seconds} s")
    if case.min_job_seconds is not None:
        seconds = job_seconds(events)
        check(f"the job ran past {case.min_job_seconds:.0f} s and completed",
              seconds is not None and seconds >= case.min_job_seconds, f"{seconds} s")
    check("ArcForge itself did not start", not app_started)
    return checks


def summarize(report: dict) -> list:
    """Rows of (case, result, exit, seconds, detail) for the table."""
    rows = []
    for entry in report.get("install", []) + report.get("comparisons", []):
        rows.append((entry["check"], "pass" if entry["ok"] else "FAIL", "", "", entry.get("detail", "")))
    for case in report.get("cases", []):
        failed = [check for check in case["checks"] if not check["ok"]]
        detail = "; ".join(f"{check['check']}: {check['detail']}".rstrip(": ") for check in failed)
        if not detail:
            detail = case.get("output", "")[:80]
            if case.get("attempts", 1) > 1:
                detail += f" (run {case['attempts']} times"
                detail += ", ArcForge opened once)" if case.get("opened_app") else ")"
        rows.append((case["name"], "pass" if not failed else "FAIL", str(case["exit"]),
                     f"{case['seconds']:.0f}", detail))
    if report.get("error"):
        rows.append(("check", "FAIL", "", "", report["error"]))
    return rows


def report_ok(report: dict) -> bool:
    entries = report.get("install", []) + report.get("comparisons", [])
    checks = [check for case in report.get("cases", []) for check in case["checks"]]
    return (not report.get("error") and bool(report.get("cases"))
            and all(entry["ok"] for entry in entries + checks))


def table(rows: list) -> str:
    header = ("case", "result", "exit", "s", "detail")
    widths = [max(len(str(row[index])) for row in [header, *rows]) for index in range(4)]
    lines = []
    for row in [header, *rows]:
        cells = [str(cell).ljust(width) for cell, width in zip(row[:4], widths)]
        lines.append("  ".join(cells + [str(row[4])]).rstrip())
    return "\n".join(lines)


def readme_rows(text: str) -> list:
    """The first column of the README's table of `shortcuts` runs."""
    section = text.split("## Runs from the `shortcuts` command", 1)[-1].split("\n## ", 1)[0]
    rows = []
    for line in section.splitlines():
        if line.startswith("| ") and not line.startswith("| Shortcut |") and not line.startswith("| ---"):
            rows.append(line[2:].split(" | ", 1)[0].strip())
    return rows


# --- The guest -------------------------------------------------------------


def disposable_mac(environment) -> bool:
    return environment.get("ARCFORGE_DISPOSABLE_MAC") == "1"


def sh(*arguments, check: bool = True, timeout: float = 600, **options) -> subprocess.CompletedProcess:
    result = subprocess.run([str(argument) for argument in arguments], text=True, capture_output=True,
                            timeout=timeout, **options)
    if check and result.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, arguments))} exited {result.returncode}: {result.stderr.strip()}")
    return result


def osascript(*lines: str, check: bool = True) -> subprocess.CompletedProcess:
    arguments = []
    for line in lines:
        arguments += ["-e", line]
    return sh("osascript", *arguments, check=check, timeout=60)


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def file_hashes(root: Path) -> dict:
    return {str(path.relative_to(root)): sha256(path) for path in sorted(root.rglob("*"))
            if path.is_file() and path.name != ".DS_Store"}


def bundled_cli(app: Path) -> Path:
    for name in ("afc", "arcforge-cli"):
        if (app / "Contents/MacOS" / name).is_file():
            return app / "Contents/MacOS" / name
    raise RuntimeError(f"{app} holds no CLI")


def edition_of(cli: Path) -> str:
    marker = re.search(rb"arcforge-build-variant=([a-z-]+);", cli.read_bytes())
    variant = marker.group(1).decode() if marker else "unknown"
    if variant not in ("free", "full"):
        raise RuntimeError(f"the {variant} variant has no Shortcuts actions")
    return variant


def registered() -> str:
    """pluginkit's line for the extension, or ""."""
    listed = sh("pluginkit", "-m", "-v", "-p", "com.apple.appintents-extension", check=False).stdout
    return next((line.strip() for line in listed.splitlines() if EXTENSION_ID in line), "")


def wait_for(condition, timeout: float, interval: float = 1.0):
    deadline = time.monotonic() + timeout
    while True:
        value = condition()
        if value or time.monotonic() > deadline:
            return value
        time.sleep(interval)


def app_executable(app: Path) -> str:
    with (app / "Contents/Info.plist").open("rb") as stream:
        return plistlib.load(stream)["CFBundleExecutable"]


def running(executable: str) -> bool:
    return sh("pgrep", "-x", executable, check=False).returncode == 0


def damage(archive: bytes, name: str) -> bytes:
    """A copy of a ZIP archive with bytes 200 to 203 of an entry's data flipped."""
    data = bytearray(archive)
    offset = data.find(b"PK\x03\x04")
    while offset >= 0:
        name_length = int.from_bytes(data[offset + 26:offset + 28], "little")
        extra_length = int.from_bytes(data[offset + 28:offset + 30], "little")
        if data[offset + 30:offset + 30 + name_length] == name.encode():
            start = offset + 30 + name_length + extra_length + 200
            data[start:start + 4] = bytes(byte ^ 0xFF for byte in data[start:start + 4])
            return bytes(data)
        offset = data.find(b"PK\x03\x04", offset + 4)
    raise RuntimeError(f"the archive has no {name}")


def write_fixtures(documents: Path, cli: Path) -> None:
    """The test files of the README, in ~/Documents."""
    for folder in ("in", "out", "ex"):
        shutil.rmtree(documents / folder, ignore_errors=True)
    photos = documents / "in/Photos"
    (photos / "trip").mkdir(parents=True)
    (photos / "empty").mkdir()
    (documents / "out").mkdir()
    (documents / "ex").mkdir()
    words = "archive folder photo trip summer beach mountain river city night".split()
    generator = random.Random(7)
    (photos / "a.txt").write_text("\n".join(" ".join(generator.choice(words) for _ in range(12))
                                            for _ in range(20000)))
    (photos / "trip/notes.md").write_text("# Trip\n\nDay one.\n")
    (photos / "trip/b.bin").write_bytes(os.urandom(3_000_000))
    big = documents / "in/big"
    big.mkdir()
    with (big / "blob.bin").open("wb") as stream:
        for _ in range(BLOB_BYTES // (16 << 20)):
            stream.write(os.urandom(16 << 20))
        stream.write(os.urandom(BLOB_BYTES % (16 << 20)))
    sh("zip", "-q", "-P", "secret", "-r", "enc.zip", "Photos", cwd=documents / "in")
    clean = documents / "in/clean.zip"
    sh(cli, "create", clean, photos)
    (documents / "in/damaged.zip").write_bytes(damage(clean.read_bytes(), "Photos/a.txt"))
    big3 = documents / "in/big3"
    big3.mkdir()
    for number in (1, 2, 3):
        sh("cp", "-c", big / "blob.bin", big3 / f"blob{number}.bin")
    sh(cli, "create", documents / "in/big3.zip", big3, "--compression", "stored")


class PromptAnswerer:
    """Presses Always Allow, Allow or OK in Shortcuts' consent windows."""

    def __init__(self, helper: Path):
        self.helper = helper
        self.pressed = []
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self.loop, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *details):
        self.stop.set()
        self.thread.join(10)

    def loop(self) -> None:
        while not self.stop.wait(1.0):
            try:
                result = sh(self.helper, "prompts", *CONSENT_BUTTONS, check=False, timeout=30)
            except subprocess.TimeoutExpired:
                continue
            for line in result.stdout.splitlines():
                try:
                    window = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if window.get("pressed"):
                    window["time"] = datetime.datetime.now().isoformat(timespec="seconds")
                    self.pressed.append(window)


def quit_shortcuts() -> None:
    osascript('tell application "Shortcuts" to quit', check=False)
    time.sleep(2)
    for process in SHORTCUTS_PROCESSES:
        sh("killall", "-9", process, check=False)


def is_blank(name: str) -> bool:
    """Whether Shortcuts named a shortcut after its only action, Comment."""
    return re.fullmatch(rf"{BLANK_NAME}( [0-9]+)?", name) is not None


def make_blank_shortcuts(count: int, helper: Path) -> None:
    """Have Shortcuts make `count` shortcuts with one Comment action each.

    A try that ends without the action leaves a shortcut named New Shortcut,
    which stays unused; up to as many tries again are made.
    """
    sh("open", "-a", "Shortcuts")
    time.sleep(5)
    for _ in range(2 * count):
        if sum(map(is_blank, sh("shortcuts", "list").stdout.splitlines())) >= count:
            break
        osascript('tell application "Shortcuts" to activate',
                  'tell application "System Events" to tell process "Shortcuts" to '
                  'click menu item "New Shortcut" of menu "File" of menu bar 1')
        # The editor window can take a moment to come to the front.
        if wait_for(lambda: sh(helper, "focus-search", check=False).returncode == 0, 10):
            osascript('tell application "System Events"', 'keystroke "Comment"', "delay 1.5", "key code 36",
                      "delay 1", "end tell")
        osascript('tell application "System Events" to keystroke "w" using command down')
        time.sleep(1.5)
    quit_shortcuts()


def extension_events(since: datetime.datetime) -> list:
    result = sh("/usr/bin/log", "show", "--style", "json", "--start", since.strftime("%Y-%m-%d %H:%M:%S"),
                "--predicate", f'subsystem == "{LOG_SUBSYSTEM}"', check=False, timeout=120)
    # log show accepts a second-granularity lower bound. Discard lines
    # belonging to the preceding shortcut in that same second.
    return [(moment, message) for moment, message in parse_log(result.stdout)
            if moment.timestamp() >= since.timestamp()]


def run_shortcut(case: Case, documents: Path, scratch: Path, on_timeout=None) -> Run:
    """Run the case's shortcut as `shortcuts run` does from a terminal.

    The output goes to a file: a pipe would hold a 1.5 GB file result in
    memory. `on_timeout` runs before a shortcut that ran too long is killed.
    """
    output = scratch / "output"
    started = time.monotonic()
    interrupted = False
    with output.open("wb") as stream:
        process = subprocess.Popen(["shortcuts", "run", case.name], stdin=subprocess.DEVNULL,
                                   stdout=stream, stderr=subprocess.STDOUT)
        if case.interrupt_after is not None:
            try:
                process.wait(case.interrupt_after)
            except subprocess.TimeoutExpired:
                process.send_signal(signal.SIGINT)
                interrupted = True
        elif case.interrupt_on_stage is not None:
            folder = documents / case.interrupt_on_stage
            staged = wait_for(lambda: process.poll() is not None
                              or any(entry.name.startswith(STAGE_PREFIX) for entry in folder.iterdir()),
                              60, 0.1)
            if staged and process.poll() is None:
                time.sleep(0.5)
                process.send_signal(signal.SIGINT)
                interrupted = True
        timed_out = False
        try:
            process.wait(max(1.0, case.timeout - (time.monotonic() - started)))
        except subprocess.TimeoutExpired:
            if on_timeout is not None:
                on_timeout()
            process.kill()
            process.wait()
            timed_out = True
    seconds = round(time.monotonic() - started, 1)
    size = output.stat().st_size
    with output.open("rb") as stream:
        head = stream.read(65536)
    output.unlink()
    kind, text = parse_output(head, size)
    return Run(None if timed_out else process.returncode, seconds, kind, text, size, timed_out, interrupted)


class Guest:
    def __init__(self, package: Path, output: Path):
        self.package = package
        self.output = output
        self.documents = Path.home() / "Documents"
        self.scratch = Path.home() / f"{GUEST_DIR}-work"
        self.report = {"tool": "check_shortcuts_vm", "package": {"name": package.name, "sha256": sha256(package)},
                       "started": datetime.datetime.now().isoformat(timespec="seconds"),
                       "install": [], "cases": [], "comparisons": []}
        self.cli = None
        self.executable = "arcforge"
        self.helper = self.scratch / "check_shortcuts_vm_ui"
        self.setup_checks = []

    def note(self, name: str, ok: bool, detail: str = "") -> None:
        self.report["install" if not self.report["cases"] else "comparisons"].append(
            {"check": name, "ok": bool(ok), "detail": detail})

    def copy_app(self) -> None:
        """Copy ArcForge from the package to /Applications.

        The unpacked copy is deleted at once, so that the only ArcForge on
        the Mac is the one in /Applications, as after a user's install.
        """
        bundle = self.scratch / "bundle"
        shutil.rmtree(bundle, ignore_errors=True)
        bundle.mkdir(parents=True)
        sh("ditto", "-x", "-k", self.package, bundle)
        sh("ditto", next(bundle.rglob("ArcForge.app")), INSTALLED)
        shutil.rmtree(bundle)

    def install(self) -> None:
        shutil.rmtree(self.scratch, ignore_errors=True)
        self.copy_app()
        self.cli = bundled_cli(INSTALLED)
        self.executable = app_executable(INSTALLED)
        self.report["edition"] = edition_of(self.cli)
        time.sleep(5)
        line = registered()
        self.note("not registered before the first open", not line, line)
        self.open_and_quit()
        line = wait_for(registered, 60)
        self.note("registered after the first open", str(EXTENSION_PATH) in line, line)

    def open_and_quit(self) -> None:
        sh("open", "-g", INSTALLED)
        wait_for(registered, 60)
        time.sleep(3)
        osascript(f'tell application id "{APP_BUNDLE_ID}" to quit', check=False)
        if not wait_for(lambda: not running(self.executable), 30):
            sh("pkill", "-x", self.executable, check=False)

    def prepare(self, case: Case) -> list:
        """Run the case's setup step; its checks."""
        if case.setup == "remove-app":
            shutil.rmtree(INSTALLED)
            gone = wait_for(lambda: not registered(), 60)
            return [{"check": "unregistered after removing the app", "ok": bool(gone), "detail": ""}]
        if case.setup == "reinstall-app":
            self.copy_app()
            started = time.monotonic()
            line = wait_for(registered, 180, 2) or ""
            detail = f"after {time.monotonic() - started:.0f} s: {line}" if line else "not within 180 s"
            return [{"check": "registered again after copying the app back, without opening it",
                     "ok": str(EXTENSION_PATH) in line, "detail": detail}]
        return []

    def run_case(self, case: Case) -> dict:
        setup = self.prepare(case)
        before = {folder: tree(self.documents / folder) for folder in case.unchanged}
        since = datetime.datetime.now()
        stuck = {}

        def on_timeout() -> None:
            # What kept the shortcut waiting: a screenshot and the consent windows.
            screen = self.output / f"{case.name}-timeout.png"
            sh("screencapture", "-x", screen, check=False, timeout=60)
            stuck["screen"] = screen.name
            stuck["windows"] = sh(self.helper, "prompts", check=False, timeout=30).stdout.splitlines()

        run = run_shortcut(case, self.documents, self.scratch, on_timeout)
        attempts, first, opened = 1, time.monotonic(), False
        while any(text in run.text for text in case.retry_on):
            if time.monotonic() - first >= case.retry_seconds:
                if not case.open_app_if_stuck or opened:
                    break
                # What a user does next: open ArcForge once, then try again.
                self.open_and_quit()
                first, opened = time.monotonic(), True
            time.sleep(5)
            run = run_shortcut(case, self.documents, self.scratch, on_timeout)
            attempts += 1
        if case.canceled:
            # The extension logs the end of a canceled job a little later.
            wait_for(lambda: cancellation(extension_events(since), case.steps[0][0])[1], 60, 3)
        events = extension_events(since)
        checks = setup + evaluate(case, run, self.documents, before, events, running(self.executable))
        for path in case.cleanup:
            target = self.documents / path
            if target.is_dir():
                shutil.rmtree(target)
            elif target.exists():
                target.unlink()
        entry = {"name": case.name, "row": case.row, "exit": run.exit, "seconds": run.seconds,
                 "output_kind": run.kind, "output": run.text[:1000], "output_bytes": run.size,
                 "interrupted": run.interrupted, "attempts": attempts, "opened_app": opened, "checks": checks,
                 "ok": all(check["ok"] for check in checks)}
        if stuck:
            entry["timeout"] = stuck
        print(f"{case.name}: {'pass' if entry['ok'] else 'FAIL'} ({run.seconds:.0f} s)", flush=True)
        return entry

    def compare_with_cli(self) -> None:
        """The README's comparison of the actions' results with the CLI's."""
        cli_dir = self.scratch / "cli"
        shutil.rmtree(cli_dir, ignore_errors=True)
        cli_dir.mkdir()
        photos = self.documents / "in/Photos"
        for name in ("Photos.zip", "Photos.tar.gz"):
            mine = cli_dir / name
            sh(self.cli, "create", mine, photos)
            action = self.documents / "out" / name
            same = action.exists() and sha256(action) == sha256(mine)
            self.note(f"{name} is byte-identical to the CLI's", same,
                      sha256(mine)[:16] + "…" if mine.exists() else "")
        sh(self.cli, "extract", self.documents / "out/Photos.zip", "--output", cli_dir / "x")
        source = file_hashes(self.documents / "in")
        source = {path: digest for path, digest in source.items() if path.startswith("Photos/")}
        cli = file_hashes(cli_dir / "x")
        action = file_hashes(self.documents / "ex/Photos-extracted")
        self.note("extracted files match the CLI's and the sources", source == cli == action,
                  f"{len(action)} files")
        quarantined = sh("xattr", "-p", "com.apple.quarantine", self.documents / "out/Photos.zip",
                         check=False).returncode == 0
        cli_clean = sh("xattr", "-p", "com.apple.quarantine", cli_dir / "Photos.zip", check=False).returncode != 0
        self.note("the extension's files carry com.apple.quarantine and the CLI's do not",
                  quarantined and cli_clean)
        tested = sh(self.cli, "test", self.documents / "in/damaged.zip", check=False)
        self.note("the CLI's test finds the same damaged entry (exit 10)",
                  tested.returncode == 10 and "Photos/a.txt" in tested.stdout + tested.stderr,
                  f"exit {tested.returncode}")
        extracted = sh(self.cli, "extract", self.documents / "in/damaged.zip", "--output", cli_dir / "d", check=False)
        intact = {path: digest for path, digest in source.items() if path != "Photos/a.txt"}
        self.note("the CLI skips only the damaged member of damaged.zip (exit 11)",
                  extracted.returncode == 11 and "Photos/a.txt" in extracted.stdout + extracted.stderr
                  and len(intact) == 2 and file_hashes(cli_dir / "d") == intact
                  and not (cli_dir / "d/Photos/a.txt").exists(),
                  f"exit {extracted.returncode}")

    def run(self) -> int:
        self.output.mkdir(parents=True, exist_ok=True)
        started = datetime.datetime.now() - datetime.timedelta(seconds=1)
        version = sh("sw_vers", "-productVersion").stdout.strip()
        build = sh("sw_vers", "-buildVersion").stdout.strip()
        self.report["macos"] = {"version": version, "build": build}
        print(f"macOS {version} ({build}), {self.package.name}", flush=True)
        answerer = None
        try:
            self.install()
            write_fixtures(self.documents, self.cli)
            helper = self.helper
            sh("xcrun", "swiftc", "-O", SCRIPT.with_name(UI_HELPER.name), "-o", helper)
            cases = cases_for(self.report["edition"])
            with PromptAnswerer(helper) as answerer:
                make_blank_shortcuts(len(cases), helper)
                write_shortcuts(Path.home() / "Library/Shortcuts/Shortcuts.sqlite",
                                {case.name: shortcut_actions(case) for case in cases})
                time.sleep(2)
                listed = set(sh("shortcuts", "list").stdout.splitlines())
                missing = [case.name for case in cases if case.name not in listed]
                if missing:
                    raise RuntimeError(f"Shortcuts does not list {', '.join(missing)}")
                for case in cases:
                    if case.setup == "remove-app" and not self.report["comparisons"]:
                        try:
                            self.compare_with_cli()
                        except (OSError, RuntimeError, subprocess.SubprocessError) as error:
                            self.note("the comparison with the CLI ran", False, f"{type(error).__name__}: {error}")
                    self.report["cases"].append(self.run_case(case))
        except Exception as error:  # noqa: BLE001 - the report records any failure
            self.report["error"] = f"{type(error).__name__}: {error}"
            print(self.report["error"], file=sys.stderr)
        finally:
            if answerer is not None:
                (self.output / "prompts.json").write_text(json.dumps(answerer.pressed, indent=2,
                                                                     ensure_ascii=False) + "\n")
            log = sh("/usr/bin/log", "show", "--style", "compact", "--start",
                     started.strftime("%Y-%m-%d %H:%M:%S"), "--predicate", f'subsystem == "{LOG_SUBSYSTEM}"',
                     check=False, timeout=300)
            (self.output / "extension.log").write_text(log.stdout)
            self.report["finished"] = datetime.datetime.now().isoformat(timespec="seconds")
            self.report["ok"] = report_ok(self.report)
            (self.output / "report.json").write_text(json.dumps(self.report, indent=2, ensure_ascii=False) + "\n")
        print(table(summarize(self.report)))
        return 0 if self.report["ok"] else 1


def guest(options) -> int:
    if sys.platform != "darwin":
        print("The guest part runs on macOS.", file=sys.stderr)
        return 2
    if not disposable_mac(os.environ):
        print("This check installs ArcForge, writes ~/Documents and the Shortcuts database and presses "
              "buttons; run it only in a disposable VM (ARCFORGE_DISPOSABLE_MAC=1), such as with `vm`.",
              file=sys.stderr)
        return 2
    if INSTALLED.exists():
        print(f"{INSTALLED} exists; start from a Mac without ArcForge.", file=sys.stderr)
        return 2
    return Guest(options.package.resolve(), options.output.resolve()).run()


# --- The developer Mac -----------------------------------------------------


def find_package(path: Path) -> Path:
    """The app ZIP, given it or the folder `cargo xtask package` wrote."""
    if path.is_file():
        return path
    found = sorted(candidate for candidate in path.glob("arcforge-[0-9]*.zip"))
    if len(found) != 1:
        raise SystemExit(f"{path} holds {len(found)} app ZIPs (arcforge-VERSION-…zip); name one")
    return found[0]


def vm(options) -> int:
    package = find_package(options.package.expanduser().resolve())
    output = (options.output or ROOT / "target/shortcuts-vm").resolve()
    failed = False
    for version in options.versions:
        results = output / f"macos-{version}"
        shutil.rmtree(results / "report", ignore_errors=True)
        command = (f"ARCFORGE_DISPOSABLE_MAC=1 python3 -B {GUEST_DIR}/{SCRIPT.name} guest "
                   f"--package {shlex.quote(f'{GUEST_DIR}/{package.name}')} --output {GUEST_DIR}/report")
        argv = [sys.executable, "-B", str(SCRIPT.with_name("macos_test_vm.py"))]
        if options.host:
            argv += ["--host", options.host]
        argv += ["run", version, "--results", str(results),
                 "--put", f"{package}:{GUEST_DIR}", "--put", f"{SCRIPT}:{GUEST_DIR}",
                 "--put", f"{UI_HELPER}:{GUEST_DIR}", "--get", f"{GUEST_DIR}/report:{results}"]
        if version == "27":
            # The 50 GB base has only 1.3 GiB left after the fixtures.
            # Keep the 4.7 GB stored input and the real preflight intact.
            argv += ["--disk-size", "60"]
        if options.keep:
            argv.append("--keep")
        argv += ["--", command]
        status = subprocess.run(argv, check=False).returncode
        report_path = results / "report/report.json"
        if not report_path.exists():
            print(f"macOS {version}: no report (exit status {status})", file=sys.stderr)
            failed = True
            continue
        report = json.loads(report_path.read_text())
        macos = report.get("macos", {})
        print(f"\nmacOS {macos.get('version', version)} ({macos.get('build', '?')}), "
              f"{report.get('edition', '?')} edition, {report['package']['name']}:")
        print(table(summarize(report)))
        ok = report_ok(report) and status == 0
        print(f"macOS {version}: {'pass' if ok else 'FAIL'}; report in {report_path}")
        failed |= not ok
    return 1 if failed else 0


def list_cases(options) -> int:
    for case in CASES:
        editions = "" if case.editions == ("free", "full") else f" [{', '.join(case.editions)}]"
        print(f"{case.name}{editions}: {case.row}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0],
                                     formatter_class=argparse.RawDescriptionHelpFormatter,
                                     epilog="\n".join(__doc__.splitlines()[2:]))
    parser.add_argument("--host", default=os.environ.get("ARCFORGE_VM_HOST"),
                        help="the VM host for `vm`, as for macos_test_vm.py (default: $ARCFORGE_VM_HOST)")
    commands = parser.add_subparsers(dest="action", required=True)
    machine = commands.add_parser("vm", help="run the check in fresh VMs, one per macOS version")
    machine.add_argument("versions", nargs="+", choices=("15", "26", "27"))
    machine.add_argument("--package", required=True, type=Path,
                         help="the app ZIP from `cargo xtask package`, or its dist folder")
    machine.add_argument("--output", type=Path, help="results folder (default: target/shortcuts-vm)")
    machine.add_argument("--keep", action="store_true", help="leave the clones running")
    inside = commands.add_parser("guest", help="run the check on this Mac, a disposable VM")
    inside.add_argument("--package", required=True, type=Path)
    inside.add_argument("--output", required=True, type=Path)
    commands.add_parser("cases", help="print the cases")
    options = parser.parse_args()
    return {"vm": vm, "guest": guest, "cases": list_cases}[options.action](options)


if __name__ == "__main__":
    sys.exit(main())
