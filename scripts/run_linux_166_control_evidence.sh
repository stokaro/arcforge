#!/usr/bin/env bash
set -euo pipefail

export LIBGL_ALWAYS_SOFTWARE=1 OMP_THREAD_LIMIT=1
export XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=OPENBOX LC_ALL=C.UTF-8
openbox &
wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
timeout 20 sh -c 'until xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; do sleep .15; done'
python3 -B scripts/check_linux_controls_evidence.py "$1" "$2"
