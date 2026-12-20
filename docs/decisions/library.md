# Decision: the ArcForge library

Status: decided for [#397](https://github.com/stokaro/arcforge/issues/397) on
17 December 2026. [The library guide](../library.md) describes the result.

The issue left three questions open. This record answers them and the
questions the work raised.

## Names

| What | Name | Why |
| --- | --- | --- |
| Rust facade | package `arcforge-sdk`, crate `arcforge_sdk`, in `crates/sdk` | `arcforge` is the desktop app's package. A program that depends on the facade should not compile the GUI. |
| C library crate | package `arcforge-ffi`, in `crates/ffi` | |
| C library | `libarcforge` | See below. |
| Header | `arcforge.h`, prefix `arcforge_`, types `arcforge_*`, constants `ARCFORGE_*` | |
| Packages | `arcforge-library-{version}-{target}{variant}` | Named like the bundle they are built with. |

Cargo's library name is `libarcforge`, not `arcforge`. With `arcforge`, the
Windows DLL's debug file `arcforge.pdb` would overwrite the app's: Cargo warns
about the collision in every build that compiles both
([cargo#6313](https://github.com/rust-lang/cargo/issues/6313)). On Windows the
DLL keeps Cargo's name, `libarcforge.dll`, which its import library records;
Unix libraries built on Windows are often named this way (`libzstd.dll`,
`liblzma.dll`). On Linux and macOS, Cargo writes `liblibarcforge.so` and
`liblibarcforge.dylib`, and the package renames them to `libarcforge.so.0` and
`libarcforge.0.dylib`. The soname and the install name, which `crates/ffi/build.rs`
passes to the linker, name those files, so the Cargo file name never reaches a
program.

## A hand-written C ABI, not UniFFI

UniFFI generates bindings for Swift, Kotlin, Python and Ruby from one definition,
but it calls back into foreign code through generated scaffolding with unsafe
code, and its C-level interface is an implementation detail of those bindings,
not one a C program is meant to use. The issue asks for a C library that C, C++
and any language with a C FFI can use, with a header and a stable ABI. A
hand-written ABI keeps the original 26 functions and adds eight directory
functions. It confines unsafe code to one audited module and stays
readable in the header. Language bindings are out of
scope for #397; a later one may generate from the header or add UniFFI over the
Rust facade.

The exported functions are the only unsafe code, in `crates/ffi/src/abi.rs`:
the crate denies `unsafe_code` and that module alone allows it, as the platform
crates do. The workspace keeps its prohibition. Each function checks its
pointers, catches a panic and returns a status; the work behind it is safe Rust
in `types.rs` and `folder.rs`.

## Versioning: 0.x may break the ABI with a soname bump

Until 1.0, a release may change the C ABI. When it does, the ABI version
(`arcforge_abi_version`, now 0) rises and so does the number in the library's
file name, soname and install name, so a program built against the old library
does not load the new one. Within one ABI version, new functions, statuses and
enum values may be added; a program treats an unknown status as `OTHER`.
Structures do not grow without an ABI change, so they carry no size field. The
Rust facade follows semantic versioning for 0.x: a minor version may break.
`cargo-semver-checks` 0.52.0 runs on each pull request against the branch it
merges into, once the facade exists there; it reports breaking changes, which a
0.x minor version may contain, so it informs the version number rather than
blocking. The tool's own build of the crate cannot apply the workspace's
`[patch.crates-io]`, so CI builds the rustdoc JSON of both sides in the
workspace and passes the files; the version is a pre-release on both sides, so
`--release-type minor` asks what a compatible release may not change.

## Not on crates.io yet

The core depends on a Git revision of `rars` and on crates patched in
`vendor/` through `[patch.crates-io]`. crates.io accepts neither, so the facade is
not published: a Rust program uses a Git dependency and the workspace's patches.
`arcforge-core` and `arcforge-cli` are prepared for crates.io and wait for the
same dependencies ([publishing](../development.md#publishing-on-cratesio)).
`verify-library` builds the facade's example exactly so, outside the workspace,
with the workspace's lockfile, and fails if a version drifts.

## Library defaults

- No limits by default, as for a command the user starts in the app (see
  [size and work limits](../reference/limits.md)). A program that handles
  untrusted archives sets them on the job.
- Limits, progress and cancellation live on the job, which every operation
  takes, so one call cannot forget them.
- Calls block; the program owns its threads. The progress callback never runs
  on two threads at once and never after its call returns, so a C program needs
  no lock around its callback state.
- The capability report is the app's support report: the same JSON as
  `afc formats --json` reports in `data`. The library builds with the
  bundle in one Cargo invocation, so the variant (for example the free macOS
  edition) is the same.

## Packages

The library is built for each unsandboxed bundle in the same Cargo invocation.
The App Store variants have no library: they are sandboxed applications. The
universal macOS bundle has none either; its two architectures each have a
package. A package holds regular files only, because the bundle writer and the
release unpacker accept nothing else: Linux gets a GNU ld script for
`libarcforge.so` instead of a symbolic link, as glibc's `libc.so` is, and macOS
links the dylib by path or the static library through the XCFramework.

## Tools

cbindgen 0.29.4 writes the header as a library dependency of `xtask`, pinned in
`Cargo.lock`; `cargo xtask check` regenerates it in memory and compares it with
the committed header. cbindgen is MPL-2.0. It is a build tool that no package
contains, and its output holds only ArcForge's declarations, so `about.toml`
accepts MPL-2.0 for that crate alone. `cc`, already in the lockfile, finds the C
compiler `verify-library` uses, MSVC included.
