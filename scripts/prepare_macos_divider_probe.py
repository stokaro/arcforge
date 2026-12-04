"""Seed isolated portable settings for the macOS divider replay."""

import json
import os
from pathlib import Path
import sys


out = Path(sys.argv[1])
places = []
for number in range(1, 33):
    label = f"Saved folder {number:02}"
    folder = out / "locations" / label
    folder.mkdir(parents=True)
    places.append({"label": label, "path": {
        "encoding": "unix-bytes-hex", "value": os.fsencode(folder).hex(),
    }})

for variant in sys.argv[2:]:
    settings = out / variant / "settings"
    settings.mkdir(parents=True)
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "pane_sizes": {"favorites": 230, "inspector": 360},
        "favorite_places": places,
    }) + "\n")
