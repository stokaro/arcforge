#!/bin/bash
# Hosted runners only: it makes sandbox containers.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "only on a hosted runner"; exit 1; }
out=$1; here=$(cd "$(dirname "$0")" && pwd); work=$HOME/arcforge-rules; mkdir -p "$out" "$work"
build() { # name, extra entitlement
  app="$work/$1.app"; mkdir -p "$app/Contents/MacOS"
  cp "$out/probe" "$app/Contents/MacOS/probe"
  cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.stokaro.arcforge.$1</string>
<key>CFBundleExecutable</key><string>probe</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleName</key><string>$1</string><key>LSMinimumSystemVersion</key><string>11.0</string><key>LSUIElement</key><true/>
<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key><string>Editor</string><key>LSItemContentTypes</key><array><string>public.data</string><string>public.folder</string></array></dict></array>
</dict></plist>
P
  cat > "$work/$1.entitlements" <<P
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>com.apple.security.app-sandbox</key><true/><key>com.apple.security.files.user-selected.read-write</key><true/>$2</dict></plist>
P
  codesign --force --sign - --options runtime --entitlements "$work/$1.entitlements" "$app"
}
ask() { # app, command, label, files...
  app=$1; command=$2; label=$3; shift 3
  container="$HOME/Library/Containers/com.stokaro.arcforge.$app/Data"
  rm -f "$container/result-$command.json"
  began=$(date '+%Y-%m-%d %H:%M:%S')
  if [ $# -gt 0 ]; then open -W -n --env "PROBE=$command" -a "$work/$app.app" "$@"; else open -W -n --env "PROBE=$command" -a "$work/$app.app"; fi
  cp "$container/result-$command.json" "$out/$label.json" || echo "no result for $label"
  sudo log show --style compact --start "$began" --predicate 'subsystem == "com.apple.sandbox.reporting" AND eventMessage CONTAINS "probe("' 2>/dev/null | grep -o 'Sandbox: .*' | sort | uniq -c > "$out/$label-denials.txt"
}
fixture() { mkdir -p "$1"; echo original > "$1/sample.zip"; echo other > "$1/other.txt"; printf '#!/bin/sh\necho old script\n' > "$1/old-script.sh"; chmod 755 "$1/old-script.sh"; xattr -w com.stokaro.kept yes "$1/sample.zip"; }
swiftc -O -o "$out/probe" "$here/probe.swift" || exit 1
build rules ''
build rulesexec '<key>com.apple.security.files.user-selected.executable</key><true/>'
spctl --status > "$out/gatekeeper.txt" 2>&1
fixture "$work/fileexec"; ask rulesexec file file-exec "$work/fileexec/sample.zip"; ls -la@ "$work/fileexec" > "$out/file-exec.txt"
fixture "$work/file"; ask rules file file-home "$work/file/sample.zip"; ls -la@ "$work/file" > "$out/file-home.txt"
for fs in APFS ExFAT; do
  hdiutil create -quiet -size 40m -fs "$fs" -volname "PROBE$fs" "$work/$fs.dmg" && hdiutil attach -quiet "$work/$fs.dmg"
  fixture "/Volumes/PROBE$fs/file"; ask rules file "file-$fs" "/Volumes/PROBE$fs/file/sample.zip"; ls -la@ "/Volumes/PROBE$fs/file" > "$out/file-$fs.txt"
done
for app in rules rulesexec; do
  fixture "$work/folder-$app"; ask $app folder "folder-$app" "$work/folder-$app"
  ( ls -laR@ "$work/folder-$app"
    for a in plain marked; do
      began=$(date '+%Y-%m-%d %H:%M:%S'); open "$work/folder-$app/new/$app-$a.app" & sleep 12
      test -e "/tmp/arcforge-ran-$app-$a" && echo "== $app-$a.app started" || echo "== $app-$a.app did not start"
      screencapture -x "$out/open-$app-$a.png"
      sudo log show --style compact --start "$began" --predicate 'process == "syspolicyd" OR process == "CoreServicesUIAgent"' 2>/dev/null | grep -i "hello" | cut -c1-300 | head -20
      pkill CoreServicesUIAgent
    done
    for f in script.sh program marked.sh marked-first.sh; do echo "== $f"; "$work/folder-$app/new/$f"; echo "exit $?"; spctl --assess -vv "$work/folder-$app/new/$f" 2>&1; done ) > "$out/folder-$app.txt" 2>&1
done
fixture "$work/kept"; mkdir -p "$work/kept/inner" "$work/gone" "$work/moved"; for f in same replaced renamed deleted; do echo "$f" > "$work/kept/$f.zip"; done; echo in > "$work/kept/inner/in.txt"; echo gone > "$work/gone/a.txt"; echo moved > "$work/moved/b.txt"
ask rules remember remember "$work/kept/same.zip" "$work/kept/replaced.zip" "$work/kept/renamed.zip" "$work/kept/deleted.zip" "$work/kept/inner" "$work/gone" "$work/moved"
echo "new file at the place" > "$work/kept/new"; mv "$work/kept/new" "$work/kept/replaced.zip"
mv "$work/kept/renamed.zip" "$work/kept/renamed-now.zip"; rm "$work/kept/deleted.zip"; rm -r "$work/gone"; mv "$work/moved" "$work/moved-now"
ask rules recall recall
ask rules recall recall-again
sw_vers > "$out/system.txt"
