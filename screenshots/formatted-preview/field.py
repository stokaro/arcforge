"""Create Survey.zip with a small schedule for the Rendered and Text views."""

import argparse
from pathlib import Path
import zipfile


SCHEDULE = """<!doctype html>
<html lang="en">
<head>
  <title>Field notes</title>
  <style>body { color: purple }</style>
</head>
<body>
  <h1>Survey schedule</h1>
  <p>Teams leave at <strong>06:30</strong> and return before dark. See the <a href="map.html">map</a>.</p>
  <ul>
    <li>Monday: north ridge</li>
    <li>Wednesday: river mouth</li>
    <li>Friday: reports</li>
  </ul>
  <img src="ridge.png" alt="Track of the north ridge route">
  <table>
    <tr><th>Day</th><th>Team</th></tr>
    <tr><td>Mon</td><td>A</td></tr>
    <tr><td>Wed</td><td>B</td></tr>
  </table>
</body>
</html>
"""


def write_schedule(target: Path) -> None:
    with zipfile.ZipFile(target, "x") as archive:
        entry = zipfile.ZipInfo("Schedule.html", (2026, 12, 20, 15, 0, 0))
        entry.create_system = 3
        archive.writestr(entry, SCHEDULE.encode("utf-8"), zipfile.ZIP_DEFLATED)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="a new ZIP file")
    write_schedule(parser.parse_args().archive)
