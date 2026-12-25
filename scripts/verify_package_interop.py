#!/usr/bin/env python3
"""Packages and Unix archives against their own tools (#85).

Every file of tests/fixtures/package-corpus.txt that a tool on this system
reads is extracted twice, into new folders: by ArcForge's CLI and by the
format's own tool (ar, cpio, dpkg-deb, rpm2cpio, bsdtar or xar, pkgutil).
The trees are compared: each regular file byte for byte and by its
permission bits, each symbolic link by its target. A file only one side
writes fails the run unless it is a difference that docs/packages.md
describes, such as a device that ArcForge does not create or the RPM
headers that ArcForge shows as files; the report names each one.

    python3 -I scripts/verify_package_interop.py --cli target/debug/afc \\
        --corpus tests/fixtures/package-corpus.txt --directory /tmp/package-interop

Run it as root in a throwaway container to let the tools create devices and
owners, as the corpus was made. Nothing is installed and no script runs.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import sys

TIMEOUT = 120
LOCATION = re.compile(rb'install-location="([^"]*)"')

# RPM's script tags, as ArcForge names the scripts in Package Data/Scripts.
RPM_SCRIPTS = {
    "pre": "PREIN",
    "post": "POSTIN",
    "preun": "PREUN",
    "postun": "POSTUN",
    "pretrans": "PRETRANS",
    "posttrans": "POSTTRANS",
    "verifyscript": "VERIFYSCRIPT",
}


class Failure(Exception):
    pass


class Skip(Exception):
    """No tool on this system reads the file correctly; the reason says why."""


def require(condition, message):
    if not condition:
        raise Failure(message)


def run(argv, cwd=None, data=None, allowed=(0,)):
    result = subprocess.run(
        [str(part) for part in argv],
        cwd=cwd,
        input=data,
        stdin=None if data is not None else subprocess.DEVNULL,
        capture_output=True,
        timeout=TIMEOUT,
        check=False,
    )
    require(
        result.returncode in allowed,
        f"{argv}: exit {result.returncode}: {result.stderr.decode(errors='replace')}",
    )
    return result


def corpus(path):
    rows = []
    for line in path.read_text().splitlines():
        if line.startswith("#") or not line.strip():
            continue
        name, format_id, data = line.split(" ", 2)
        rows.append((name, format_id, bytes.fromhex("".join(data.split()))))
    return rows


def tree(root):
    """Path -> ("file", mode, sha256) | ("symlink", target) | ("special", kind)."""
    found = {}
    for folder, folders, files in os.walk(root):
        for name in folders + files:
            path = Path(folder) / name
            relative = path.relative_to(root).as_posix()
            info = path.lstat()
            if stat.S_ISLNK(info.st_mode):
                found[relative] = ("symlink", os.readlink(path))
            elif stat.S_ISREG(info.st_mode):
                found[relative] = ("file", oct(info.st_mode & 0o777),
                                   sha256(path.read_bytes()).hexdigest())
            elif not stat.S_ISDIR(info.st_mode):
                found[relative] = ("special", stat.filemode(info.st_mode)[0])
    return found


class Tools:
    def __init__(self):
        self.which = {name: shutil.which(name) for name in [
            "ar", "cpio", "dpkg-deb", "rpm2cpio", "rpm", "bsdtar", "xar", "pkgutil",
            "gzip", "bzip2", "xz", "zstd",
        ]}
        self.gnu_cpio = False
        if self.which["cpio"]:
            version = run(["cpio", "--version"], allowed=(0, 1, 64))
            self.gnu_cpio = b"GNU cpio" in version.stdout
        # Apple's ar reads BSD names only; GNU ar reads both.
        self.gnu_ar = False
        if self.which["ar"]:
            version = run(["ar", "--version"], allowed=range(256))
            self.gnu_ar = b"GNU ar" in version.stdout

    def has(self, *names):
        return all(self.which[name] for name in names)

    def versions(self):
        found = {}
        for name, argv in {
            "ar": ["ar", "--version"],
            "cpio": ["cpio", "--version"],
            "dpkg-deb": ["dpkg-deb", "--version"],
            "rpm": ["rpm", "--version"],
            "bsdtar": ["bsdtar", "--version"],
            "xar": ["xar", "--version"],
        }.items():
            if self.which[name]:
                result = run(argv, allowed=range(256))
                text = (result.stdout or result.stderr).decode(errors="replace").strip()
                line = text.splitlines()[0] if text else ""
                # Apple's ar has no version option and prints its usage.
                found[name] = line if line and not line.startswith("usage") else "present, no version"
        if self.which["pkgutil"]:
            found["pkgutil"] = "macOS " + platform.mac_ver()[0]
        return found

    def decompress(self, data):
        """The CPIO inside a compressed stream, by the stream's magic."""
        for magic, argv in [
            (b"\x1f\x8b", ["gzip", "-dc"]),
            (b"BZh", ["bzip2", "-dc"]),
            (b"\xfd7zXZ", ["xz", "-dc"]),
            (b"\x28\xb5\x2f\xfd", ["zstd", "-dcq"]),
            (b"\x5d\x00\x00", ["xz", "--format=lzma", "-dc"]),
        ]:
            if data.startswith(magic):
                require(self.which[argv[0]], f"{argv[0]} is needed")
                return run(argv, data=data).stdout
        return data

    def cpio(self, data, target):
        target.mkdir(parents=True, exist_ok=True)
        options = ["-idm", "--quiet"]
        if self.gnu_cpio:
            options.append("--no-absolute-filenames")
        run(["cpio", *options], cwd=target, data=self.decompress(data))


