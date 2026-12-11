#!/usr/bin/env python3
"""Record support evidence from the conformance reports of a passing CI run.

The support records name evidence sets (crates/core/src/archive/support/
records.rs); crates/core/src/archive/support/evidence.json records, for each
set, the revision CI ran, the targets whose reports passed and the digest of
the set's inputs at that revision. The core tests fail when the inputs change
afterwards, so the evidence cannot go stale unnoticed.

Give it the CI run that recorded evidence, or the reports one run wrote, one
for each target in release/targets.json. Every report must come from the same
clean revision and manifest and pass every case, and every case a set names
must be in it, with an independent reader that passed for a write. The
reports must agree on each set's digest. The run that records evidence sets
ARCFORGE_RECORDING_EVIDENCE, so a set that is stale or new does not fail it.
docs/conformance.md has the whole procedure.

    python3 -I scripts/update_support_evidence.py --from-run RUN_ID
    python3 -I scripts/update_support_evidence.py --run URL report.json...
    python3 -I scripts/update_support_evidence.py --check report.json...

--from-run downloads the conformance-<target> artifacts of a run that
succeeded with `gh run download` and records the run's address. --check fails
when evidence.json does not say what the reports say. Sets the reports do not
cover are kept as they are.
"""

import argparse
import json
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
EVIDENCE = ROOT / "crates" / "core" / "src" / "archive" / "support" / "evidence.json"
REPORT_SCHEMA = "arcforge.conformance-report"
EVIDENCE_SCHEMA = "arcforge.support-evidence"
RELEASE_TARGETS = [
    item["target"]
    for item in json.loads((ROOT / "release" / "targets.json").read_text(encoding="utf-8"))["targets"]
]


def load_report(path):
    report = json.loads(pathlib.Path(path).read_text(encoding="utf-8"))
    problems = []
    if report.get("schema") != REPORT_SCHEMA or report.get("version") != 1:
        problems.append("not a version 1 conformance report")
    revision = (report.get("source") or {}).get("revision") or ""
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        problems.append(f"no full revision ({revision!r})")
    if (report.get("source") or {}).get("dirty") is not False:
        problems.append("the checkout was not clean")
    cases = {case["id"]: case for case in report.get("cases", [])}
    not_passed = sorted(name for name, case in cases.items() if case.get("outcome") != "passed")
    if not_passed:
        problems.append(f"not passed: {', '.join(not_passed)}")
    if report.get("failed") != 0 or not cases or report.get("passed") != len(cases):
        problems.append(
            f"{report.get('passed')} cases passed and {report.get('failed')} failed, for {len(cases)} cases"
        )
    if report.get("target") not in RELEASE_TARGETS:
        problems.append(f"no release target ({report.get('target')!r})")
    problems.extend(set_problems(report, cases))
    if problems:
        sys.exit(f"{path}: " + "; ".join(problems))
    return report


def set_problems(report, cases):
    """Why an evidence set's own cases do not show what the set claims."""
    if not report.get("evidence"):
        yield "no evidence sets"
    for item in report.get("evidence") or []:
        if "cases" not in item:
            yield f"evidence {item['id']} does not list its cases"
        for name in item.get("cases", []):
            case = cases.get(name)
            if case is None:
                yield f"evidence {item['id']} names {name}, which did not run"
            elif case["operation"] in ("create", "rewrite"):
                reader = case.get("independent_reader") or {}
                if reader.get("outcome") != "passed":
                    yield f"evidence {item['id']} names {name}, which no independent reader read"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("reports", nargs="*", help="conformance reports, one per target")
    parser.add_argument("--from-run", metavar="RUN_ID", help="download the reports of this run")
    parser.add_argument("--repo", help="OWNER/NAME of the run's repository (default: gh's)")
    parser.add_argument("--run", action="append", default=[], help="where the reports came from")
    parser.add_argument("--check", action="store_true", help="fail when evidence.json differs")
    arguments = parser.parse_args()
    if bool(arguments.from_run) == bool(arguments.reports):
        parser.error("give either --from-run or report files")

    with tempfile.TemporaryDirectory(prefix="arcforge-evidence-") as scratch:
        paths = arguments.reports
        if arguments.from_run:
            paths, url = download(arguments.from_run, arguments.repo, pathlib.Path(scratch))
            arguments.run.append(url)
        reports = [load_report(path) for path in paths]
    record(reports, arguments)


