#!/usr/bin/env bash
# Run inside a disposable native Fedora system as root.
set -euo pipefail

if [[ $# != 2 || $EUID != 0 ]]; then
    echo "Usage on a disposable native machine: sudo bash $0 PREDECESSOR.rpm ARCFORGE.rpm" >&2
    exit 2
fi

previous=$(realpath -- "$1")
package=$(realpath -- "$2")
for artifact in "$previous" "$package"; do
    digest=$(sha256sum -- "$artifact")
    cmp <(printf '%s  %s\n' "${digest%% *}" "$(basename "$artifact")") "$artifact.sha256"
done
architecture=$(rpm --eval '%{_arch}')
version=$(rpm -qp --queryformat '%{VERSION}' "$package")
identity='%{NAME} %{VERSION} %{RELEASE} %{ARCH}'
test "$(rpm -qp --queryformat "$identity" "$previous")" = "arcforge $version 0 $architecture"
test "$(rpm -qp --queryformat "$identity" "$package")" = "arcforge $version 1 $architecture"
executable_digests() {
    rpm -qp --queryformat '[%{FILENAMES} %{FILEDIGESTS}\n]' "$1" |
        grep -E '^/usr/bin/arcforge(-cli|-alert-gtk)? [0-9a-f]{64}$' | sort
}
expected=$(executable_digests "$package")
test "$(printf '%s\n' "$expected" | wc -l)" -eq 3
test "$(executable_digests "$previous")" = "$expected"
if rpm -q arcforge >/dev/null 2>&1; then
    echo "Use a clean machine without an existing ArcForge package" >&2
    exit 2
fi

scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
chmod 0755 "$scratch"
install -d -o nobody -m 0700 "$scratch/user"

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

dnf -y --setopt=install_weak_deps=False install "$previous"
test "$(rpm -q --queryformat "$identity" arcforge)" = "arcforge $version 0 $architecture"
retired_icon=/usr/share/icons/hicolor/scalable/apps/org.stokaro.arcforge-retired.svg
test -s "$retired_icon"
test "$(rpm -qf --queryformat '%{NAME}' "$retired_icon")" = arcforge
test "$original" = "$(user_tree)"
check_file_association
as_user bash -es <<'ORIGINAL_ARCHIVE'
    cd "$HOME"
    printf "Keep this archive through install and removal\n" > existing.txt
    /usr/bin/arcforge-cli create existing.txt --output existing.zip
ORIGINAL_ARCHIVE
existing_archive=$(sha256sum "$scratch/user/existing.zip")

dnf -y --setopt=install_weak_deps=False upgrade "$package"
test "$(rpm -q --queryformat "$identity" arcforge)" = "arcforge $version 1 $architecture"
test ! -e "$retired_icon"
test "$original" = "$(user_tree)"
test "$existing_archive" = "$(sha256sum "$scratch/user/existing.zip")"
rpm --verify arcforge
for program in arcforge arcforge-cli arcforge-alert-gtk; do
    test -x "/usr/bin/$program"
    test "$(rpm -qf --queryformat '%{NAME}' "/usr/bin/$program")" = arcforge
done
launcher=/usr/share/applications/org.stokaro.arcforge.desktop
service=/usr/share/kio/servicemenus/org.stokaro.arcforge.compress.desktop
archive_actions=/usr/share/kio/servicemenus/org.stokaro.arcforge.archive-actions.desktop
desktop-file-validate "$launcher"
grep -Fx 'Exec=arcforge -- %F' "$launcher"
test -x "$service"
test "$(rpm -qf --queryformat '%{NAME}' "$service")" = arcforge
grep -Fx 'Exec=arcforge --compress -- %F' "$service"
test -x "$archive_actions"
test "$(rpm -qf --queryformat '%{NAME}' "$archive_actions")" = arcforge
grep -Fx 'Exec=arcforge --extract-archive -- %f' "$archive_actions"
grep -Fx 'Exec=arcforge --test-archive -- %f' "$archive_actions"
test -s /usr/share/licenses/arcforge/THIRD_PARTY_NOTICES.md
rpm -qpl "$package" | grep -Fx /usr/share/doc/arcforge/BUILD-INFO.json
for mime in application/zip application/x-7z-compressed application/x-compressed-tar; do
    as_user gio mime "$mime" | grep -Fx $'\torg.stokaro.arcforge.desktop'
done
check_file_association
sed -n '/^PRETTY_NAME=/p' /etc/os-release
rpm -q arcforge
rpm -q --whatprovides 'libc.so.6()(64bit)' 'libadwaita-1.so.0()(64bit)' \
    'libEGL.so.1()(64bit)' 'libwayland-client.so.0()(64bit)' \
    'libX11.so.6()(64bit)' 'libxkbcommon.so.0()(64bit)'

as_user /usr/bin/arcforge --version
as_user bash -es <<'ARCHIVE_SMOKE'
    cd "$HOME"
    printf "ArcForge RPM lifecycle fixture\n" > message.txt
    export PATH=/dev/null
    /usr/bin/arcforge-cli create message.txt --output fixture.zip
    /usr/bin/arcforge-cli create message.txt --output fixture.7z --format 7z
    /usr/bin/arcforge-cli create message.txt --output fixture.tar --format tar
    /usr/bin/arcforge-cli test fixture.zip
    /usr/bin/arcforge-cli test fixture.7z
    for extension in zip 7z tar; do
        /usr/bin/arcforge-cli extract "fixture.$extension" --output "extracted-$extension"
        /usr/bin/cmp message.txt "extracted-$extension/message.txt"
    done
ARCHIVE_SMOKE

dnf -y --setopt=clean_requirements_on_remove=False remove arcforge
for path in /usr/bin/{arcforge,arcforge-cli,arcforge-alert-gtk} "$launcher" "$service" "$archive_actions" \
    /usr/share/icons/hicolor/{scalable/apps/org.stokaro.arcforge.svg,symbolic/apps/org.stokaro.arcforge-symbolic.svg} \
    /usr/share/{licenses,doc}/arcforge; do
    test ! -e "$path"
done
test "$original" = "$(user_tree)"
test "$existing_archive" = "$(sha256sum "$scratch/user/existing.zip")"
check_file_association
for mime in application/zip application/x-7z-compressed application/x-compressed-tar; do
    if as_user gio mime "$mime" | grep -Fx $'\torg.stokaro.arcforge.desktop' >/dev/null; then
        echo "ArcForge is still registered for $mime after removal" >&2
        exit 1
    fi
done
printf 'Verified ArcForge RPM install, upgrade, ZIP/7z/TAR operations, and removal on %s\n' "$architecture"
