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
export TMPDIR="$HOME/test-tmp"
install -d -m 700 "$TMPDIR"
id
ls -ld /tmp "$TMPDIR"
cat >"$HOME/stamps.rs" <<'STAMPS'
use std::{fs, io::{Read,Write}, time::*};
use std::os::unix::fs::MetadataExt;
fn main(){
    for mode in ["held","closed","synced","given","linked","cloned"] {
        let p=std::env::temp_dir().join(mode);
        let mut f=fs::File::create_new(&p).unwrap();
        f.write_all(&[1;4096]).unwrap();
        if mode=="given" { f.set_modified(UNIX_EPOCH+Duration::from_secs(1234567890)).unwrap(); }
        if mode=="synced" { f.sync_all().unwrap(); }
        if mode=="linked" {let q=p.with_extension("other");fs::hard_link(&p,&q).unwrap();fs::remove_file(q).unwrap();}
        if mode=="closed" { drop(f); f=fs::File::open(&p).unwrap(); }
        print!("{mode}:");
        for i in 0..5{
            let m=f.metadata().unwrap();
            print!(" t{i}={}/{}/{}",m.ctime_nsec(),m.mtime_nsec(),m.atime_nsec());
            std::thread::sleep(Duration::from_millis(8));
            match i {
             0 => {},
             1 => { let _=fs::File::open(&p).unwrap(); },
             2 => { let _=fs::File::open(&p).unwrap().read(&mut [0;16]).unwrap(); },
             _ => { f.sync_all().unwrap(); }
            }
        }
        println!();
        fs::remove_file(p).unwrap();
    }
}
STAMPS
rustc --edition 2024 "$HOME/stamps.rs" -o "$HOME/stamps"
"$HOME/stamps"
# Temporary source-stamp diagnostics for this probe only.
(
    cd crates/core/src/archive
    for src in provider.rs source.rs source/sidecar.rs source/parts.rs registry.rs split_join.rs provider/rewrite.rs temporary.rs; do
        if [ -f "$src" ]; then
            sed -i '' 's/return Err(ArchiveError::SourceChanged);/eprintln!("Changed {}:{}",file!(),line!()); return Err(ArchiveError::SourceChanged);/' "$src"
        fi
    done
)
cargo tree --locked -p arcforge-cli --all-features --edges normal,build,dev --prefix none > "$HOME/cli-tree.txt"
if grep -E '^(eframe|egui(_[^ ]*)?|winit|rfd|wgpu|glutin|gtk|gtk4[^ ]*|gdk4[^ ]*|libadwaita|smithay-clipboard|objc2-app-kit|arcforge-ui-egui|arcforge-platform-(linux|windows|macos)|arcforge-alert-gtk|arcforge-quicklook-macos|arcforge-preview-windows) ' "$HOME/cli-tree.txt"; then
    echo "Found a desktop dependency" >&2
    exit 1
fi
cargo build --locked --all-features -p arcforge-cli
target/debug/arcforge-cli --version
ldd target/debug/arcforge-cli
cli="$PWD/target/debug/arcforge-cli"
(
    cd "$TMPDIR"
    echo hello > deep.txt
    "$cli" create deep.txt --output inner.zip --compression stored
    "$cli" create inner.zip --output outer.zip --compression stored
    for run in 1 2 3 4 5; do
        if ktrace -f "observe-$run" -t cn "$cli" list outer.zip --inner 0 --json; then
            echo "nested OK"
        else
            kdump -f "observe-$run" | grep -E 'NAMI|CALL.*(close|stat|chmod|utime|dup|read|open|sync|chown|fcntl|link|rename|truncate|acl_|chflags|extattr)' | tail -220
            break
        fi
    done
)
cargo test --locked --all-features --no-fail-fast -p arcforge-core -p arcforge-cli --lib --bins -- encrypted_creation interrupt::tests::cooperative_listing provider_tests::interrupted_saves extraction_tests::placement::
