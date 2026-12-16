#!/bin/sh
set -eu
[ "$(uname -s)" = FreeBSD ]
[ "$(uname -m)" = amd64 ]
[ "$(id -u)" -ne 0 ]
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
export TMPDIR="$HOME/test-ufs"
install -d -m 700 "$TMPDIR"
df -T "$TMPDIR"
cargo tree --locked -p arcforge-cli --all-features --edges normal,build,dev --prefix none > "$HOME/cli-tree.txt"
if grep -E '^(eframe|egui(_[^ ]*)?|winit|rfd|wgpu|glutin|gtk|gtk4[^ ]*|gdk4[^ ]*|libadwaita|smithay-clipboard|objc2-app-kit|arcforge-ui-egui|arcforge-platform-(linux|windows|macos)|arcforge-alert-gtk|arcforge-quicklook-macos|arcforge-preview-windows) ' "$HOME/cli-tree.txt"; then
    echo "Found a desktop dependency" >&2
    exit 1
fi
cargo build --locked --all-features -p arcforge-cli
target/debug/arcforge-cli --version
ldd target/debug/arcforge-cli
for method in link rename flush; do
    echo "UFS round trip using $method"
    if env ARC_TEST_PUBLISH="$method" cargo test --locked --all-features -p arcforge-core --lib -- the_published_cab_session staged_names_decide a_copy_that_does_not_finish the_published_zip interrupted_creation --nocapture --test-threads=1; then
        echo "UFS $method finished"
    else
        echo "UFS $method reported failures"
    fi
done
export TMPDIR="$HOME/test-tmp"
df -T "$TMPDIR"
cargo test --locked --all-features --no-fail-fast -p arcforge-platform-fs -p arcforge-core -p arcforge-cli
