"""Transfer a creation preset through the native editor and the matching afc.

Run 'prepare AFC WORK' in an empty location, then pass WORK/edit/settings.json
to the writer replay with ARCFORGE_CAPTURE_NAMING=1. Run 'check AFC WORK REPORT'
with its JSON result. Both steps use disposable portable settings.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def afc(binary, home, *args, succeeds=True):
    result = subprocess.run(
        [str(binary), *args], cwd=home.parent,
        env={**os.environ, "ARCFORGE_PORTABLE_HOME": str(home)},
        stdin=subprocess.DEVNULL, capture_output=True, timeout=90,
    )
    require((result.returncode == 0) == succeeds,
            f"Unexpected exit {result.returncode} for {args[0]}: {result.stderr[:250]!r}")
    return result.stdout


def transfer(binary, work, settings, source, target):
    home = work / source
    home.mkdir()
    (home / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    portable = work / f"{source}.json"
    afc(binary, home, "preset", "export", "Weekly", "--output", str(portable))
    restored = work / target
    afc(binary, restored, "preset", "import", str(portable))
    again = json.loads(afc(binary, restored, "preset", "export", "Weekly"))
    require(again["presets"][0]["preset"] == settings["presets"][0]["value"],
            "Export and import changed the preset")
    return restored


def fixture():
    path = Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "7z-writer-settings.json"
    settings = json.loads(path.read_bytes())
    settings["presets"][0]["value"]["destination"] = {"place": "beside"}
    return settings


def check(binary, work, report):
    settings = fixture()
    expected = settings["presets"][0]["value"]
    expected.update(version=2, name_pattern="Weekly-{name}-final", threads=3)
    actual = json.loads(report.read_bytes())["writer"]
    require(actual == expected, "The editor did not save exactly the pattern and thread change")
    settings["presets"][0]["value"] = actual
    restored = transfer(binary, work, settings, "edited", "restored")

    folder = work / "Field Notes"
    folder.mkdir()
    first, second = folder / "chapter.txt", folder / "image.txt"
    first.write_bytes(b"First chapter")
    second.write_bytes(b"Description")
    create = ["create", "--preset", "Weekly", "--preset-destination"]
    cases = [([first], "Weekly-chapter.txt-final.7z"),
             ([first, second], "Weekly-Field Notes-final.7z")]
    for sources, name in cases:
        args = [*create, *(str(s) for s in sources)]
        path = folder / name
        plan = json.loads(afc(binary, restored, *args, "--dry-run", "--json"))["data"]
        require(Path(plan["destination"]).resolve() == path and not path.exists(),
                f"Unexpected plan for {name}")
        afc(binary, restored, *args)
        afc(binary, restored, "test", str(path))
        prior = path.read_bytes()
        afc(binary, restored, *args, succeeds=False)
        require(path.read_bytes() == prior, f"The conflict changed {name}")
        print(f"Verified the plan, archive, and collision for {name}")
    require(sorted(p.name for p in folder.iterdir()) ==
            sorted([first.name, second.name, *(name for _, name in cases)]),
            "Unexpected output after a collision")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "check"))
    parser.add_argument("afc", type=Path)
    parser.add_argument("work", type=Path)
    parser.add_argument("report", type=Path, nargs="?")
    args = parser.parse_args()
    binary, work = args.afc.resolve(strict=True), args.work.resolve()
    if args.action == "prepare":
        work.mkdir()
        transfer(binary, work, fixture(), "seed", "edit")
        print("Exported and imported Weekly for the native editor")
    else:
        if not args.report:
            parser.error("check needs the report from the editor")
        check(binary, work, args.report)


if __name__ == "__main__":
    main()
