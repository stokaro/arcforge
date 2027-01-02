#!/usr/bin/env python3
"""Route already-verified release assets to their distribution destinations.

Run the complete `cargo xtask verify-release --sign-macos` gate before prepare.
This helper preserves that inventory, isolates macOS from GitHub Releases, and
compares downloaded public assets with the exact bytes prepared for upload.
It does not replace package/signature verification or upload to a website.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tomllib


def inventory(root):
    manifest = json.loads((root / "release/targets.json").read_text())
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", version):
        raise ValueError("unsupported workspace version for release filenames")
    rows = manifest.get("targets", [])
    if manifest.get("schema_version") != 3 or len(rows) != 6:
        raise ValueError("release routing requires the six-target version 3 manifest")
    groups = {"github": set(), "macos-direct": set(), "windows-full": set()}
    seen = set()
    for row in rows:
        target = row.get("target", "")
        match = re.fullmatch(r"(?:x86_64|aarch64)-(unknown-linux-gnu|pc-windows-msvc|apple-darwin)", target)
        if match is None or target in seen:
            raise ValueError("unsupported or duplicate release target")
        seen.add(target)
        platform = match.group(1)
        extension = "tar.gz" if platform == "unknown-linux-gnu" else "zip"
        if row.get("archive") != extension:
            raise ValueError("release archive format does not match its platform")
        installer = "msi" if platform == "pc-windows-msvc" else None
        if row.get("installer") != installer:
            raise ValueError("release installer does not match its platform")
        # A macOS row names its disk image, but a signed release carries
        # none yet: the unsigned development image is never a release asset,
        # and the notarized image comes with Developer ID signing (#61).
        if (platform == "apple-darwin") != ("disk_image" in row):
            raise ValueError("only macOS rows name a disk image")
        stem = f"arcforge-{version}-{target}"
        archive = f"{stem}.{extension}"
        group = "macos-direct" if platform == "apple-darwin" else "github"
        app = "windows-full" if installer else group
        groups[app].update((archive, f"{archive}.sha256", f"{stem}.evidence.json"))
        # The C library package of #397 travels with its bundle: a signed
        # macOS one is the full edition's, which GitHub never gets.
        library = f"arcforge-library-{version}-{target}.{extension}"
        groups[group].update((library, f"{library}.sha256", f"{library}.evidence.json"))
        if installer:
            package = f"{stem}.{installer}"
            groups[app].update((package, f"{package}.sha256", f"{package}.evidence.json"))
    # The universal bundle holds both macOS architectures and has native
    # evidence from each. It is delivered like them, never on GitHub.
    universal = manifest.get("universal", {})
    slices = sorted(entry.get("target", "") for entry in universal.get("slices", []))
    if universal.get("target") != "universal-apple-darwin" or slices != ["aarch64-apple-darwin", "x86_64-apple-darwin"]:
        raise ValueError("the universal macOS bundle must join exactly the two macOS targets")
    stem = f"arcforge-{version}-universal-apple-darwin"
    groups["macos-direct"].update((f"{stem}.zip", f"{stem}.zip.sha256"))
    groups["macos-direct"].update(f"{stem}.{target.split('-')[0]}.evidence.json" for target in slices)
    return groups


def require_inventory(directory, names):
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("asset directory must be a regular directory")
    paths = list(directory.iterdir())
    actual = {path.name for path in paths}
    if actual != names:
        missing = sorted(names - actual)
        unexpected = sorted(actual - names)
        raise ValueError(f"incorrect asset inventory: missing={missing!r}, unexpected={unexpected!r}")
    if any(path.is_symlink() or not path.is_file() for path in paths):
        raise ValueError("release assets must be regular files, never directories or symlinks")


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            result.update(block)
    return result.digest()


def prepare(groups, directory, output):
    require_inventory(directory, set().union(*groups.values()))
    if output.exists() or output.is_symlink():
        raise ValueError("delivery output must be a new directory")
    output.mkdir()
    for group, names in groups.items():
        destination = output / group
        destination.mkdir()
        for name in sorted(names):
            source = directory / name
            copied = destination / name
            shutil.copyfile(source, copied)
            if digest(source) != digest(copied):
                raise ValueError(f"asset bytes changed during staging: {name}")
        require_inventory(destination, names)
    # A NUL-delimited list preserves complete paths without shell glob expansion.
    paths = [os.fsencode((output / "github" / name).resolve()) for name in sorted(groups["github"])]
    (output / "github-assets.nul").write_bytes(b"".join(path + b"\0" for path in paths))
    print(f"Prepared {len(groups['github'])} GitHub assets and {len(groups['macos-direct'])} macOS direct-delivery assets")


def compare(groups, prepared, downloaded):
    names = groups["github"]
    require_inventory(prepared, names)
    require_inventory(downloaded, names)
    for name in sorted(names):
        if digest(prepared / name) != digest(downloaded / name):
            raise ValueError(f"downloaded asset differs from the prepared bytes: {name}")
    print(f"Verified exact inventory and SHA-256 for {len(names)} downloaded GitHub assets; no macOS assets")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    stage = commands.add_parser("prepare", help="partition the complete verified inventory")
    stage.add_argument("--directory", required=True, type=Path)
    stage.add_argument("--output", required=True, type=Path)
    downloaded = commands.add_parser("compare", help="verify the downloaded GitHub subset")
    downloaded.add_argument("--prepared", required=True, type=Path)
    downloaded.add_argument("--downloaded", required=True, type=Path)
    args = parser.parse_args(argv)
    try:
        groups = inventory(Path(__file__).resolve().parents[1])
        if args.command == "prepare":
            prepare(groups, args.directory, args.output)
        else:
            compare(groups, args.prepared, args.downloaded)
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"Release asset routing failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
