#!/bin/bash
# Open ArcForge on one of two X11 monitors and move it to the other (#974).
#
# usage: two-monitors.sh ARCFORGE laptop|display PANEL_MONITOR OUT.png
#
# DISPLAY names an X server with two outputs, for example Xorg with the dummy
# driver. winit reads outputs, not the monitors of `xrandr --setmonitor`.
# Needs openbox, tint2, xdotool, xrandr and ImageMagick.
set -eu
app=$1 where=$2 panel=$3 out=$4
work=$(mktemp -d)
mkdir -m 700 "$work/run"
mkdir -p "$work/home" "$work/config/openbox" "$work/data" "$work/cache"
export HOME=$work/home XDG_CONFIG_HOME=$work/config XDG_DATA_HOME=$work/data
export XDG_CACHE_HOME=$work/cache XDG_RUNTIME_DIR=$work/run
export LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8

xrandr --newmode wide 173.00 1920 2048 2248 2576 1080 1083 1088 1120 -hsync +vsync 2>/dev/null || true
xrandr --addmode DUMMY1 wide
xrandr --output DUMMY0 --mode 1368x768 --pos 0x0 --primary \
    --output DUMMY1 --mode wide --pos 1368x0
number=1
[ "$where" = laptop ] || number=2
sed "s,<primaryMonitor>[^<]*<,<primaryMonitor>$number<," /etc/xdg/openbox/rc.xml \
    >"$XDG_CONFIG_HOME/openbox/rc.xml"
openbox & wm=$!
sleep 1
printf '%s\n' "panel_monitor = $panel" 'panel_position = bottom center horizontal' \
    'panel_size = 100% 40' 'panel_items = T' 'strut_policy = follow_size' >"$work/tint2rc"
tint2 -c "$work/tint2rc" & bar=$!
sleep 2
"$app" & arcforge=$!
trap 'kill "$arcforge" "$bar" "$wm" 2>/dev/null' EXIT
sleep 10
id=$(xdotool search --onlyvisible --pid "$arcforge" | tail -1)
xdotool getwindowgeometry "$id"
import -window root "$out"
if [ "$where" = laptop ]; then
    xdotool windowmove "$id" 1500 60
else
    xdotool windowmove "$id" 100 60
fi
sleep 4
xdotool getwindowgeometry "$id"
