#!/bin/bash
# Run only against generated files in a disposable Ubuntu 26.10 lab.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")" && pwd)
helper=$(realpath "${CARGO_TARGET_DIR:-target}/debug/examples/linux_archive_preview")
test -x "$helper"
out=${1:?Pass a new directory for the original screenshots and logs}
mkdir "$out"
out=$(realpath "$out")
work=$(mktemp -d /tmp/arcforge-sushi.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
mkdir home data config cache run home/{Documents,Downloads,Desktop,Music}
plugins=$work/data/sushi/plugins-1
mkdir -p "$plugins"
python3 -B "$here/test_preview.py" --fixtures "$work/fixtures"
cp "$work"/fixtures/Caf*.zip home/Documents/
cp "$work/fixtures/Two.zip" home/Documents/
dpkg-query -W gnome-sushi nautilus libgtk-4-1 libadwaita-1-0 gjs openbox xvfb > "$out/packages.txt"
dpkg --print-architecture >> "$out/packages.txt"
sha256sum "$helper" "$here/arcforge.js" | cut -d ' ' -f1 > "$out/inputs.txt"

session() {
    env -i PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 HOME="$work/home" \
        XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache" \
        XDG_RUNTIME_DIR="$work/run" XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=GNOME \
        GDK_BACKEND=x11 GSK_RENDERER=gl LIBGL_ALWAYS_SOFTWARE=true \
        timeout -k 3 110 xvfb-run -a -s '-screen 0 1280x900x24 -noreset -nolisten tcp -dpi 96' \
        dbus-run-session -- python3 -B "$here/probe.py" "$work" "$out" "$1" \
        > "$out/$1.log" 2>&1 || { tail -30 "$out/$1.log"; return 1; }
    grep '^PASS ' "$out/$1.log"
}

session stock
install -m 755 "$helper" "$plugins/linux_archive_preview"
install -m 644 "$here/arcforge.js" "$plugins/arcforge.js"
session study
session other-first
session zip-first
install -m 644 "$here/other.js" "$plugins/other.js"
session existing
rm "$plugins/other.js"
# Only this fault-injection session adds a delay ahead of the same reader.
mv "$plugins/linux_archive_preview" "$plugins/reader"
install -m 755 "$here/delay.py" "$plugins/linux_archive_preview"
session delay
rm "$plugins"/{linux_archive_preview,reader,arcforge.js}
session removed
for mode in study other-first zip-first existing delay removed; do
    cmp "$out/stock.mime" "$out/$mode.mime"
done
