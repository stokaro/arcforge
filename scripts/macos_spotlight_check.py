#!/usr/bin/env python3
"""Check ArcForge's Spotlight importer with real Spotlight searches (#104).

Run it on a Mac with Spotlight indexing the home folder, with a packaged
ArcForge.app of a direct-download variant:

    python3 -B scripts/macos_spotlight_check.py path/to/ArcForge.app

It installs the importer the way Install Spotlight Importer… does: it copies
the app's Contents/PlugIns/ArcForgeSpotlight.mdimporter to ~/Library/Spotlight
and asks Spotlight to index the importer's types again. It creates archives
with the app's arcforge-cli in a new folder of the home folder, and searches
for the name of a file inside them. The archives' own names never contain
that name, so a match comes from the importer, not from the file name. Then
it changes and deletes archives, removes the importer as Remove Spotlight
Importer… does, and checks that the names leave the index.

It refuses to run when an importer is already installed, and removes
everything it created, the importer included, even when a check fails.
"""

import argparse
from pathlib import Path
import platform
import secrets
import shutil
import subprocess
import sys
import time

NAME = "ArcForgeSpotlight.mdimporter"
# Spotlight notices a new or changed file on its own, which took several
# minutes for the importer's types on macOS 27.2.
WAIT = 600


def run(*args, stdin=None, check=True):
    return subprocess.run([str(arg) for arg in args], input=stdin, capture_output=True, text=True, check=check)


def search(folder, text):
    """The files under `folder` that a Spotlight search for `text` finds."""
    found = run("mdfind", "-onlyin", folder, text).stdout.splitlines()
    return sorted(Path(line).name for line in found if line)


def wait_for(folder, text, expected):
    deadline = time.monotonic() + WAIT
    while True:
        found = search(folder, text)
        if found == sorted(expected):
            return found
        if time.monotonic() > deadline:
            raise AssertionError(f"searching for {text!r} found {found}, expected {sorted(expected)}")
        time.sleep(5)


def test_import(path):
    """The importer and the text it gives one file, without the index."""
    result = run("mdimport", "-t", "-d3", path)
    output = result.stdout + result.stderr
    plugin = next((line for line in output.splitlines() if "Imported" in line), "")
    text = next((line.split("=", 1)[1].strip() for line in output.splitlines() if "kMDItemTextContent" in line), None)
    return plugin, text


def registered():
    listing = run("mdimport", "-L", check=False)
    return NAME in listing.stdout + listing.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("app", type=Path, help="a packaged ArcForge.app with the importer")
    args = parser.parse_args()
    if platform.system() != "Darwin":
        parser.error("Spotlight runs on macOS")
    app = args.app.resolve()
    bundled = app / "Contents/PlugIns" / NAME
    cli = app / "Contents/MacOS/arcforge-cli"
    if not bundled.is_dir() or not cli.is_file():
        parser.error(f"{app} has no Spotlight importer or no arcforge-cli")
    installed = Path.home() / "Library/Spotlight" / NAME
    if installed.exists():
        parser.error(f"{installed} exists; remove it first, the check leaves no importer behind")

    work = Path.home() / f"arcforge-spotlight-check-{secrets.token_hex(4)}"
    token = f"zq{secrets.token_hex(4)}"
    changed = f"zr{secrets.token_hex(4)}"
    report = []
    try:
        source = work / "source"
        (source / "Reports").mkdir(parents=True)
        (source / "Reports" / f"{token}-invoice.pdf").write_bytes(b"%PDF-1.4\n")
        (source / "notes.txt").write_text("notes\n")
        many = source / "Many"
        many.mkdir()
        for index in range(20_000):
            (many / f"item-{index:05}.txt").write_bytes(b"")
        (many / f"{token}-last.txt").write_bytes(b"")
        archives = work / "archives"
        archives.mkdir()

        def make(name, entries, *options, password=None):
            arguments = [cli, "create", *entries, "--output", archives / name, *options]
            if password:
                arguments.append("--password-stdin")
            subprocess.run([str(arg) for arg in arguments], input=password, capture_output=True, text=True, check=True, cwd=source)

        make("plain.7z", ["Reports", "notes.txt"], "--format", "7z")
        make("plain.tar.xz", ["Reports", "notes.txt"], "--format", "tar.xz")
        make("plain.rar", ["Reports", "notes.txt"], "--format", "rar")
        make("plain.zip", ["Reports", "notes.txt"])
        make("large.7z", ["Many"], "--format", "7z")
        make("names-encrypted.7z", ["Reports"], "--format", "7z", "--encrypt-names", password="secret\n")
        make("content-encrypted.7z", ["Reports"], "--format", "7z", password="secret\n")
        damaged = (archives / "plain.7z").read_bytes()
        (archives / "damaged.7z").write_bytes(damaged[: len(damaged) // 2])

        # Before the install: Spotlight indexes the archives by their own
        # names and metadata, and by the names macOS's importer reads from
        # the ZIP. ArcForge's bundled importer is not active.
        run("mdimport", "-i", archives)
        wait_for(archives, token, ["plain.zip"])
        if registered():
            raise AssertionError("Spotlight lists ArcForge's importer before it is installed")
        report.append("before install: only the ZIP, through macOS's own importer; ArcForge's importer not listed")

        installed.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(bundled, installed, symlinks=True)
        deadline = time.monotonic() + WAIT
        while not registered():
            if time.monotonic() > deadline:
                raise AssertionError("Spotlight did not list the installed importer")
            time.sleep(2)
        run("mdimport", "-r", installed)
        found = wait_for(archives, token, ["large.7z", "plain.7z", "plain.rar", "plain.tar.xz", "plain.zip"])
        report.append(f"after install: {', '.join(found)}")

        for name, expected in [
            ("plain.7z", True),
            ("large.7z", True),
            ("names-encrypted.7z", False),
            ("content-encrypted.7z", False),
            ("damaged.7z", False),
        ]:
            plugin, text = test_import(archives / name)
            if "ArcForgeSpotlight.mdimporter" not in plugin:
                raise AssertionError(f"{name}: not imported with ArcForge's importer: {plugin}")
            if bool(text) != expected:
                raise AssertionError(f"{name}: text {text!r}")
            report.append(f"{name}: {'names' if expected else 'no names'}")

        # A changed archive is indexed again; a deleted one leaves the index.
        (source / "Reports" / f"{token}-invoice.pdf").rename(source / "Reports" / f"{changed}-invoice.pdf")
        (archives / "plain.7z").unlink()
        make("plain.7z", ["Reports", "notes.txt"], "--format", "7z")
        (archives / "plain.tar.xz").unlink()
        wait_for(archives, changed, ["plain.7z"])
        wait_for(archives, token, ["large.7z", "plain.rar", "plain.zip"])
        report.append("changed plain.7z found by its new name only; deleted plain.tar.xz gone")

        shutil.rmtree(installed)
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
    print(f"Spotlight importer checked on macOS {product} {platform.machine()}:")
    for line in report:
        print(f"  {line}")


if __name__ == "__main__":
    try:
        main()
    except (AssertionError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or ""
        sys.exit(f"Spotlight importer check failed: {error} {detail}".strip())
