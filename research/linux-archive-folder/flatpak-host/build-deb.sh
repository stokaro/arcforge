#!/bin/bash
# Build the test companion package of the host service study (#902).
#
#   bash build-deb.sh AFC OUT.deb
#
# It holds the service, a private copy of afc, a D-Bus activation file and a
# systemd user unit. A product would replace the script with code in afc.
set -euo pipefail; umask 022
afc=$(realpath -- "$1") out=$(realpath -m -- "$2") here=$(dirname "$(realpath -- "$0")")
name=com.stokaro.ArcForgeFolders1
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
chmod 0755 "$root"
install -D -m 0755 "$here/service.py" "$root/usr/libexec/arcforge-folders/service"
install -D -m 0755 "$afc" "$root/usr/libexec/arcforge-folders/afc"
mkdir -p "$root/usr/share/dbus-1/services" "$root/usr/lib/systemd/user" "$root/DEBIAN"
cat >"$root/usr/share/dbus-1/services/$name.service" <<X
[D-BUS Service]
Name=$name
Exec=/usr/libexec/arcforge-folders/service
SystemdService=arcforge-folders.service
X
cat >"$root/usr/lib/systemd/user/arcforge-folders.service" <<X
[Unit]
Description=Archive folders for the ArcForge Flatpak
[Service]
Type=dbus
BusName=$name
ExecStart=/usr/libexec/arcforge-folders/service
X
cat >"$root/DEBIAN/control" <<X
Package: arcforge-folders-study
Version: 0.0.902
Architecture: $(dpkg --print-architecture)
Maintainer: ArcForge study <noreply@example.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: fuse3, python3-gi, libc6
Description: Test companion of the ArcForge Flatpak, not for users
X
dpkg-deb --root-owner-group --build "$root" "$out"
