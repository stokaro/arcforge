#!/usr/bin/env bash
set -euo pipefail

openbox > "$4/openbox.log" 2>&1 &
manager=$!
trap 'kill "$manager" 2>/dev/null || true' EXIT
timeout 15 bash -c 'until xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; do sleep .15; done'
/usr/bin/python3 -B scripts/probe_archive_drop_x11.py "$@"
