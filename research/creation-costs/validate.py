"""Check afc output against the two Rust comparison trees and independent readers.

Use only the public reference inputs and archives just built from them. Gross
times belong in compare.py. Verification here can read each entry repeatedly.
"""

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import benchmark_ouch_comparison as comparison


TREES = {
    "rust": "981228a8f679ae9e9dcc447a7fbaa379e338a83cb6270c1c421f1fae5da87a2f",
    "compiler": "e6994938f0ac01e85cc2e43111a07ad3d930f9441796eb4744f8ed40dcf6b863",
}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def attributes(root, names):
    records = {}
    for name, (kind, _) in names.items():
        if kind != "link":
            info = (root / name).lstat()
            records[name] = (kind, info.st_mtime_ns // 10**9, stat.S_IMODE(info.st_mode))
    return records


def compare_attributes(expected, actual):
    check(set(actual) == set(expected), "missing or extra metadata")
    for name, (kind, time, mode) in expected.items():
        item, mtime, permissions = actual[name]
        check(kind == item, f"{name} type")
        check(mtime == time, f"{name} timestamp {mtime} vs {time}")
        check(permissions is not None and stat.S_IMODE(permissions) == mode,
              f"{name} permissions {permissions} vs {mode}")
    return len(actual)


def validate(root, prefix, form, gnu, bsd, unzip):
    folder = "rust" if form == "tar" else "compiler"
    expected = comparison.tree_inventory(root / folder, folder)
    digest = comparison.inventory_digest(expected)
    check(digest == TREES[folder], f"unexpected {folder} inventory {digest}")
    path = root / (prefix + "." + form)
    found, result = comparison.archive_details(path, form)
    check(expected == found, f"{form} archive names or contents")
    records = attributes(root, expected)
    result["inventory"] = digest
    result["counts"] = dict(Counter(kind for kind, _ in found.values()))
    result["attributes_checked"] = compare_attributes(records, comparison.archive_metadata(path, form))
    result["readers"] = ["Python " + platform.python_version()]
    env = dict(os.environ, COPYFILE_DISABLE="1", TZ="UTC", LC_ALL="C")
    if form == "zip":
        subprocess.run([unzip, "-tqq", path], env=env, check=True)
        result["zip_test"] = subprocess.check_output([unzip, "-v"], env=env, text=True).splitlines()[0]
    for tool in ([bsd] if form == "zip" else [gnu, bsd]):
        version = subprocess.check_output([tool, "--version"], env=env, text=True).splitlines()[0].strip()
        check(("GNU tar" if tool == gnu else "bsdtar") in version, "need GNU tar and bsdtar")
        with tempfile.TemporaryDirectory(dir=root) as work:
            output = Path(work)
            flags = "-xzpf" if form == "tar.gz" else "-xpf"
            subprocess.run([tool, flags, path, "-C", output], check=True, env=env)
            check(list(output.iterdir()) == [output / folder], f"extra roots from {version}")
            actual = comparison.tree_inventory(output / folder, folder)
            check(actual == expected, f"{version} returned different contents")
            compare_attributes(records, attributes(output, actual))
        result["readers"].append(version)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--prefix", default="baseline")
    parser.add_argument("--case", action="append", choices=["tar", "tar.gz", "zip"])
    args = parser.parse_args()
    checks = {}
    for form in args.case or ["tar", "tar.gz", "zip"]:
        checks[form] = validate(
            args.root.resolve(), args.prefix, form,
            shutil.which("gtar") or shutil.which("tar"),
            shutil.which("bsdtar") or "/usr/bin/tar", shutil.which("unzip"),
        )
        print(form, "ok", file=sys.stderr, flush=True)
    print(json.dumps(checks, indent=2))


if __name__ == "__main__":
    main()
