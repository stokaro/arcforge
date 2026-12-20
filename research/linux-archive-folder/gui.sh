#!/bin/bash
# Show archives mounted by the probe in Files and Dolphin, and record which
# programs list folders and open files in the mounts. Run as an unprivileged
# user in the disposable lab of README.md, never in a profile with real files.
#
#   bash gui.sh FIXTURES NEW_OUTPUT_DIR
#
# Each session has its own home, D-Bus bus and Xvfb screen (1280 x 800,
# 96 dpi). The probe runs with ARCFORGE_PROBE_TRACE, so its log names the
# program behind every folder listing and file open. The LocalSearch home
# lives in /dev/shm, because LocalSearch needs file handles, which a
# container's overlay file system does not give. The other homes stay in
# /tmp: GLib hides every mount below /dev from the sidebar.
set -euo pipefail

if [ "${1:-}" = --inner ]; then
    mode=$2 work=$3 out=$4
    openbox >/dev/null 2>&1 &
    sleep 1
    mounted() {
        for _ in $(seq 500); do mountpoint -q "$1" && return 0; sleep 0.02; done
        return 1
    }
    mount_probe() { # archive mount-point log
        mkdir -p "$2"
        ARCFORGE_PROBE_TRACE=1 arcforge-mount-probe "$1" "$2" 2>>"$3" &
        mounted "$2"
    }
    shot() { sleep "$2"; import -window root "$out/$1.png"; }
    files_scene() { # name folder log
        echo "== $1" >>"$out/$3"
        nautilus --new-window "$2" >>"$out/files-app.log" 2>&1 &
        shot "$1" 12
        nautilus -q >/dev/null 2>&1 || true
        sleep 2
    }
    dolphin_scene() { # name folder log
        echo "== $1" >>"$out/$3"
        dolphin --new-window "$2" >>"$out/dolphin-app.log" 2>&1 &
        shot "$1" 12
        pkill -x dolphin || true
        sleep 2
    }
    case $mode in
    files)
        gsettings set org.gnome.nautilus.preferences default-folder-viewer list-view
        mount_probe "$HOME/Downloads/names.zip" "$HOME/Archives/names.zip" "$out/files-probe.log"
        mount_probe "$HOME/Downloads/tree.zip" "$HOME/Archives/tree.zip" "$out/files-tree-probe.log"
        files_scene 01-files-names "$HOME/Archives/names.zip" files-probe.log
        files_scene 02-files-duplicates "$HOME/Archives/names.zip/Docs" files-probe.log
        files_scene 03-files-pictures "$HOME/Archives/names.zip/Pictures" files-probe.log
        files_scene 04-files-tree "$HOME/Archives/tree.zip" files-tree-probe.log
        gio info -a 'filesystem::*,unix::is-mountpoint' "$HOME/Archives/names.zip" >"$out/files-gio-info.txt"
        gio mount -li >"$out/files-gio-mounts.txt" 2>&1 || true
        ;;
    dolphin)
        # Breeze icons through Qt's KDE theme, without Plasma's integration plugin.
        printf '[Icons]\nTheme=breeze\n' >"$XDG_CONFIG_HOME/kdeglobals"
        mount_probe "$HOME/Downloads/names.zip" "$HOME/Archives/names.zip" "$out/dolphin-probe.log"
        mount_probe "$HOME/Downloads/tree.zip" "$HOME/Archives/tree.zip" "$out/dolphin-tree-probe.log"
        dolphin_scene 05-dolphin-names "$HOME/Archives/names.zip" dolphin-probe.log
        dolphin_scene 06-dolphin-duplicates "$HOME/Archives/names.zip/Docs" dolphin-probe.log
        dolphin_scene 07-dolphin-pictures "$HOME/Archives/names.zip/Pictures" dolphin-probe.log
        dolphin_scene 08-dolphin-tree "$HOME/Archives/tree.zip" dolphin-tree-probe.log
        ;;
    localsearch)
        # LocalSearch 3.11 indexes the whole home folder by default.
        mount_probe "$HOME/Downloads/tree.zip" "$HOME/Documents/tree.zip" "$out/localsearch-probe.log"
        echo "hello local search" >"$HOME/Documents/note.txt"
        /usr/libexec/localsearch-3 >"$out/localsearch.log" 2>&1 &
        indexer=$!
        sleep 90
        localsearch status >"$out/localsearch-status.txt" 2>&1 || true
        kill "$indexer" || true
        ;;
    baloo)
        mount_probe "$HOME/Downloads/tree.zip" "$HOME/Documents/tree.zip" "$out/baloo-probe.log"
        mkdir -p "$XDG_CONFIG_HOME"
        printf '[Basic Settings]\nIndexing-Enabled=true\n' >"$XDG_CONFIG_HOME/baloofilerc"
        /usr/lib/x86_64-linux-gnu/libexec/kf6/baloo_file >"$out/baloo.log" 2>&1 &
        indexer=$!
        sleep 120
        balooctl6 status >"$out/baloo-status.txt" 2>&1 || true
        kill "$indexer" || true
        pkill -x baloo_file_extr || true
        ;;
    esac
    sleep 1
    for point in "$HOME"/Archives/* "$HOME"/Documents/*; do
        if mountpoint -q "$point"; then fusermount3 -u "$point"; fi
    done
    sleep 1
    exit 0
fi

fx=$(realpath "$1")
mkdir "$2"
out=$(realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
dpkg-query -W nautilus dolphin localsearch baloo6 fuse3 libgtk-4-1 libkf6kiocore6 openbox xvfb \
    >"$out/packages.txt" 2>&1 || true
for mode in files dolphin localsearch baloo; do
    base=/tmp
    if [ "$mode" = localsearch ]; then base=/dev/shm; fi
    work=$(mktemp -d "$base/folder-gui.XXXXXXXX")
    mkdir -p "$work"/home/{Downloads,Archives,Documents} "$work"/{config,data,cache}
    mkdir -m 700 "$work/run"
    cp "$fx/names.zip" "$fx/tree.zip" "$work/home/Downloads/"
    case $mode in
    files | localsearch) desktop=(XDG_CURRENT_DESKTOP=GNOME) ;;
    *) desktop=(XDG_CURRENT_DESKTOP=KDE KDE_SESSION_VERSION=6 KDE_FULL_SESSION=true) ;;
    esac
    env -i PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 \
        HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
        XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/run" XDG_SESSION_TYPE=x11 \
        "${desktop[@]}" GDK_BACKEND=x11 QT_QPA_PLATFORM=xcb LIBGL_ALWAYS_SOFTWARE=1 \
        timeout -k 5 300 xvfb-run -a -s '-screen 0 1280x800x24 -dpi 96 -nolisten tcp' \
        dbus-run-session -- bash "$here/gui.sh" --inner "$mode" "$work" "$out" \
        >"$out/$mode-session.log" 2>&1 || echo "$mode session failed, see $mode-session.log"
    for point in "$work"/home/Archives/* "$work"/home/Documents/*; do
        if mountpoint -q "$point"; then fusermount3 -uz "$point"; fi
    done
    rm -rf "$work"
done
for log in "$out"/*probe.log; do
    echo "== $(basename "$log")"
    awk '/^== /{scene=$2} /^trace/{print scene, $2, $(NF-1)}' "$log" | sort | uniq -c | sort -k2,2 -k1,1rn
done
