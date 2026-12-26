# FreeBSD core and command line

FreeBSD 15.1 and 14.5 on amd64 are secondary source builds. Use a local UFS2 volume
**without Soft Updates** or a local tmpfs for the archive, inputs, output
and temporary files. Use ordinary Unix permissions without extended ACLs.
The desktop, system password storage, installers and release downloads
are outside this scope. The [six primary targets](release.md#one-target-manifest)
keep their existing build and release checks.

## Build and run

Use an unprivileged account, the FreeBSD base development tools including
Clang, and the rustc, rust-std and Cargo archives for
`x86_64-unknown-freebsd` at the version in
[`rust-toolchain.toml`](../rust-toolchain.toml). The
[guest script](../scripts/check_freebsd_headless.sh) pins each download
and checks its SHA-256 before installation in a disposable user's home.
The commands below assume Rust is on PATH and Cargo can fetch the locked
dependencies. A display server is unnecessary.

```sh
unset DISPLAY WAYLAND_DISPLAY
rustc -vV
cargo build --locked --all-features -p arcforge-cli
target/debug/afc --version
target/debug/afc formats --json
ldd target/debug/afc
```

The executable is `target/debug/afc`. There is no separate GUI
or helper bundle to install. For a smaller build use `--release` and
`target/release/afc`. See the [CLI examples](zip-browser.md) for
operation syntax. Check the actual binary's format list before choosing
an operation. A member can be listed without being extractable, and a
stream with no check value cannot verify its data.

## Filesystem and terminal limits

- Private staging requires a local UFS or tmpfs mount without POSIX or
  NFSv4 ACLs. The checks reject unsupported staging locations. ZFS and
  network filesystems have no acceptance run. Check `mount` and
  `df -T "$TMPDIR"` before running the suite.
- UFS with Soft Updates can change a file's status time **after** a link
  operation returns. The [comparison run](https://github.com/stokaro/arcforge/actions/runs/49768571200/job/153321186326)
  produced false source-change reports on that mount. ArcForge still
  checks the timestamp. The supported test configuration uses an isolated
  data disk without Soft Updates. Changing `TMPDIR` alone does not move
  existing archives or output folders to it.
- Publication uses the exclusive rename of FreeBSD 15.1 relative to open
  parent directories. The two operands must be individual names.
  FreeBSD 14 does not have this function in its C library. ArcForge looks
  it up when it is needed, so programs with the library link and read
  archives there ([#1079](https://github.com/stokaro/arcforge/issues/1079)).
  To give a file or folder its name on 14, ArcForge first takes the name
  with an empty one, which fails when something has it, and then renames
  over that one. Between the two steps another program could put its own
  file under the name, and the rename would replace it. An empty folder
  can only be replaced while it is empty.
  A post-action that would copy and remove original files across volumes
  stops with the source in place because a byte copy can lose user
  attributes. The saved archive is still available.
- On UFS and tmpfs, names that differ only in case are two files. On
  another file system ArcForge gives the second one a number.
- Use the existing filename policy and collision review. The suite
  exercises record bytes, non-ASCII names, links, path traversal and
  replacement. Desktop filename associations are outside this test.
- Use a session password or standard input. Stored credentials are
  unavailable. The terminal checks exercise Ctrl+C and SIGTERM during a
  hidden prompt and inspect the terminal before its session ends.

## Replay

Run [Check the FreeBSD core and CLI in a headless guest](../.github/workflows/freebsd-headless.yml)
from Actions for the revision being checked. The Linux runner hosts the VM.
One job uses 15.1 and one 14.5. The FreeBSD guest compiles and runs the
binaries. The workflow also runs every Monday. The workflow gives the
test user two distinct groups for inheritance checks and creates two
disposable data mounts. The build directory can remain on the VM's
default filesystem.

For a local rerun, set `TMPDIR` to an existing private directory on
each qualifying mount in turn, then run the following in the checkout.

```sh
cargo tree --locked -p arcforge-cli --all-features --edges normal,build,dev
cargo test --locked --all-features --no-fail-fast \
    -p arcforge-platform-fs -p arcforge-core -p arcforge-cli
```

The workflow also checks the dependency tree for desktop crates, creates
a ZIP on both mounts, lists it, previews and tests its entry, compares
its SHA-256 with the system tool and compares the extracted bytes with
`cmp`. It checks a refused cross-volume move with `getextattr`.
The [native run at 5b1f2be3](https://github.com/stokaro/arcforge/actions/runs/49783793512/job/153373514786)
used FreeBSD 15.1-RELEASE-p8 amd64 and Rust 1.100.1. On each mount the
platform, core and CLI suites passed 1,951 tests with 23 ignored. The ZIP
round trip passed on both mounts. The source and its user attribute
survived the refused move from UFS2 to tmpfs.
