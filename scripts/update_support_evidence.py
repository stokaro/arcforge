#!/usr/bin/env python3
"""Record support evidence from the conformance reports of a passing CI run.

The support records name evidence sets (crates/core/src/archive/support/
records.rs); crates/core/src/archive/support/evidence.json records, for each
set, the revision CI ran, the targets whose reports passed and the digest of
the set's inputs at that revision. The core tests fail when the inputs change
afterwards, so the evidence cannot go stale unnoticed.

Give it the reports one run wrote, one per target. Every report must come from
the same clean revision, pass every case, and agree on each set's digest; only
upload a report from a job whose whole gate passed. The run that records
evidence sets ARCFORGE_RECORDING_EVIDENCE, so a set that is stale or new does
not fail it (docs/conformance.md).

    python3 -I scripts/update_support_evidence.py --run URL report.json...
    python3 -I scripts/update_support_evidence.py --check report.json...

--check fails when evidence.json does not say what the reports say.
Sets the reports do not cover are kept as they are.
"""

import argparse
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
EVIDENCE = ROOT / "crates" / "core" / "src" / "archive" / "support" / "evidence.json"
REPORT_SCHEMA = "arcforge.conformance-report"
EVIDENCE_SCHEMA = "arcforge.support-evidence"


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
    if report.get("failed") != 0 or not report.get("passed"):
        problems.append(f"{report.get('failed')} cases failed")
    if not report.get("target"):
        problems.append("no release target")
    if problems:
        sys.exit(f"{path}: " + "; ".join(problems))
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("reports", nargs="+", help="conformance reports, one per target")
    parser.add_argument("--run", action="append", default=[], help="where the reports came from")
    parser.add_argument("--check", action="store_true", help="fail when evidence.json differs")
    arguments = parser.parse_args()

    reports = [load_report(path) for path in arguments.reports]
    revisions = {report["source"]["revision"] for report in reports}
    if len(revisions) != 1:
        sys.exit(f"the reports come from {len(revisions)} revisions: {sorted(revisions)}")
    revision = revisions.pop()
    targets = sorted({report["target"] for report in reports})
    if len(targets) != len(reports):
        sys.exit("two reports for one target")

    digests = {}
    for report in reports:
        for item in report.get("evidence", []):
            known = digests.setdefault(item["id"], item["inputs_sha256"])
            if known != item["inputs_sha256"]:
                sys.exit(f"{item['id']}: the targets disagree on its inputs")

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


if __name__ == "__main__":
    main()
