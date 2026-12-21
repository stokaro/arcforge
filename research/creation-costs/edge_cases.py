"""Exercise ordinary TAR creation with many links and nested temporary storage."""

import argparse
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile


def create(cli, root, source, out, scratch):
    env = dict(os.environ, TMPDIR=str(scratch), TEMP=str(scratch), TMP=str(scratch))
    return subprocess.run([cli, "create", out, source], cwd=root, env=env, capture_output=True, timeout=300)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--root", type=Path)
    cases = ["temp-in-tree", "temp-below", "session-root", "many-links", "wide-folder"]
    parser.add_argument("--case", action="append", choices=cases)
    args = parser.parse_args()
    cli = args.cli.resolve()
    errors = 0
    for case in args.case or cases:
        with tempfile.TemporaryDirectory(dir=args.root) as work:
            root = Path(work).resolve()
            src = root / "src"
            src.mkdir()
            (src / "file").write_bytes(b"keep")
            scratch = root / "outside"
            scratch.mkdir()
            if case == "session-root":
                name = f"arcforge-{os.geteuid()}" if os.name == "posix" else "arcforge-sessions"
                src = src.rename(scratch / name)
                src.chmod(0o700)
            if case == "temp-in-tree":
                scratch = src
            if case == "temp-below":
                scratch = src / "zz-temp"
                scratch.mkdir()
            links = case == "many-links"
            count = 45_000 if links else 60_000 if case == "wide-folder" else 10_000
            for i in range(count):
                path = src / f"l{i:05}"
                if links:
                    path.symlink_to("file")
                else:
                    path.touch()
            result = create(cli, root, src.relative_to(root), "test.tar", scratch)
            if result.returncode:
                print(case, result.returncode, result.stderr.decode(errors="replace")[:200], flush=True)
                errors += 1
                continue
            with tarfile.open(root / "test.tar", "r|") as archive:
                names = [src.name, f"{src.name}/file"] + [f"{src.name}/l{i:05}" for i in range(count)]
                if case == "temp-below":
                    names.append("src/zz-temp")
                ok = True
                total = 0
                for item in archive:
                    ok &= total < len(names) and item.name == names[total]
                    if links and total >= 2:
                        ok &= item.issym() and item.linkname == "file"
                    total += 1
                ok &= total == len(names)
            ok &= b"Warning:" not in result.stdout
            errors += int(not ok)
            print(case, total, "ok" if ok else "mismatch", flush=True)
    if errors:
        raise SystemExit(f"{errors} failed cases")


if __name__ == "__main__":
    main()
