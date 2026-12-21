#!/usr/bin/env bash
# Private fixture on an isolated Actions runner. Install in this user's disposable test directory.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_ENVIRONMENT" = github-hosted
test "$(id -u)" != 0
test "${DISPLAY:0:1}" = :
app=com.stokaro.ArcForge
arch=$(flatpak --default-arch)
screens="$RUNNER_TEMP/FlatpakTrial"
mkdir -p "$screens"
openbox >"$screens/openbox.log" 2>&1 &
wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
flatpak --version
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --noninteractive -y --no-related flathub org.gnome.Platform//50 org.freedesktop.Platform.GL.default//25.08
flatpak info --user org.gnome.Platform//50
trial=$(mktemp -d)
mkdir -p "$trial/app/files/bin"
for exe in afc arcforge arcforge-alert-gtk; do
    strip "target/debug/$exe" -o "$trial/app/files/bin/$exe"
done
cd "$trial"
printf '[Application]\nname=%s\nruntime=org.gnome.Platform/%s/50\n' "$app" "$arch" > app/metadata
# Only a disposable Xvfb screen, no host files, devices or bus names.
flatpak build-finish --command=arcforge --socket=x11 app
flatpak build-export repo app
flatpak build-bundle repo "$app.flatpak" "$app"
flatpak install --user --noninteractive --bundle "$app.flatpak"
flatpak info --user --show-permissions "$app" |tee "$screens/permissions.txt"
if grep -E '^(devices|filesystems|shared)=.+|org.freedesktop.Flatpak=|system-bus|session-bus' "$screens/permissions.txt"; then exit 1;fi
afc() { flatpak run --user --command=afc "$app" "$@"; }
afc --version
flatpak run --user --command=sh "$app" -ec 'test -f /.flatpak-info; test "$FLATPAK_ID" = com.stokaro.ArcForge; test ! -e /dev/fuse; echo "package and device check passed"'
data="$HOME/.var/app/$app/data"
test -d "$data"
src="$data/Field Notes.zip"
python3 - "$src" <<'PY'
import sys
import zipfile
with zipfile.ZipFile(sys.argv[1],"x") as archive:
    for name in ("Budget.csv","Notes.txt","Schedule.txt","Research/Guide.md"):
        archive.writestr(zipfile.ZipInfo(name, (2026, 8, 24, 10, 30, 0)), f"Field Notes — {name}\n")
PY
cp "$src" original.zip
afc list --json "$src" > listing.json
grep -q 'Notes.txt' listing.json
afc rename "$src" --folder Research --name Guides -o "$data/changed.zip"
afc extract "$data/changed.zip" -o "$data/extracted"
cmp "$src" original.zip
python3 - "$data" <<'PY'
from pathlib import Path
import sys
import zipfile
d=Path(sys.argv[1])
with zipfile.ZipFile('original.zip') as archive:
    result={name.replace('Research/', 'Guides/'): archive.read(name) for name in archive.namelist()}
out=d/'extracted'
assert len(result)==4
assert result=={p.relative_to(out).as_posix():p.read_bytes() for p in out.rglob('*') if p.is_file()}
print('CLI listed, renamed and extracted all four members byte for byte')
PY
for marker in id file; do
    code=0
    if [[ $marker == id ]]; then
        afc mount --json "$src" >stdout 2>stderr || code=$?
    else
        flatpak run --user --command=env "$app" -u FLATPAK_ID /app/bin/afc mount --json --list >stdout 2>stderr || code=$?
    fi
    cat stderr
    test "$code" = 4 && test ! -s stdout || exit 1
    grep -q 'unavailable in Flatpak' stderr
    grep -q 'AppImage, DEB, or RPM' stderr
done
flatpak run --user --env=WINIT_UNIX_BACKEND=x11 --env=LIBGL_ALWAYS_SOFTWARE=1 "$app" -- "$src" > "$screens/gui.log" 2>&1 &
window=$!
for _ in {1..120}; do
    xid=$(xdotool search --onlyvisible --name 'Field Notes.zip' 2>/dev/null|head -1 || true)
    if [[ -n $xid ]]; then break; fi
    if ! kill -0 "$window" 2>/dev/null;then cat "$screens/gui.log";exit 1;fi
    sleep .25
done
capture() { import -display "$DISPLAY" -window root "$screens/$1.png"; }
capture 01-loaded
if [[ -z $xid ]];then cat "$screens/gui.log";exit 1;fi
xdotool windowactivate --sync "$xid"
sleep 1
capture 02-archive
xdotool key alt+f
sleep 1
capture 03-file-menu
xdotool key Escape
sleep .5
xdotool key alt+F4
wait "$window"
cmp "$src" original.zip
tesseract "$screens/02-archive.png" stdout --psm 11 | tee "$screens/02-archive.txt"
# Adaptive Otsu also reads the disabled menu text on the original light background.
tesseract "$screens/03-file-menu.png" stdout --psm 11 -c thresholding_method=1 | tee "$screens/03-file-menu.txt"
grep -Eiq 'Notes[.]txt|Budget[.]csv|Schedule[.]txt' "$screens/02-archive.txt"
grep -Fq 'Open as Folder (no mount access in Flatpak)' "$screens/03-file-menu.txt"
echo 'Verified the archive and the disabled command in a confined test build.'