def extract_with_tool(tools, name, format_id, path, target):
    """Extract as the format's tool does, in ArcForge's layout. Returns the
    tool's name, or None when no tool here reads the file."""
    if format_id == "ar":
        if name == "thin.a":
            if not tools.gnu_ar:
                raise Skip("GNU ar p reads the external members")
            target.mkdir()
            for leaf in ("short.txt", "odd.txt"):
                data = run(["ar", "p", path.name, leaf], cwd=path.parent).stdout
                (target / leaf).write_bytes(data)
                (target / leaf).chmod(0o644)
            return "GNU ar p"
        if not tools.has("ar"):
            return None
        target.mkdir()
        if not tools.gnu_ar:
            names = run(["ar", "t", path]).stdout.decode(errors="replace").splitlines()
            if any(name.endswith("/") for name in names):
                if tools.has("bsdtar") and run(["bsdtar", "-xpf", path, "-C", target],
                                               allowed=(0, 1)).returncode == 0:
                    return "bsdtar"
                raise Skip("Apple's ar does not read GNU and System V names, and this "
                           "bsdtar fails on them; GNU ar compares it")
        run(["ar", "x", path], cwd=target)
        return "ar"
    if format_id == "cpio":
        if not tools.has("cpio"):
            return None
        tools.cpio(path.read_bytes(), target)
        return "cpio"
    if format_id == "deb":
        if not tools.has("dpkg-deb"):
            return None
        run(["dpkg-deb", "-x", path, target])
        run(["dpkg-deb", "-e", path, target / "Package Data"])
        return "dpkg-deb"
    if format_id == "rpm":
        if not tools.has("rpm2cpio", "cpio"):
            return None
        payload = run(["rpm2cpio", path], allowed=(0, 1, 2))
        if payload.returncode != 0 or not payload.stdout:
            return None
        tools.cpio(payload.stdout, target)
        return "rpm2cpio"
    if format_id == "xar":
        # libarchive reads a table of contents with a SHA-1 or MD5 checksum
        # only; xar reads the others.
        target.mkdir()
        if tools.has("bsdtar") and run(["bsdtar", "-xpf", path, "-C", target],
                                       allowed=(0, 1)).returncode == 0:
            return "bsdtar"
        if tools.has("xar"):
            shutil.rmtree(target)
            target.mkdir()
            if run(["xar", "-xf", path, "-C", target], allowed=range(256)).returncode == 0:
                return "xar"
            raise Skip("libarchive reads no SHA-256 or SHA-512 table of contents, and this "
                       "xar fails on the Base64 names it writes; Apple's xar compares it")
        return None
    if format_id == "pkg":
        return extract_pkg(tools, path, target)
    raise Failure(f"{name}: unknown format {format_id}")


