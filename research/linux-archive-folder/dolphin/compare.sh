#!/bin/bash
# Compare Dolphin's own archive folders with Open as Folder with ArcForge.
# Run as an unprivileged user in the disposable lab of README.md, never in a
# profile with real files. arcforge, afc and arcforge-alert-gtk must be on
# PATH from an optimized build, and its desktop entries installed.
#
#   bash compare.sh NEW_OUTPUT_DIR
#
# Each run has its own home, D-Bus bus and Xvfb screen (1280 x 800, 96 dpi).
# The archives and the homes stay in a new folder below TMPDIR. They go away
# with the lab.
set -eu
here=$(cd "$(dirname "$0")" && pwd)

if [ "${1:-}" = --inner ]; then
    openbox >/dev/null 2>&1 &
    sleep 1
    kbuildsycoca6 >/dev/null 2>&1
    exec python3 -I "$here/compare.py" "$2" "$3"
fi

out=$(realpath -m "$1")
mkdir "$out"
work=$(mktemp -d)
echo "Working in $work"

mkdir -p "$work/src/Docs" "$work/fixtures"
cd "$work/src"
# Long enough that every archiver compresses it.
yes 'The first note.' | head -n 200 >Notes.txt
echo Plan >Docs/Plan.txt
head -c 3000000 /dev/urandom >Docs/data.bin
(cd Docs && zip -q ../Inner.zip Plan.txt)
zip -qr "$work/fixtures/Project.zip" .
7z a -bd -y "$work/fixtures/Project.7z" . >/dev/null
7z a -bd -y -tzip -mm=LZMA "$work/fixtures/Lzma.zip" . >/dev/null
7z a -bd -y -tzip -mem=AES256 -pexample "$work/fixtures/Locked.zip" Notes.txt >/dev/null
afc create "$work/fixtures/Project.rar" Notes.txt Docs Inner.zip >/dev/null
# About 1.2 GB that hardly compresses, with a small file in front.
python3 -I - <<'LARGE' | zstd -q -1 -o "$work/fixtures/Large.tar.zst"
import os
import sys
import tarfile

with tarfile.open(fileobj=sys.stdout.buffer, mode="w|") as archive, open("/dev/urandom", "rb") as data:
    archive.add("Notes.txt")
    for part in (1, 2, 3):
        member = tarfile.TarInfo(f"part{part}.bin")
        member.size = 380 << 20
        archive.addfile(member, data)
LARGE

for browse in false true; do
    session=$work/$browse
    mkdir -p "$session"/home/{Archives,Out} "$session"/{config,data,cache}
    mkdir -m 700 "$session/run"
    cp "$work"/fixtures/* "$session/home/Archives/"
    export HOME=$session/home XDG_CONFIG_HOME=$session/config XDG_DATA_HOME=$session/data
    export XDG_CACHE_HOME=$session/cache XDG_RUNTIME_DIR=$session/run
    export XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=KDE KDE_SESSION_VERSION=6 KDE_FULL_SESSION=true
    export QT_QPA_PLATFORM=xcb GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 LC_ALL=C.UTF-8
    printf '[Icons]\nTheme=breeze\n[KDE]\nSingleClick=false\n' >"$XDG_CONFIG_HOME/kdeglobals"
    printf '[General]\nBrowseThroughArchives=%s\nShowFullPathInTitlebar=true\nRememberOpenedTabs=false\n' \
        "$browse" >"$XDG_CONFIG_HOME/dolphinrc"
    {
        printf '[Default Applications]\ntext/plain=org.xfce.mousepad.desktop\n'
        for type in zip x-7z-compressed vnd.rar x-zstd-compressed-tar; do
            echo "application/$type=org.stokaro.arcforge.desktop"
        done
    } >"$XDG_CONFIG_HOME/mimeapps.list"
    xvfb-run -a -s '-screen 0 1280x800x24 -dpi 96 -nolisten tcp' \
        dbus-run-session -- bash "$here/compare.sh" --inner "$browse" "$out"
done
