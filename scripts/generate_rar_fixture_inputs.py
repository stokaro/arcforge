"""Write the inputs of tests/fixtures/rar-field-notes.hex.

The fixture was made with the official RAR 6.24 for macOS arm64
(rarmacos-arm-624.tar.gz, SHA-256
dabe335834fb5f0fc236f03ba0d12c19fad7243cc56b980db61201ff94d84795):

    python3 scripts/generate_rar_fixture_inputs.py in
    cd in
    find "Field Notes" -exec touch -t 202611291200 {} +
    TZ=UTC rar a -ma5 -m3 -s -rr3% -zcomment.txt -tl -idq \
        "Field Notes.rar" "Field Notes"

RAR does not rebuild the archive byte for byte, so the committed file is
the one this produced (SHA-256
85fadb8bee14db75fa7fd3b779e25640a9aad544482dc3f095be25e49837c77a). Its
files' CRC32s, from UnRAR 6.24: readings.csv E9E84636, 2026-11-28.txt
63F48B36, 2026-11-29.txt 45562E83, README.txt 9F77FA25.
"""
import os
import sys

root = sys.argv[1]
files = {
    "Field Notes/README.txt": (
        "Field Notes\n"
        "===========\n\n"
        "A small sample archive for ArcForge's RAR scenes. It was made by\n"
        "the official RAR archiver as a solid RAR 5 archive with a recovery\n"
        "record and an archive comment, so every file after the first one\n"
        "depends on the files before it.\n\n"
        "Journal holds two daily entries, and Data holds a table of\n"
        "readings that repeats the same columns on every line.\n"
    ),
    "Field Notes/Journal/2026-11-28.txt": (
        "Saturday, 28 November 2026\n\n"
        "Clear morning. Walked the north trail to the weather station and\n"
        "copied the readings. The wind turned west after noon.\n"
    ),
    "Field Notes/Journal/2026-11-29.txt": (
        "Sunday, 29 November 2026\n\n"
        "Light rain until ten. Replaced the rain gauge funnel and checked\n"
        "the station clock against the radio signal. Readings resumed.\n"
    ),
}
rows = ["time,temperature_c,pressure_hpa,wind_kmh"]
x = 0x2468ACE
for hour in range(48):
    x = (x * 1103515245 + 12345) & 0xFFFFFFFF
    temperature = 4 + (x >> 16) % 90 / 10
    pressure = 1000 + (x >> 8) % 300 / 10
    wind = (x >> 4) % 400 / 10
    rows.append(f"2026-11-{28 + hour // 24:02d}T{hour % 24:02d}:00,{temperature:.1f},{pressure:.1f},{wind:.1f}")
files["Field Notes/Data/readings.csv"] = "\n".join(rows) + "\n"
for name, text in files.items():
    path = os.path.join(root, name)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", newline="\n") as f:
        f.write(text)
with open(os.path.join(root, "comment.txt"), "w", newline="\n") as f:
    f.write("Field Notes: a sample made by RAR for ArcForge's screenshots.\n")
