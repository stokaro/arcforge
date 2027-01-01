"""Replay the three-file workspace selection through the shipped CLI on each OS."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import zipfile

from windows_workspace_fixtures import generate


def digest(data):
    return sha256(data).hexdigest()


def snapshot(folder):
    return {path.relative_to(folder).as_posix(): digest(path.read_bytes())
            for path in folder.rglob("*") if path.is_file()}


def check(cli, root):
    generate(root, large=False)
    archive = root / "Field notes.zip"
    original = digest(archive.read_bytes())
    selection = ["Illustrations/" + name + ".png"
                 for name in ("Alpine lake", "Blue hour", "First light")]
    with zipfile.ZipFile(archive) as source:
        expected = {name: digest(source.read(name)) for name in selection}
    first, second, third = selection
    destination = root / "Projects"
    initial = snapshot(destination)
    assert set(initial) == {first, second}

    def run(*options, blocked=False):
        result = subprocess.run(
            [cli, "extract", archive, "--include", "*.png", "--exclude",
             "Pine valley.png", "--json", *options],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False,
        )
        if (result.returncode != 0) != blocked:
            raise AssertionError((options, result.returncode, result.stdout, result.stderr))
        if blocked:
            error = json.loads(result.stderr)["data"]["error"]
            assert error["kind"] == "output_conflicts", error
            assert [p.replace("\\", "/") for p in error["detail"]["paths"]] == [third], error
            return
        return json.loads(result.stdout)

    def plan(count, *choices):
        before = snapshot(destination)
        data = run("--into", destination, "--dry-run", *choices)["data"]
        assert data["blocked"] == count, data
        assert snapshot(destination) == before
        return {item["path"].replace("\\", "/"): item for item in data["items"]}

    clean = root / "New"
    run("-o", clean, "--dry-run")
    assert not clean.exists()
    run("-o", clean)
    assert snapshot(clean) == expected
    # Cancel after one decision. Retrying without it must ask again.
    one = ["--choice", first + "=keep-both"]
    two = [*one, "--choice", second + "=skip"]
    plan(2)
    plan(1, *one)
    plan(2)
    plan(0, *two)
    # A new file arrives after review. Refuse the entire write and re-plan.
    (destination / third).write_bytes(b"added during review\n")
    late = {**initial, third: digest(b"added during review\n")}
    run("--into", destination, *two, blocked=True)
    assert snapshot(destination) == late
    assert plan(1, *two)[third]["action"] == "blocked"
    resolved = [*two, "--choice", third + "=replace"]
    reviewed = plan(0, *resolved)
    renamed = reviewed[first]["written"].replace("\\", "/")
    assert renamed not in late
    assert reviewed[second]["action"] == "skip"
    run("--into", destination, *resolved)
    final = snapshot(destination)
    assert final == {**initial, renamed: expected[first], third: expected[third]}
    assert digest(archive.read_bytes()) == original
    print(json.dumps({"input": original, "clean": expected, "resolved": final}, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        check(args.cli.resolve(strict=True), Path(directory) / "Workspace")
