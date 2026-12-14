#!/usr/bin/env bash
# Run on native Alpine 3.22 with the pinned compiler and library packages.
set -euo pipefail
export LC_ALL=C TZ=UTC
umask 022

if [[ $# != 1 || -e $1 || -L $1 ]]; then
    echo "Usage: $0 NEW_KIT_DIRECTORY" >&2
    exit 2
fi
output=$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
architecture=$(uname -m)
case $architecture in
    x86_64|aarch64) ;;
    *) echo "Unsupported runtime architecture $architecture" >&2; exit 2 ;;
esac
toolchain=$(apk list -I gcc musl-dev zlib-static zstd-static mimalloc2-dev | sort)
for package in gcc-14.2.0-r6 musl-dev-1.2.5-r13 zlib-static-1.4-r0 \
    zstd-static-1.6.0-r1 mimalloc2-dev-2.2.3-r2; do
    grep -F "$package $architecture " <<< "$toolchain" > /dev/null
done

download() {
    curl --connect-timeout 10 --max-time 120 -fsSL "$1" -o "$2"
}

revision=dd6cebedcbddde9c82f89b011e8e1d40b6e43868
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stem="arcforge-appimage-runtime-$architecture"
kit="$work/$stem"
mkdir -p "$kit"/{source,link,notices}
git init -q "$work/runtime"
git -C "$work/runtime" fetch --quiet --depth 1 https://github.com/AppImage/type2-runtime.git "$revision"
test "$(git -C "$work/runtime" rev-parse FETCH_HEAD)" = "$revision"
git -C "$work/runtime" checkout --quiet --detach FETCH_HEAD
export SOURCE_DATE_EPOCH
SOURCE_DATE_EPOCH=$(git -C "$work/runtime" show -s --format=%ct "$revision")
git -C "$work/runtime" archive --format=tar.gz --prefix=type2-runtime/ \
    --output="$kit/source/type2-runtime.tar.gz" "$revision"
cp "$root/release/linux/appimage-runtime-fallback.patch" "$kit/source/runtime-fallback.patch"
patch -F 0 -d "$work/runtime" -p1 < "$kit/source/runtime-fallback.patch"

download https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz \
    "$kit/source/fuse-3.15.0.tar.xz"
download https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz \
    "$kit/source/squashfuse-0.5.2.tar.gz"
(
    cd "$kit/source"
    sha256sum -c <<'HASHES'
70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0  fuse-3.15.0.tar.xz
db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3  squashfuse-0.5.2.tar.gz
HASHES
)
cp "$work/runtime/patches/libfuse/mount.c.diff" "$kit/source/libfuse-mount.diff"
tar -xf "$kit/source/fuse-3.15.0.tar.xz" -C "$work"
tar -xf "$kit/source/squashfuse-0.5.2.tar.gz" -C "$work"
fuse="$work/fuse-3.15.0"
squash="$work/squashfuse-0.5.2"
patch -d "$fuse" -p1 < "$kit/source/libfuse-mount.diff"
CFLAGS="-ffile-prefix-map=$work=/arcforge-runtime" \
meson setup --prefix=/usr --default-library=static -Dutils=false -Dexamples=false \
    -Dtests=false "$work/fuse" "$fuse"
ninja -C "$work/fuse" lib/libfuse3.a
(
    cd "$squash"
    ./autogen.sh
    PKG_CONFIG_PATH="$work/fuse/meson-uninstalled" \
        CFLAGS="-ffunction-sections -fdata-sections -Os -ffile-prefix-map=$work=/arcforge-runtime" LDFLAGS=-static \
        ./configure --disable-shared
    make -j"$(nproc)" libsquashfuse.la libsquashfuse_ll.la
)

runtime_source="$work/runtime/src/runtime"
mkdir "$work/include"
ln -s "$squash" "$work/include/squashfuse"
cc -std=gnu99 -Os -D_FILE_OFFSET_BITS=64 \
    "-DGIT_COMMIT=\"https://github.com/AppImage/type2-runtime/commit/$revision\"" \
    -ffunction-sections -fdata-sections -Wall -Werror -fPIE "-ffile-prefix-map=$work=/arcforge-runtime" \
    -I"$work/include" -I"$fuse/include" -I"$work/fuse" \
    -c "$runtime_source/runtime.c" -o "$kit/link/runtime.o"
cp "$runtime_source/data_sections.ld" "$kit/link/"
cp "$squash/.libs/"libsquashfuse{,_ll}.a /usr/lib/libzstd.a /usr/lib/libz.a \
    /usr/lib/libmimalloc.a "$kit/link/"
cp "$work/runtime/LICENSE" "$kit/notices/type2-runtime.txt"
cp "$fuse/LGPL2.txt" "$kit/notices/libfuse-LGPL-2.1.txt"
cp "$squash/LICENSE" "$kit/notices/squashfuse.txt"
download https://distfiles.alpinelinux.org/distfiles/v3.22/musl-1.2.5.tar.gz "$work/musl-1.2.5.tar.gz"
(
    cd "$work"
    sha512sum -c <<'HASH'
7bb7f7833923cd69c7a1a9b8a5f1784bfd5289663eb6061dcd43d583e45987df8a68a1be05d75cc1c88a3f5b610653d1a70f4a9cff4d8f7fd41ae73ee058c17c  musl-1.2.5.tar.gz
HASH
)
tar -xOf "$work/musl-1.2.5.tar.gz" musl-1.2.5/COPYRIGHT > "$kit/notices/musl.txt"
download https://raw.githubusercontent.com/facebook/zstd/v1.6.0/LICENSE "$kit/notices/zstd.txt"
download https://raw.githubusercontent.com/madler/zlib/v1.4/LICENSE "$kit/notices/zlib.txt"
download https://raw.githubusercontent.com/microsoft/mimalloc/v2.2.3/LICENSE "$kit/notices/mimalloc.txt"
download https://raw.githubusercontent.com/gcc-mirror/gcc/releases/gcc-14.2.0/COPYING.RUNTIME \
    "$kit/notices/gcc-runtime-exception.txt"
download https://raw.githubusercontent.com/gcc-mirror/gcc/releases/gcc-14.2.0/COPYING3 \
    "$kit/notices/gcc-GPL-3.0.txt"

printf '%s\n' "$revision" > "$kit/runtime-revision.txt"
printf '%s\n' "$toolchain" > "$kit/alpine-toolchain.txt"
cp "$root/release/linux/appimage-runtime-notice.md" "$kit/README.md"
install -m 0755 "$root/release/linux/appimage-relink.sh" "$kit/relink.sh"
runtime="runtime-$architecture"
bash "$kit/relink.sh" "$work/$runtime"
(
    cd "$work"
    find "$stem" -type f -print0 | sort -z |
        tar --format=gnu --mtime=@0 --owner=0 --group=0 --null -T - -czf "$stem.tar.gz"
    sha256sum "$runtime" "$stem.tar.gz" > "$runtime.sha256"
)
mkdir -- "$output"
cp "$work/$runtime" "$work/$runtime.sha256" "$work/$stem.tar.gz" "$output/"
