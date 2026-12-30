#!/usr/bin/env python3
"""Check ArcForge's Spotlight importer with real Spotlight searches (#104).

Run it on a Mac with Spotlight indexing the home folder, with a packaged
ArcForge.app of a direct-download variant. Launch it once from Applications
so macOS knows the archive types it declares. A fresh virtual machine may have
indexing off (`sudo mdutil -i on /System/Volumes/Data` turns it on):

    python3 -B scripts/macos_spotlight_check.py path/to/ArcForge.app

For the Free download, pass --creator path/to/full/afc to make and
check fixtures including 7z and RAR. The importer always comes from
the app under test.

It installs the importer the way Install Spotlight Importer… does: it copies
the app's Contents/PlugIns/ArcForgeSpotlight.mdimporter to ~/Library/Spotlight
and asks Spotlight to index the importer's types again. It creates archives
with the app's afc in a new folder of the home folder, and searches
for the name of a file inside them. The archives' own names never contain
that name, so a match comes from the importer, not from the file name. Then
it changes and deletes archives, removes the importer as Remove Spotlight
Importer… does, and checks that the names leave the index. Spotlight picks up
a changed file on its own schedule, which right after indexing was turned on
can take long, so the check asks it to index the folder again (`mdimport -i`)
after the change, as it does at the start. On a fresh index an archive can
also disappear between two searches after installation. Request only missing
archives once per minute and report each retry. Leave the checks before
installation and after removal to the system.

It refuses to run when an importer is already installed, and removes
everything it created, the importer included, even when a check fails.
"""

import argparse
import csv
import io
import json
from pathlib import Path
import platform
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

NAME = "ArcForgeSpotlight.mdimporter"
# Spotlight notices a new or changed file on its own, which took several
# minutes for the importer's types on macOS 27.2.
WAIT = 600


def run(*args, stdin=None, check=True):
    return subprocess.run([str(arg) for arg in args], input=stdin, capture_output=True, text=True, check=check)


def check_large_fixtures(cli, compact, long_paths, long_folder, token):
    """Prove both archives are readable and refusal is a memory limit.

    A missing search hit alone cannot distinguish a bad fixture from a
    header over budget. The foreground listing has different accounting
    from the preview reader, so use Spotlight itself for the positive hit.
    """
    expected = {f"{index:05}" for index in range(20_000)} | {f"{token}-last.txt"}
    for path, folder in [(compact, "Many"), (long_paths, long_folder)]:
        listing = run(cli, "list", path, "--csv", "--max-memory-bytes", 16 * 1024 * 1024)
        paths = [row["path"] for row in csv.DictReader(io.StringIO(listing.stdout)) if row["kind"] == "file"]
        if len(paths) != len(expected) or set(paths) != {f"{folder}/{name}" for name in expected}:
            raise AssertionError(f"{path.name}: expected all 20,001 files under {folder}")
    budget = 2 * 1024 * 1024
    result = run(cli, "list", long_paths, "--json", "--max-memory-bytes", budget, check=False)
    if result.returncode != 4:
        raise AssertionError(f"{long_paths.name}: expected a memory refusal, got exit {result.returncode}")
    failure = json.loads(result.stderr)["data"]["open_failure"]
    if failure["kind"] != "memory_needed" or failure["limit"]["bytes"] != budget or failure["needed"] <= budget:
        raise AssertionError(f"Unexpected 7z listing failure: {failure}")


def search(folder, text):
    """The files under `folder` that a Spotlight search for `text` finds."""
    found = run("mdfind", "-onlyin", folder, text).stdout.splitlines()
    return sorted(Path(line).name for line in found if line)


def wait_for(folder, text, expected, *, retry_missing=False):
    """Wait for the exact result set, even after an explicit indexing request."""
    deadline = time.monotonic() + WAIT
    asked = time.monotonic()
    while True:
        found = search(folder, text)
        if found == sorted(expected):
            return found
        now = time.monotonic()
        if now >= deadline:
            raise AssertionError(f"searching for {text!r} found {found}, expected {sorted(expected)}\n{state(folder, text)}")
        if retry_missing and now - asked >= 60:
            missing = sorted(set(expected) - set(found))
            if missing:
                print(f"Requesting indexing again for {', '.join(missing)}", flush=True)
                run("mdimport", "-i", *(folder / name for name in missing))
                asked = now
        time.sleep(5)


