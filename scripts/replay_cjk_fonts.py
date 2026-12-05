"""Measure the ArcForge client on a disposable native desktop."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import zipfile


THEMES = ("light", "dark")
WIDTHS = ("wide", "compact")
NAME = "Guide 02 日本語.txt"


def capture(binary, archive, output):
    before = hashlib.sha256(archive.read_bytes()).hexdigest()
    output.mkdir()
    with zipfile.ZipFile(archive) as source:
        assert NAME in source.namelist()
        assert source.testzip() is None

    for size in WIDTHS:
        preferences = output / f"portable-{size}"
        preferences.mkdir()
        env = dict(os.environ, ARCFORGE_PORTABLE_HOME=str(preferences))
        env.pop("ARCFORGE_CJK_COMPACT", None)
        if size == "compact":
            env["ARCFORGE_CJK_COMPACT"] = "1"
        with (output / f"{size}.log").open("wb") as log:
            subprocess.run(
                [str(binary), "--capture-type", str(output / size), "--", str(archive)],
                env=env, stdout=log, stderr=subprocess.STDOUT, timeout=100, check=True,
            )
    after = hashlib.sha256(archive.read_bytes()).hexdigest()
    assert before == after
    (output / "source.json").write_text(json.dumps({"sha256": after}, indent=2), encoding="utf-8")


def compare(baseline, fixed, minimum_names):
    originals = [json.loads((root / "source.json").read_text()) for root in (baseline, fixed)]
    assert originals[0] == originals[1]
    normal_width = {}
    report = {}
    for size in WIDTHS:
        for theme in THEMES:
            path = Path(size) / f"arcforge-{theme}.json"
            old, new = (
                json.loads((root / path).read_text(encoding="utf-8"))
                for root in (baseline, fixed)
            )
            previous, current = (record["glyph_coverage"] for record in (old, new))
            assert old["label"] == new["label"] == NAME, (path, old["label"], new["label"])
            assert old["font"] == new["font"], (path, old["font"], new["font"])
            assert previous["ascii_width_points"] == current["ascii_width_points"], (path, previous, current)
            assert not previous["regular"] and not previous["semibold"], (path, previous)
            assert current["regular"] and current["semibold"] and current["discovered_faces"], (path, current)

            width = round(new["pixel_dimensions"][0] / new["scale"])
            if size == "wide":
                normal_width[theme] = width
            else:
                assert width < normal_width[theme], (path, width, normal_width)
            visible = [shape for shape in new["painted_names"] if shape["fully_visible"]]
            assert len(visible) >= minimum_names, (path, new["painted_names"])
            report[f"{size}/{theme}"] = {
                "width_points": width,
                "fallback_faces": list(dict.fromkeys(current["discovered_faces"])),
                "fully_visible_names": len(visible),
                "ascii_width_points": current["ascii_width_points"],
            }
    (fixed / "comparison.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))


def verify_missing(fixed, missing):
    assert (fixed / "source.json").read_bytes() == (missing / "source.json").read_bytes()
    report = {}
    for size in WIDTHS:
        for theme in THEMES:
            path = Path(size) / f"arcforge-{theme}.json"
            with_font, without_font = (
                json.loads((root / path).read_text(encoding="utf-8"))
                for root in (fixed, missing)
            )
            previous, current = (r["glyph_coverage"] for r in (with_font, without_font))
            assert with_font["label"] == without_font["label"] == NAME, path
            assert previous["regular"] and previous["semibold"], (path, previous)
            assert not current["regular"] and not current["semibold"], (path, current)
            assert previous["ascii_width_points"] == current["ascii_width_points"], (path, previous, current)
            assert len([shape for shape in without_font["painted_names"] if shape["fully_visible"]]) == 3, (
                path, without_font["painted_names"]
            )
            report[f"{size}/{theme}"] = current
    (missing / "without-fallback.json").write_text(json.dumps(report, indent=2), encoding="utf-8")


parser = argparse.ArgumentParser(description=__doc__)
modes = parser.add_subparsers(dest="mode", required=True)
run = modes.add_parser("capture")
for name in ("binary", "archive", "output"):
    run.add_argument(name, type=Path)
verify = modes.add_parser("compare")
verify.add_argument("baseline", type=Path)
verify.add_argument("fixed", type=Path)
verify.add_argument("--minimum-names", type=int, default=3)
negative = modes.add_parser("verify-missing")
negative.add_argument("fixed", type=Path)
negative.add_argument("missing", type=Path)
args = parser.parse_args()
if args.mode == "capture":
    capture(args.binary.resolve(), args.archive.resolve(), args.output.resolve())
elif args.mode == "compare":
    compare(args.baseline, args.fixed, args.minimum_names)
else:
    verify_missing(args.fixed, args.missing)
