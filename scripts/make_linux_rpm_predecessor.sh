#!/usr/bin/env bash
# Derive a lifecycle fixture from this checkout's own verified RPM.
set -euo pipefail

if [[ $# != 2 ]]; then
    echo "Usage: $0 ARCFORGE.rpm NEW_OUTPUT_DIRECTORY" >&2
    exit 2
fi

package=$(realpath -- "$1")
digest=$(sha256sum -- "$package")
cmp <(printf '%s  %s\n' "${digest%% *}" "$(basename "$package")") "$package.sha256"
version=$(rpm -qp --queryformat '%{VERSION}' "$package")
architecture=$(rpm --eval '%{_arch}')
test "$(rpm -qp --queryformat '%{NAME} %{RELEASE} %{ARCH}' "$package")" = "arcforge 1 $architecture"
[[ $version =~ ^[0-9][0-9A-Za-z.+_~]*$ ]]

root=$(cd -- "$(dirname -- "$0")/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
mkdir "$scratch/contents"
rpm2cpio "$package" > "$scratch/contents.cpio"
(cd "$scratch/contents" && cpio -id --quiet --no-absolute-filenames < "$scratch/contents.cpio")
icon=usr/share/icons/hicolor/scalable/apps/org.stokaro.arcforge
cp "$scratch/contents/$icon.svg" "$scratch/contents/$icon-retired.svg"
sed -e "s/@VERSION@/$version/" -e 's/^Release: 1$/Release: 0/' \
    "$root/release/linux/arcforge.spec" > "$scratch/arcforge.spec"
printf '/%s-retired.svg\n' "$icon" >> "$scratch/arcforge.spec"
ARCFORGE_RPM_PAYLOAD="$scratch/contents" ARCFORGE_RPM_TOPDIR="$scratch" \
    rpmbuild -bb --define '_topdir %{getenv:ARCFORGE_RPM_TOPDIR}' "$scratch/arcforge.spec"

mkdir -- "$2"
cp -- "$scratch/RPMS/$architecture/arcforge-$version-0.$architecture.rpm" "$2/arcforge-predecessor.rpm"
(
    cd -- "$2"
    sha256sum arcforge-predecessor.rpm > arcforge-predecessor.rpm.sha256
)
