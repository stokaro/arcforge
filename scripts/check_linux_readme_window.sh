#!/usr/bin/env bash
set -euo pipefail
app=$1
output=$2
export HOME="$output/home" XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
export ARCFORGE_PORTABLE_HOME="$output/settings" XDG_SESSION_TYPE=x11 LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml"
chmod 700 "$XDG_RUNTIME_DIR"
cat > "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="theme" type="string" value="Greybird"/>
    <property name="button_layout" type="string" value="O|HMC"/>
  </property>
</channel>
XML
xfwm4 --compositor=off > "$output/xfwm4.log" 2>&1 &
wm=$!
"$app" "$output/workspace-demo.zip" > "$output/arcforge.log" 2>&1 &
pid=$!
trap 'kill "$pid" "$wm" 2>/dev/null || true' EXIT
window="$(timeout 20 xdotool search --sync --onlyvisible --name 'workspace-demo.zip.*ArcForge' | head -n 1)"
xdotool windowactivate --sync "$window" windowsize "$window" 1280 780 windowmove "$window" 140 95
sleep 1
text_location() {
  import -window root "$output/selection-check.png"
  tesseract "$output/selection-check.png" stdout --psm 11 tsv 2>/dev/null |
    awk -F '\t' -v label="$1" '$12 == label && $7 >= 370 && $7 <= 670 && $8 < 450 { print $7, $8 + int($10 / 2); exit }'
}
read -r x y < <(text_location Documents)
xdotool mousemove "$((x - 30))" "$y" click 1
sleep 1
read -r x y < <(text_location Guide.txt)
xdotool mousemove "$x" "$y" click 1 mousemove 1500 270
sleep 1
import -window "$window" -frame -screen "$output/01-text-preview.png"
tesseract "$output/01-text-preview.png" stdout 2>/dev/null > "$output/ocr.txt"
grep -Fq 'workspace guide' "$output/ocr.txt"
rm "$output/selection-check.png"
source /etc/os-release
jq -n --arg platform "$PRETTY_NAME" --arg wm "$(dpkg-query -W -f='${Version}' xfwm4)" \
  '{platform:$platform, window_manager:("XFCE xfwm4 " + $wm), theme:"Greybird", appearance:"Light",
    client_pixels:[1280,780], dpi:96, capture:"Composed X11 window with its frame", archive:"workspace-demo.zip", entry:"Documents/Guide.txt"}' > "$output/capture.json"