def extract_pkg(tools, path, target):
    expanded = target.with_name(target.name + "-expanded")
    if not tools.has("pkgutil"):
        # pkgbuild gives several payload members one inode, each with its
        # own data. GNU cpio and libarchive take them for hard links and
        # write other bytes, so only Apple's tools are a reference.
        raise Skip("only pkgutil reads a pkgbuild payload as it is meant")
    run(["pkgutil", "--expand-full", path, expanded])
    target.mkdir()
    for folder, folders, files in os.walk(expanded):
        for name in folders + files:
            source = Path(folder) / name
            relative = source.relative_to(expanded).as_posix()
            component, rest = "", relative
            if "/" in relative and relative.split("/", 1)[0].endswith(".pkg"):
                component, rest = relative.split("/", 1)
                component += "/"
            if rest in ("Payload", "Scripts") or source.is_dir() and not source.is_symlink():
                continue
            if rest.startswith("Payload/"):
                info = expanded / component / "PackageInfo"
                found = LOCATION.search(info.read_bytes()) if info.exists() else None
                location = found.group(1).decode().strip("/") if found else ""
                destination = "/".join(part for part in (location, rest[len("Payload/"):]) if part)
            else:
                destination = f"Package Data/{component}{rest}"
            output = target / destination
            output.parent.mkdir(parents=True, exist_ok=True)
            if source.is_symlink():
                os.symlink(os.readlink(source), output)
            else:
                shutil.copy2(source, output)
    return "pkgutil"


def explain_arcforge_only(tools, format_id, path, relative, written):
    """Why ArcForge writes a file the tool does not, or None."""
    if format_id == "ar" and relative.startswith("__.SYMDEF"):
        return "the BSD symbol table, a member that Apple's ar extracts and GNU ar does not"
    if format_id == "rpm" and relative in ("Package Data/Header", "Package Data/Signature Header"):
        return "the RPM header structure, shown as a file"
    if format_id == "rpm" and relative.startswith("Package Data/Scripts/"):
        script = relative.rsplit("/", 1)[1]
        tag = RPM_SCRIPTS.get(script)
        if tag is None or not tools.has("rpm"):
            return "a script of the header; no tool here prints it"
        text = run(["rpm", "-qp", "--nosignature", "--nodigest", "--qf", f"%{{{tag}}}", path]).stdout
        require(text == written.read_bytes(), f"{relative}: the script rpm prints differs")
        return f"the script rpm -qp --qf %{{{tag}}} prints, byte for byte"
    if format_id == "deb" and relative.startswith("Package Data/"):
        member = relative.split("/", 1)[1]
        # bsdtar reads the GNU names of a DEB's members on every system.
        if tools.has("bsdtar"):
            listing, extract, how = ["bsdtar", "-tf"], ["bsdtar", "-xOf"], "bsdtar -xOf"
        elif tools.gnu_ar:
            listing, extract, how = ["ar", "t"], ["ar", "p"], "ar p"
        else:
            return None
        listed = run([*listing, path]).stdout.decode(errors="replace").split()
        if member in listed:
            data = run([*extract, path, member]).stdout
            require(data == written.read_bytes(), f"{relative}: differs from the ar member")
            return f"an ar member beside control and data, the same bytes as {how} prints"
    return None


def explain_tool_only(format_id, relative, kind):
    if kind[0] == "special":
        return "a device or FIFO, which ArcForge never creates"
    if format_id == "ar" and relative.split("/")[-1].startswith("__.SYMDEF"):
        return "the symbol table, which ArcForge names in Info and does not list"
    return None


