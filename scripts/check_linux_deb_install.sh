#!/usr/bin/env bash
# Run inside a disposable native Debian-family system as root.
set -euo pipefail

if [[ $# != 1 || $EUID != 0 ]]; then
    echo "Usage on a disposable native machine: sudo bash $0 ARC_FORGE.deb" >&2
    exit 2
fi

package=$(realpath -- "$1")
digest=$(sha256sum -- "$package")
cmp <(printf '%s  %s\n' "${digest%% *}" "$(basename "$package")") "$package.sha256"
architecture=$(dpkg --print-architecture)
version=$(dpkg-deb --field "$package" Version)
if [[ $(dpkg-deb --field "$package" Package) != arcforge ||
      $(dpkg-deb --field "$package" Architecture) != "$architecture" || $version != *-1 ]]; then
    echo "Expected a native ArcForge development DEB with distribution revision 1" >&2
    exit 2
fi
dpkg-deb --field "$package" Depends | tr ',' '\n' | grep -Ex '[[:space:]]*fuse3[[:space:]]*'
if dpkg-query -W arcforge >/dev/null 2>&1; then
    echo "Use a clean machine without an existing ArcForge package" >&2
    exit 2
fi
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
chmod 0755 "$scratch"
install -d -o nobody -g nogroup -m 0700 "$scratch/user"

as_user() {
    runuser -u nobody -- env -i HOME="$scratch/user" XDG_CONFIG_HOME="$scratch/user/config" \
        XDG_DATA_HOME="$scratch/user/data" PATH=/usr/bin:/bin LANG=C.UTF-8 "$@"
}

as_user bash -es <<'SETUP'
    mkdir -p "$XDG_CONFIG_HOME/ArcForge" "$XDG_DATA_HOME/applications"
    printf '{"appearance":"dark"}\n' > "$XDG_CONFIG_HOME/ArcForge/settings.json"
    printf "[Default Applications]\napplication/zip=probe-archive.desktop\n" > "$XDG_CONFIG_HOME/mimeapps.list"
    printf "[Desktop Entry]\nType=Application\nName=Probe Archive Viewer\nExec=/usr/bin/true %%f\nMimeType=application/zip;\n" \
        > "$XDG_DATA_HOME/applications/probe-archive.desktop"
SETUP
user_tree() {
    find "$scratch/user/config" "$scratch/user/data" -type f -print0 |
        sort -z | xargs -0 sha256sum
}
original=$(user_tree)

check_file_association() {
    as_user gio mime application/zip | sed -n '1p' | grep -E 'probe-archive\.desktop$'
}

# Give dpkg a lower-version package with an extra owned file to retire on
# upgrade. This uses the tested binaries for both steps.
predecessor="${version%-1}-0"
retired_icon=/usr/share/icons/hicolor/scalable/apps/org.stokaro.arcforge-retired.svg
dpkg --compare-versions "$predecessor" lt "$version"
dpkg-deb --raw-extract "$package" "$scratch/old"
sed -i "s/^Version: .*/Version: $predecessor/" "$scratch/old/DEBIAN/control"
cp "$scratch/old/usr/share/icons/hicolor/scalable/apps/org.stokaro.arcforge.svg" \
    "$scratch/old$retired_icon"
test -s "$scratch/old/usr/share/doc/arcforge/BUILD-INFO.json"
# Earlier builds named the command-line program arcforge-cli.
mv "$scratch/old/usr/bin/afc" "$scratch/old/usr/bin/arcforge-cli"
dpkg-deb --root-owner-group --build "$scratch/old" "$scratch/arcforge-predecessor.deb"

# A program named afc that no package owns stays, and the install stops.
printf '#!/bin/sh\necho another afc\n' > /usr/bin/afc
chmod 0755 /usr/bin/afc
foreign=$(sha256sum /usr/bin/afc)
if apt-get install -y --no-install-recommends "$package"; then
    echo "The package replaced an afc that no package owns" >&2
    exit 1
fi
test "$foreign" = "$(sha256sum /usr/bin/afc)"
rm /usr/bin/afc
dpkg --purge arcforge || true

apt-get install -y --no-install-recommends "$scratch/arcforge-predecessor.deb"
test "$(dpkg-query -W -f='${Status} ${Version}' arcforge)" = "install ok installed $predecessor"
test -s "$retired_icon"
test "$original" = "$(user_tree)"
check_file_association
as_user bash -es <<'ORIGINAL_ARCHIVE'
    cd "$HOME"
    printf "Keep this archive through install and removal\n" > existing.txt
    /usr/bin/arcforge-cli create existing.zip existing.txt
ORIGINAL_ARCHIVE
existing_archive=$(sha256sum "$scratch/user/existing.zip")

apt-get install -y --no-install-recommends "$package"
test "$(dpkg-query -W -f='${Status} ${Version}' arcforge)" = "install ok installed $version"
test ! -e "$retired_icon"
test "$original" = "$(user_tree)"
test "$existing_archive" = "$(sha256sum "$scratch/user/existing.zip")"
for program in arcforge afc arcforge-alert-gtk; do
    test -x "/usr/bin/$program"
    test "$(dpkg-query -S "/usr/bin/$program")" = "arcforge: /usr/bin/$program"
done
test ! -e /usr/bin/arcforge-cli
as_user fusermount3 -V
as_user /usr/bin/afc mount --help
launcher=/usr/share/applications/org.stokaro.arcforge.desktop
folder_launcher=/usr/share/applications/org.stokaro.arcforge.folder.desktop
service=/usr/share/kio/servicemenus/org.stokaro.arcforge.compress.desktop
archive_actions=/usr/share/kio/servicemenus/org.stokaro.arcforge.archive-actions.desktop
folder_action=/usr/share/kio/servicemenus/org.stokaro.arcforge.folder-action.desktop
desktop-file-validate "$launcher" "$folder_launcher"
grep -Fx 'Exec=arcforge --open-as-folder -- %f' "$folder_launcher"
grep -Fx 'Exec=arcforge -- %F' "$launcher"
test -x "$service"
test "$(dpkg-query -S "$service")" = "arcforge: $service"
grep -Fx 'Exec=arcforge --compress -- %F' "$service"
test -x "$archive_actions"
test "$(dpkg-query -S "$archive_actions")" = "arcforge: $archive_actions"
grep -Fx 'Exec=arcforge --extract-archive -- %f' "$archive_actions"
grep -Fx 'Exec=arcforge --test-archive -- %f' "$archive_actions"
test -x "$folder_action"
grep -Fx 'Exec=arcforge --open-as-folder -- %f' "$folder_action"
for icon in scalable/apps/org.stokaro.arcforge.svg symbolic/apps/org.stokaro.arcforge-symbolic.svg; do
    test -s "/usr/share/icons/hicolor/$icon"
done
test -s /usr/share/doc/arcforge/copyright
cmp "$scratch/old/usr/share/arcforge/THIRD_PARTY_NOTICES.md" \
    /usr/share/arcforge/THIRD_PARTY_NOTICES.md
diff -r "$scratch/old/usr/share/arcforge/licenses" /usr/share/arcforge/licenses
for mime in application/zip application/vnd.android.package-archive application/x-android-package-set application/x-7z-compressed application/x-compressed-tar; do
    as_user gio mime "$mime" | grep -Fx $'\torg.stokaro.arcforge.desktop'
    as_user gio mime "$mime" | grep -Fx $'\torg.stokaro.arcforge.folder.desktop'
done
for mime in application/vnd.rar application/gzip application/vnd.ms-cab-compressed application/x-rpm; do
    as_user gio mime "$mime" | grep -Fx $'\torg.stokaro.arcforge.desktop'
done
check_file_association
sed -n '/^PRETTY_NAME=/p' /etc/os-release
dpkg-query -W -f='${binary:Package} ${Version}\n' arcforge libc6 libadwaita-1-0 \
    libegl1 libwayland-client0 libx11-6 libxkbcommon0

as_user /usr/bin/arcforge --version
as_user bash -es <<'ARCHIVE_SMOKE'
    cd "$HOME"
    printf "ArcForge DEB lifecycle fixture\n" > message.txt
    export PATH=/dev/null
    /usr/bin/afc create fixture.zip message.txt
    /usr/bin/afc create fixture.7z message.txt
    /usr/bin/afc create fixture.tar message.txt
    /usr/bin/afc test fixture.zip
    /usr/bin/afc test fixture.7z
    for extension in zip 7z tar; do
        /usr/bin/afc extract "fixture.$extension" --output "extracted-$extension"
        /usr/bin/cmp message.txt "extracted-$extension/message.txt"
    done
ARCHIVE_SMOKE

dpkg --purge arcforge
for path in /usr/bin/{arcforge,afc,arcforge-cli,arcforge-alert-gtk} "$launcher" "$folder_launcher" "$service" "$archive_actions" "$folder_action" \
    /usr/share/icons/hicolor/{scalable/apps/org.stokaro.arcforge.svg,symbolic/apps/org.stokaro.arcforge-symbolic.svg} \
    /usr/share/{arcforge,doc/arcforge}; do
    test ! -e "$path"
done
test "$original" = "$(user_tree)"
test "$existing_archive" = "$(sha256sum "$scratch/user/existing.zip")"
check_file_association
for mime in application/zip application/vnd.android.package-archive application/x-android-package-set application/x-7z-compressed application/x-compressed-tar application/vnd.rar application/x-rpm; do
    if as_user gio mime "$mime" | grep -Fx -e $'\torg.stokaro.arcforge.desktop' -e $'\torg.stokaro.arcforge.folder.desktop' >/dev/null; then
        echo "ArcForge is still registered for $mime after removal" >&2
        exit 1
    fi
done
printf 'Verified ArcForge DEB install, upgrade, ZIP/7z/TAR operations, and removal on %s\n' "$architecture"
