#!/bin/sh
# Builds the probe: an application with the FSKit module inside, signed ad
# hoc, and the check tool. Needs Xcode 26.4 or later (the module uses the
# FSKit API of macOS 26.4).
#
#   sh build.sh OUT            the application, not sandboxed (direct editions)
#   sh build.sh OUT sandbox    the application in the App Sandbox (store edition)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?output folder}
variant=${2:-direct}
target=arm64-apple-macos26.4
mkdir -p "$out"
out=$(cd "$out" && pwd)
app="$out/Archive Mount Probe.app"
appex="$app/Contents/Extensions/ArchiveFS.appex"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$appex/Contents/MacOS"

# The module. Xcode links an ExtensionKit extension the same way.
swiftc -target "$target" -O -parse-as-library -application-extension -module-name ArchiveFS \
  "$here"/Extension/*.swift -framework FSKit \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -o "$appex/Contents/MacOS/ArchiveFS"
cp "$here/Bundle/Extension-Info.plist" "$appex/Contents/Info.plist"

swiftc -target "$target" -O -module-name ArchiveMount "$here/App/main.swift" \
  -framework FSKit -framework AppKit -o "$app/Contents/MacOS/ArchiveMount"
cp "$here/Bundle/App-Info.plist" "$app/Contents/Info.plist"

# Ad hoc signatures: there is no team. The module's entitlement
# com.apple.developer.fskit.fsmodule is restricted; see the report.
codesign --force --sign - --timestamp=none --entitlements "$here/Bundle/Extension.entitlements" "$appex"
if [ "$variant" = sandbox ]; then
  codesign --force --sign - --timestamp=none --entitlements "$here/Bundle/App-Sandbox.entitlements" "$app"
else
  codesign --force --sign - --timestamp=none "$app"
fi

# The check tool reads archives with the module's readers, without FSKit.
swiftc -target "$target" -O -module-name ArchiveCheck \
  "$here/Extension/ArchiveIndex.swift" "$here/Extension/Gzip.swift" "$here/Extension/Content.swift" \
  "$here/Check/main.swift" -o "$out/archive-check"
echo "$app"