def compare(tools, name, format_id, path, arcforge, tool_root, modeless):
    ours, theirs = tree(arcforge), tree(tool_root)
    matched, notes = 0, []
    for relative, kind in sorted(theirs.items()):
        if relative not in ours:
            reason = explain_tool_only(format_id, relative, kind)
            require(reason, f"{name}: {relative} is written by the tool and not by ArcForge")
            notes.append({"path": relative, "only": "tool", "reason": reason})
            continue
        found = ours[relative]
        if relative in modeless and found[0] == kind[0] == "file" and found[2] == kind[2]:
            # The archive records no mode: each side uses its own default.
            notes.append({"path": relative, "only": "mode",
                          "reason": f"no mode recorded; ArcForge {found[1]}, the tool {kind[1]}"})
        else:
            require(found == kind, f"{name}: {relative}: ArcForge {found}, the tool {kind}")
        matched += 1
    for relative in sorted(set(ours) - set(theirs)):
        reason = explain_arcforge_only(tools, format_id, path, relative, arcforge / relative)
        require(reason, f"{name}: {relative} is written by ArcForge and not by the tool")
        notes.append({"path": relative, "only": "arcforge", "reason": reason})
    return matched, notes


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=False)
    # The tools and ArcForge both get the modes the archives record.
    os.umask(0)
    tools = Tools()
    report = {
        "schema_version": 1,
        "platform": platform.platform(),
        "python": sys.version.split()[0],
        "tools": tools.versions(),
        "fixtures": [],
    }
    failures = 0
    for name, format_id, data in corpus(args.corpus):
        work = directory / name
        work.mkdir()
        path = work / name
        path.write_bytes(data)
        entry = {"fixture": name, "format": format_id}
        try:
            ours = work / "arcforge"
            # AppleDouble members as the tools here treat them: Apple's tools
            # apply them, the others write them as files.
            apple_double = "apply" if sys.platform == "darwin" else "keep"
            chosen = []
            if name == "thin.a":
                for leaf, content in (("short.txt", b"short\n"), ("odd.txt", b"odd length\n\n\n")):
                    sibling = work / leaf
                    sibling.write_bytes(content)
                    sibling.chmod(0o644)
                    chosen.extend(["--sidecar", f"{leaf}={sibling}"])
                # Having the reference files beside the index is not consent.
                run([cli, "extract", "--json", "--output", work / "denied", "--", path],
                    allowed=(18,))
                require(not any((work / "denied").rglob("*")), "unapproved thin members written")
            result = run([cli, "extract", "--json", "--names", "stop", "--preserve-metadata",
                          "--apple-double", apple_double, "--output", ours, *chosen, "--", path],
                         allowed=(0, 4))
            if result.returncode == 4:
                error = json.loads(result.stderr)["data"]["error"]
                require(error["kind"] == "path_collision",
                        f"{name}: the extraction failed: {error}")
                entry["result"] = "refused"
                entry["reason"] = ("two members have one name; ArcForge gives the second a new "
                                   "name, where the tool writes it over the first")
                report["fixtures"].append(entry)
                continue
            tool = extract_with_tool(tools, name, format_id, path, work / "tool")
            if tool is None:
                entry["result"] = "skipped"
                entry["reason"] = "no tool on this system reads it"
            else:
                listing = run([cli, "list", "--json", "--", path]).stdout
                modeless = {
                    item["name"]["display"]
                    for item in json.loads(listing)["data"]["entries"]
                    if item.get("unix_mode") is None
                }
                matched, notes = compare(tools, name, format_id, path, ours, work / "tool",
                                         modeless)
                entry.update({"tool": tool, "result": "matched", "matched": matched, "notes": notes})
        except Skip as reason:
            entry["result"] = "skipped"
            entry["reason"] = str(reason)
        except (Failure, subprocess.TimeoutExpired, OSError) as error:
            entry["result"] = "failed"
            entry["error"] = str(error)
            failures += 1
        report["fixtures"].append(entry)
    report["result"] = "failed" if failures else "passed"
    (directory / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    summary = {}
    for entry in report["fixtures"]:
        summary.setdefault(entry["result"], []).append(entry["fixture"])
    print(json.dumps({"result": report["result"], "tools": report["tools"], **summary,
                      "report": str(directory / "report.json")}, indent=2, ensure_ascii=False))
    for entry in report["fixtures"]:
        if entry["result"] == "failed":
            print(f"{entry['fixture']}: {entry['error']}", file=sys.stderr)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
