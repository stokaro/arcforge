#!/usr/bin/env bash
set -euo pipefail
openbox >"$2/openbox.log" 2>&1 &
sleep 1
python3 -IBu scripts/check_solid_thumbnails.py target/release/afc "$1" "$2"
