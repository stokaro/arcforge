#!/bin/sh
set -eu
[ "$(uname -s)" = FreeBSD ]
[ "$(uname -m)" = amd64 ]
[ "$(id -u)" -ne 0 ]
# A single-group login cannot exercise inherited group changes.
test "$(id -G | tr ' ' '\n' | sort -u | wc -l)" -ge 2
uname -mrs
freebsd-version -ku
df -T /tmp "$HOME"
cd "$HOME"
export PATH="$HOME/pkg/bin:/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin"
install_tool() {
    fetch -o "$1" "https://static.rust-lang.org/dist/2026-11-27/$1"
    test "$(sha256 -q "$1")" = "$2"
    tar -xf "$1"
    sh "${1%.tar.xz}/install.sh" --prefix="$HOME/pkg" --disable-ldconfig
}
install_tool rustc-1.100.1-x86_64-unknown-freebsd.tar.xz 9856c73a5e36ec27697944e70932817b4fea6920185ab2da5edf2e4778c5752a
install_tool rust-std-1.100.1-x86_64-unknown-freebsd.tar.xz 673cd30a692c57c72e76faade613667b789e44f1d549ed4a5517d01f18e29af0
install_tool cargo-1.100.1-x86_64-unknown-freebsd.tar.xz 01591e5545fd7ca8d34e80d22c213e7e12b8e160bd4f6cfd3af3c828c67807ba
cd source
rustc -vV
cargo -V
test "$(rustc -V | cut -d' ' -f2)" = "$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
export CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=3
unset DISPLAY WAYLAND_DISPLAY
mount | grep -E " on / |/home/arcbuild/test-"
if mount | grep -F ' on /home/arcbuild/test-ufs ' | grep -F 'soft-updates'; then
    echo "Expected a UFS test volume without soft updates" >&2
    exit 1
fi
cargo tree --locked -p arcforge-cli --all-features --edges normal,build,dev --prefix none > "$HOME/cli-tree.txt"
if grep -E '^(eframe|egui(_[^ ]*)?|winit|rfd|wgpu|glutin|gtk|gtk4[^ ]*|gdk4[^ ]*|libadwaita|smithay-clipboard|objc2-app-kit|arcforge-ui-egui|arcforge-platform-(linux|windows|macos)|arcforge-alert-gtk|arcforge-quicklook-macos|arcforge-preview-windows) ' "$HOME/cli-tree.txt"; then
    echo "Found a desktop dependency" >&2
    exit 1
fi
cargo build --locked --all-features -p arcforge-cli
target/debug/arcforge-cli --version
ldd target/debug/arcforge-cli
cli="$PWD/target/debug/arcforge-cli"
"$cli" formats --json > "$HOME/formats.json"
test -s "$HOME/formats.json"
smoke() (
    dir=$(mktemp -d "$TMPDIR/arcforge-zip.XXXXXX")
    cd "$dir"
    printf 'A note from the guest.\n' > note.txt
    "$cli" create --output notes.zip -- note.txt
    "$cli" list --json notes.zip > list.json
    grep -q 'note.txt' list.json
    "$cli" preview notes.zip --entry 0 --json > preview.json
    "$cli" test notes.zip --json > test.json
    "$cli" hash notes.zip --entry 0 --expect "$(sha256 -q note.txt)" --json > hash.json
    "$cli" extract notes.zip --output extracted --json > report.json
    cmp note.txt extracted/note.txt
    echo "ZIP create, list, preview, test, SHA-256 and extract passed on $TMPDIR"
)
status=0
# Exercise a real cross-volume move. A ZIP saves the bytes, but a
# post-action must also preserve the original file's attributes.
export TMPDIR="$HOME/test-ufs"
here=$(mktemp -d "$HOME/test-ufs/source.XXXXXX")
there=$(mktemp -d "$HOME/test-tmp/destination.XXXXXX")
printf 'original\n' >"$here/letter.txt"
setextattr user arcforge-tag unchanged "$here/letter.txt"
getextattr -qq user arcforge-tag "$here/letter.txt" >"$here/tag"
test -s "$here/tag"
code=0
target/debug/arcforge-cli create "$here/letter.txt" --output "$here/saved.zip" \
    --after-move-sources "$there" || code=$?
if [ "$code" -ne 19 ] || [ ! -f "$here/letter.txt" ] || [ -e "$there/letter.txt" ]; then
    echo "Expected a kept source and empty destination (exit $code)" >&2
    status=1
else
    getextattr -qq user arcforge-tag "$here/letter.txt" >"$here/after"
    cmp "$here/tag" "$here/after"
    test -s "$here/saved.zip"
    echo "Original user attribute intact after the refused cross-volume move"
fi
for disk in test-ufs test-tmp; do
    export TMPDIR="$HOME/$disk"
    df -T "$TMPDIR"
    smoke
    cargo test --locked --all-features --no-fail-fast -p arcforge-platform-fs -p arcforge-core -p arcforge-cli || status=1
done
exit "$status"
