#!/usr/bin/env bash
# Relink the AppImage loader with the supplied or a modified libfuse source.
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 || -e $1 || -L $1 ]]; then
    echo "Usage: $0 NEW_RUNTIME [PATCHED_LIBFUSE_SOURCE_DIR]" >&2
    exit 2
fi

kit=$(cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

if [[ $# == 2 ]]; then
    fuse=$(cd -- "$2" && pwd)
else
    tar -xf "$kit/source/fuse-3.15.0.tar.xz" -C "$work"
    fuse="$work/fuse-3.15.0"
    patch -d "$fuse" -p1 < "$kit/source/libfuse-mount.diff"
fi
export LC_ALL=C TZ=UTC
CFLAGS="-ffile-prefix-map=$work=/arcforge-runtime" \
meson setup --prefix=/usr --default-library=static -Dutils=false -Dexamples=false -Dtests=false \
    "$work/fuse" "$fuse"
ninja -C "$work/fuse" lib/libfuse3.a

cc -T "$kit/link/data_sections.ld" -Wl,--gc-sections,--build-id=none -static-pie \
    "$kit/link/runtime.o" "$kit/link/libsquashfuse.a" "$kit/link/libsquashfuse_ll.a" \
    "$kit/link/libzstd.a" "$kit/link/libz.a" "$work/fuse/lib/libfuse3.a" \
    "$kit/link/libmimalloc.a" -pthread -o "$work/runtime"
strip --strip-unneeded "$work/runtime"
printf 'AI\002' | dd of="$work/runtime" bs=1 count=3 seek=8 conv=notrunc status=none
install -m 0755 "$work/runtime" "$1"
