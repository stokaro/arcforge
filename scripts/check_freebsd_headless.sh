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
cat >"$HOME/stamps.rs" <<'STAMPS'
use std::{fs, io::Write};
use std::os::unix::fs::MetadataExt;
fn main(){
    let base=std::env::temp_dir();
    let mut stamp_changes=[0;5];
    for run in 0..10 {
        for method in 0..5 {
            let folder=base.join(format!("stage-{run}-{method}"));
            fs::create_dir(&folder).unwrap();
            let from=folder.join("archive.zip");
            let to=base.join("published");
            let mut f=fs::File::create_new(&from).unwrap();
            f.write_all(&[1;4096]).unwrap();
            f.sync_all().unwrap();
            drop(f);
            fs::hard_link(&from,&to).unwrap();
            fs::remove_file(&from).unwrap();
            if method == 1 || method == 4 {fs::File::open(&folder).unwrap().sync_all().unwrap();}
            fs::remove_dir(&folder).unwrap();
            let f=fs::File::open(&to).unwrap();
            if method == 2 || method == 4 {f.sync_all().unwrap();}
            if method == 3 || method == 4 {fs::File::open(&base).unwrap().sync_all().unwrap();}
            let stamp=||{let m=f.metadata().unwrap(); (m.ctime(),m.ctime_nsec())};
            let t=stamp();
            for _ in 0..2 {
                let trigger=base.join("sync-me");
                fs::File::create_new(&trigger).unwrap().sync_all().unwrap();
                fs::remove_file(trigger).unwrap();
            }
            if stamp()!=t {stamp_changes[method]+=1;}
            fs::remove_file(&to).unwrap();
        }
    }
    println!("Delayed link count ctime changes in 10 runs [none, stage dir, file, parent, all] = {stamp_changes:?}");
}
STAMPS
rustc --edition 2024 "$HOME/stamps.rs" -o "$HOME/stamps"
export TMPDIR="$HOME/test-ufs"
install -d -m 700 "$TMPDIR"
"$HOME/stamps"
export TMPDIR="$HOME/test-tmp"
df -T "$TMPDIR"
"$HOME/stamps"
cargo tree --locked -p arcforge-cli --all-features --edges normal,build,dev --prefix none > "$HOME/cli-tree.txt"
if grep -E '^(eframe|egui(_[^ ]*)?|winit|rfd|wgpu|glutin|gtk|gtk4[^ ]*|gdk4[^ ]*|libadwaita|smithay-clipboard|objc2-app-kit|arcforge-ui-egui|arcforge-platform-(linux|windows|macos)|arcforge-alert-gtk|arcforge-quicklook-macos|arcforge-preview-windows) ' "$HOME/cli-tree.txt"; then
    echo "Found a desktop dependency" >&2
    exit 1
fi
cargo build --locked --all-features -p arcforge-cli
target/debug/arcforge-cli --version
ldd target/debug/arcforge-cli
cargo test --locked --all-features --no-fail-fast -p arcforge-platform-fs -p arcforge-core -p arcforge-cli