def gh(*arguments, repo=None):
    command = ["gh", *arguments] + (["--repo", repo] if repo else [])
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def download(run, repo, scratch):
    """The run's conformance reports and its address."""
    if not run.isdigit():
        sys.exit(f"{run}: a run ID is a number")
    fields = json.loads(gh("run", "view", run, "--json", "conclusion,url", repo=repo))
    if fields["conclusion"] != "success":
        sys.exit(
            f"run {run} did not end in success ({fields['conclusion'] or 'still running'}): "
            "evidence comes only from a run that passed"
        )
    subprocess.run(
        ["gh", "run", "download", run, "--pattern", "conformance-*", "--dir", str(scratch)]
        + (["--repo", repo] if repo else []),
        check=True,
    )
    paths = sorted(scratch.glob("conformance-*/*.json"))
    if not paths:
        sys.exit(f"run {run} has no conformance-<target> artifacts")
    return paths, fields["url"]


def record(reports, arguments):
    revisions = {report["source"]["revision"] for report in reports}
    if len(revisions) != 1:
        sys.exit(f"the reports come from {len(revisions)} revisions: {sorted(revisions)}")
    revision = revisions.pop()
    if len({report["manifest_sha256"] for report in reports}) != 1:
        sys.exit("the reports ran different conformance manifests")
    targets = sorted({report["target"] for report in reports})
    if len(targets) != len(reports):
        sys.exit("two reports for one target")
    missing = sorted(set(RELEASE_TARGETS) - set(targets))
    if missing:
        sys.exit(f"no report for {', '.join(missing)}: evidence covers every release target")
    translated = {
        report["target"]: report["translation"] for report in reports if report.get("translation")
    }

    digests = {}
    for report in reports:
        for item in report.get("evidence", []):
            known = digests.setdefault(item["id"], item["inputs_sha256"])
            if known != item["inputs_sha256"]:
                sys.exit(f"{item['id']}: the targets disagree on its inputs")
    for identifier in digests:
        for report in reports:
            if identifier not in {item["id"] for item in report["evidence"]}:
                sys.exit(f"{identifier}: the {report['target']} report does not have this set")

    text = EVIDENCE.read_text(encoding="utf-8")
    recorded = json.loads(text)
    if recorded.get("schema") != EVIDENCE_SCHEMA or recorded.get("version") != 1:
        sys.exit(f"{EVIDENCE.relative_to(ROOT)}: unknown schema")
    sets = {item["id"]: item for item in recorded["sets"]}
    for identifier, digest in sorted(digests.items()):
        entry = {
            "id": identifier,
            "revision": revision,
            "inputs_sha256": digest,
            "targets": targets,
        }
        if translated:
            entry["translated"] = dict(sorted(translated.items()))
        if arguments.run:
            entry["runs"] = arguments.run
        sets[identifier] = entry
    recorded["sets"] = [sets[identifier] for identifier in sorted(sets)]
    updated = json.dumps(recorded, indent=2, ensure_ascii=False) + "\n"
    if arguments.check:
        if updated != text:
            sys.exit(f"{EVIDENCE.relative_to(ROOT)} does not match the reports")
        return
    EVIDENCE.write_text(updated, encoding="utf-8")
    print(f"recorded {len(digests)} evidence sets at {revision[:12]} on {', '.join(targets)}")
    print(
        "Now regenerate docs/formats.md and support/stale-evidence.json:\n"
        "    ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core --lib format_support_page"
    )


if __name__ == "__main__":
    main()