def state(folder, text):
    """What Spotlight and the importer hold for each archive, for a failed
    wait: whether a search finds it, and whether its imported text has `text`."""
    lines = []
    for path in sorted(Path(folder).iterdir()):
        dates = run("mdls", "-name", "kMDItemFSContentChangeDate", "-name", "kMDItemContentType", path, check=False).stdout
        plugin, imported = test_import(path)
        has = text in (imported or "")
        lines.append(f"  {path.name}: {' '.join(dates.split())}; imported text has it: {has}; {plugin}")
    by_query = run("mdfind", "-onlyin", folder, f'kMDItemTextContent == "*{text}*"cd', check=False).stdout.split()
    lines.append(f"  kMDItemTextContent query: {sorted(Path(line).name for line in by_query)}")
    return "\n".join(lines)


def test_import(path):
    """The importer and the text it gives one file, without the index."""
    result = run("mdimport", "-t", "-d3", path)
    output = result.stdout + result.stderr
    plugin = next((line for line in output.splitlines() if "Imported" in line), "")
    text = next((line.split("=", 1)[1].strip() for line in output.splitlines() if "kMDItemTextContent" in line), None)
    return plugin, text


def registered(bundle):
    """Whether Spotlight lists the importer at `bundle`. It keeps listing a
    deleted one for minutes, so only the path tells copies apart."""
    listing = run("mdimport", "-L", check=False)
    return f'"{bundle}"' in listing.stdout + listing.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("app", type=Path, help="a packaged ArcForge.app with the importer")
    parser.add_argument("--creator", type=Path, help="Full afc used only to prepare and check the Free package's fixtures")
    parser.add_argument("--open-result", type=Path, metavar="DRIVER",
                        help="also open a search match with the compiled Finder driver in a disposable Mac VM")
    parser.add_argument("--wait", type=int, default=600, help="seconds to wait for each index change (default 600)")
    args = parser.parse_args()
    global WAIT
    WAIT = args.wait
    if platform.system() != "Darwin":
        parser.error("Spotlight runs on macOS")
    app = args.app.resolve()
    bundled = app / "Contents/PlugIns" / NAME
    cli = args.creator.resolve() if args.creator else app / "Contents/MacOS/afc"
    if not bundled.is_dir() or not cli.is_file():
        parser.error(f"{app} has no Spotlight importer or no afc")
    variant = json.loads((app / "Contents/Resources/BUILD-INFO.json").read_text())["variant"]
    if variant not in ("free", "full"):
        parser.error("Use a packaged Free or Full direct download")
    full = variant == "full"
    if not full and not args.creator:
        parser.error("Free requires --creator with a Full afc to prepare the fixtures")
    # The home folder is on the data volume; mdutil reports volumes only.
    volume = run("df", Path.home()).stdout.splitlines()[-1].split()[-1]
    status = run("mdutil", "-s", volume, check=False).stdout
    if "Indexing enabled" not in status:
        parser.error(f"Spotlight does not index {volume}: {status.strip()}")
    installed = Path.home() / "Library/Spotlight" / NAME
    if installed.exists():
        parser.error(f"{installed} exists; remove it first, the check leaves no importer behind")

    work = Path.home() / f"arcforge-spotlight-check-{secrets.token_hex(4)}"
    token = f"zq{secrets.token_hex(4)}"
    changed = f"zr{secrets.token_hex(4)}"
    body = f"zb{secrets.token_hex(4)}"
    report = []
    try:
        print(f"Preparing {variant} Spotlight fixtures", flush=True)
        source = work / "source"
        (source / "Reports").mkdir(parents=True)
        (source / "Reports" / f"{token}-invoice.pdf").write_bytes(b"%PDF-1.4\n")
        (source / "Reports" / "Itinerary.txt").write_text(f"route {body}\n")
        (source / "notes.txt").write_text(f"notes {body}\n")
        many = source / "Many"
        many.mkdir()
        for index in range(20_000):
            (many / f"{index:05}").write_bytes(b"")
        (many / f"{token}-last.txt").write_bytes(b"")
        archives = work / "archives"
        archives.mkdir()

        def make(name, entries, *options, password=None):
            arguments = [cli, "create", archives / name, *entries, *options]
            if password:
                arguments.append("--password-stdin")
            subprocess.run([str(arg) for arg in arguments], input=password, capture_output=True, text=True, check=True, cwd=source)

        make("plain.7z", ["Reports", "notes.txt"], "--format", "7z")
        make("plain.tar.xz", ["Reports", "notes.txt"], "--format", "tar.xz")
        if not full:
            make("second.tar.xz", ["Reports"], "--format", "tar.xz")
        make("plain.rar", ["Reports", "notes.txt"], "--format", "rar")
        make("plain.zip", ["Reports", "notes.txt"])
        make("large.7z", ["Many"], "--format", "7z")
        # Keep the same 20,001 members and last search token. A longer
        # path in each entry pushes the 7z header over the background
        # reader's memory budget before it can return any names.
        over = source / "Long folder name to exceed the background metadata allowance for the compressed file listing"
        many.rename(over)
        make("over-budget.7z", [over.name], "--format", "7z")
        check_large_fixtures(cli, archives / "large.7z", archives / "over-budget.7z", over.name, token)
        make("names-encrypted.7z", ["Reports"], "--format", "7z", "--encrypt-names", password="secret\n")
        make("content-encrypted.7z", ["Reports"], "--format", "7z", password="secret\n")
        damaged = (archives / "plain.7z").read_bytes()
        (archives / "damaged.7z").write_bytes(damaged[: len(damaged) // 2])

        # Before the install: Spotlight indexes the archives by their own
        # names and metadata, and by the names macOS's importer reads from
        # the ZIP. ArcForge's bundled importer is not active.
        print("Checking the system index before installation", flush=True)
        run("mdimport", "-i", archives)
        wait_for(archives, token, ["plain.zip"])
        if registered(bundled):
            raise AssertionError("Spotlight lists the importer inside the app before it is installed")
        report.append("before install: only the ZIP, through macOS's own importer; ArcForge's importer not listed")

        print("Installing the importer and looking up the last member", flush=True)
        installed.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(bundled, installed, symlinks=True)
        deadline = time.monotonic() + WAIT
        while not registered(installed):
            if time.monotonic() > deadline:
                raise AssertionError("Spotlight did not list the installed importer")
            time.sleep(2)
        run("mdimport", "-r", installed)
        extra = ["large.7z", "plain.7z", "plain.rar"] if full else ["second.tar.xz"]
        found = wait_for(archives, token, ["plain.tar.xz", "plain.zip", *extra], retry_missing=True)
        results = wait_for(archives, "Itinerary.txt", [name for name in found if name != "large.7z"],
                           retry_missing=True)
        report.append(f"after install: {', '.join(found)}")
        if args.open_result:
            print("Opening the matching TAR.XZ and searching its members", flush=True)
            match = next(name for name in results if name == "plain.tar.xz")
            run(args.open_result.resolve(), app, Path.cwd() / "out", "--spotlight", archives / match)
            report.append("opened plain.tar.xz, found Reports/Itinerary.txt and restored the list with Escape")

        # Inspect a byte-identical copy through the real importer. Spotlight
        # normally skips indexing the system temporary directory altogether.
        print("Checking the importer directly, including temporary copies", flush=True)
        with tempfile.TemporaryDirectory(dir="/private/tmp") as folder:
            copy = Path(folder) / "copy.tar.xz"
            shutil.copyfile(archives / "plain.tar.xz", copy)
            plugin, text = test_import(copy)
            if NAME not in plugin or text:
                raise AssertionError(f"temporary TAR.XZ: expected ArcForge and no names, got {plugin} {text!r}")
        # A custom session root can be in an indexed folder even though
        # the worker itself sees a different TMPDIR.
        session = work / "scratch" / "arcforge-501" / ("session-" + secrets.token_hex(16))
        for folder in ("copy-1/entry", "work-2/items", "work-notes/items"):
            copy = session / folder / "copy.tar.xz"
            copy.parent.mkdir(parents=True)
            shutil.copyfile(archives / "plain.tar.xz", copy)
            plugin, text = test_import(copy)
            ordinary = folder == "work-notes/items"
            if NAME not in plugin or bool(text) != ordinary:
                raise AssertionError(f"{folder}: unexpected temporary copy classification")
            if ordinary and ("Itinerary.txt" not in text or body in text):
                raise AssertionError("the ordinary neighbor must expose only entry names")
        report.append("system temporary, recovery and transfer copies: no names, ordinary neighbor searchable")
        leaked = set(search(archives, body)) - {"plain.zip"}
        if leaked:
            raise AssertionError(f"Spotlight found a file body in {sorted(leaked)}")

        for name, expected in [
            ("plain.tar.xz", True),
            ("plain.7z", full),
            ("large.7z", full),
            ("over-budget.7z", False),
            ("plain.rar", full),
            ("names-encrypted.7z", False),
            ("content-encrypted.7z", False),
            ("damaged.7z", False),
        ]:
            plugin, text = test_import(archives / name)
            if "ArcForgeSpotlight.mdimporter" not in plugin:
                raise AssertionError(f"{name}: not imported with ArcForge's importer: {plugin}")
            if bool(text) != expected:
                raise AssertionError(f"{name}: text {text!r}")
            if expected and name.startswith("plain.") and (token not in text or "Itinerary.txt" not in text or body in text):
                raise AssertionError(f"{name} must expose the member names and omit file contents")
            report.append(f"{name}: {'names' if expected else 'no names'}")

        # A changed archive is indexed again; a deleted one leaves the index.
        print("Checking changes and deletion in the index", flush=True)
        (source / "Reports" / f"{token}-invoice.pdf").rename(source / "Reports" / f"{changed}-invoice.pdf")
        replacement, kind = ("plain.7z", "7z") if full else ("second.tar.xz", "tar.xz")
        (archives / replacement).unlink()
        make(replacement, ["Reports", "notes.txt"], "--format", kind)
        (archives / "plain.tar.xz").unlink()
        run("mdimport", "-i", archives)
        wait_for(archives, changed, [replacement], retry_missing=True)
        wait_for(archives, token, ["large.7z", "plain.rar", "plain.zip"] if full else ["plain.zip"])
        report.append(f"changed {replacement} found by its new name only, deleted plain.tar.xz gone")

        # As Remove Spotlight Importer does: Spotlight keeps the removed
        # importer for a while, and an archive indexed meanwhile is read by
        # it again.
        print("Removing the importer and checking the index again", flush=True)
        shutil.rmtree(installed)
        deadline = time.monotonic() + WAIT
        while registered(installed):
            if time.monotonic() > deadline:
                raise AssertionError("Spotlight still lists the removed importer")
            time.sleep(2)
        run("mdimport", "-r", bundled)
        wait_for(archives, token, ["plain.zip"])
        wait_for(archives, changed, [])
        report.append("after removal: the names leave the index; macOS still indexes the ZIP")
    finally:
        if installed.exists():
            shutil.rmtree(installed)
            run("mdimport", "-r", bundled, check=False)
        shutil.rmtree(work, ignore_errors=True)
    product = run("sw_vers", "-productVersion").stdout.strip()
    print(f"Spotlight importer ({variant}) checked on macOS {product} {platform.machine()}:")
    for line in report:
        print(f"  {line}")


if __name__ == "__main__":
    try:
        main()
    except (AssertionError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or ""
        sys.exit(f"Spotlight importer check failed: {error} {detail}".strip())
