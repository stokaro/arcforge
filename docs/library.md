# ArcForge library

Other programs can use ArcForge's archive operations through a Rust crate,
`arcforge-sdk`, or a C library, `libarcforge`, over the same code: list, test,
extract, create, and delete or rename entries into a new copy. Each call runs
with progress, cancellation and limits, and keeps the safety guarantees of the
app and the CLI. [The decision record](decisions/library.md) explains the names,
the C interface and versioning. Issue
[#397](https://github.com/stokaro/arcforge/issues/397) is the delivery.

The library is version 0.x. A 0.x release may change the Rust API, and it may
change the C ABI; a C ABI change raises the number in the shared library's name
(`libarcforge.so.0`), so a program built against the old one does not load the
new one by mistake.

## What it does

| Operation | Rust | C |
| --- | --- | --- |
| Open and list | `Archive::open`, `Archive::entries` | `arcforge_archive_open`, `arcforge_archive_entry` |
| Test checksums | `Archive::test` | `arcforge_archive_test` |
| Extract all or some entries | `Archive::extract` | `arcforge_archive_extract` |
| Delete entries into a copy | `Archive::delete` | `arcforge_archive_delete` |
| Rename an entry into a copy | `Archive::rename` | `arcforge_archive_rename` |
| Create ZIP, 7z, TAR, TAR in gzip or XZ | `create` | `arcforge_create` |
| What this build supports | `capabilities` | `arcforge_capabilities` |

Every format the app reads, the library reads, with the same providers. What a
build can do for an archive is in `Archive::supports` (C:
`arcforge_archive_supports`); the capability report lists every format with its
operations. A planned format is not in the library until its provider ships.

## Rust

The crate is not on crates.io: the core depends on a Git revision of `rars` and
on patched crates (`[patch.crates-io]` in the workspace `Cargo.toml`). Use a Git
dependency on a release tag, copy the workspace's `[patch.crates-io]` section
with the paths pointing into a checkout, and build with the workspace's
`Cargo.lock` and `rust-toolchain.toml`. `cargo xtask verify-library` builds the
[example](../crates/sdk/examples/archive.rs) exactly this way, outside the
workspace, on every release target. `arcforge-core` and `afc` are prepared
for crates.io; [publishing](development.md#publishing-on-cratesio) says what
they wait for.

```rust,no_run
use arcforge_sdk::{Archive, ExtractOptions, Job, Limits, OpenOptions};

let job = Job::new()
    .with_limits(Limits::default().with_max_output_bytes(1 << 30))
    .with_progress(|progress| eprintln!("{:?} {}", progress.phase, progress.bytes_done));
let archive = Archive::open("photos.zip", &OpenOptions::default(), &job)?;
for entry in archive.entries() {
    println!("{} {:?}", entry.path, entry.size);
}
archive.extract("photos", &ExtractOptions::default(), &job)?;
# Ok::<(), arcforge_sdk::Error>(())
```

`cargo doc -p arcforge-sdk --open` shows the whole API.

## C

A library package holds `include/arcforge.h` and the libraries for one target:

| Target | Shared | Static | Also |
| --- | --- | --- | --- |
| Linux | `lib/libarcforge.so.0` (soname `libarcforge.so.0`) and `lib/libarcforge.so`, a linker script that names it | `lib/libarcforge.a` | `lib/pkgconfig/arcforge.pc` |
| macOS | `lib/libarcforge.0.dylib` (install name `@rpath/libarcforge.0.dylib`) | `lib/libarcforge.a` | `ArcForge.xcframework`, with a Clang module for Swift |
| Windows | `bin/libarcforge.dll` with its import library `lib/libarcforge.lib` | `lib/libarcforge_static.lib` | `lib/windows.0.52.0.lib`, for the static library |

The package holds no symbolic links. On Linux, `-larcforge` finds the linker
script, which links `libarcforge.so.0`. On macOS, link the dylib by its path, or
the static library. The header is C99; C++ includes it as is.

```sh
# Linux, with pkg-config
cc app.c $(PKG_CONFIG_PATH=arcforge/lib/pkgconfig pkg-config --cflags --libs arcforge) \
   -Wl,-rpath,arcforge/lib
# macOS
cc app.c -Iarcforge/include arcforge/lib/libarcforge.0.dylib -Wl,-rpath,arcforge/lib
```

A program that links the static library also links what Rust's standard library
and the archive code need: `Libs.private` in `arcforge.pc` on Linux;
`-framework Security -framework CoreFoundation -framework Foundation -lobjc
-liconv` on macOS; `windows.0.52.0.lib kernel32.lib ntdll.lib userenv.lib
ws2_32.lib dbghelp.lib synchronization.lib` on Windows, with `/LIBPATH` set to
the package's `lib` folder. `windows.0.52.0.lib` is the import library of the
`windows-targets` crate that a dependency uses; no Windows SDK has it, so the
package carries it. The Windows libraries use the static C runtime (`/MT`).

```c
arcforge_job *job = arcforge_job_new();
arcforge_archive *archive = NULL;
if (arcforge_archive_open(job, "photos.zip", NULL, &archive) != ARCFORGE_STATUS_OK) {
    fprintf(stderr, "%s\n", arcforge_job_message(job));
} else {
    for (size_t i = 0; i < arcforge_archive_entry_count(archive); i++) {
        arcforge_entry entry;
        arcforge_archive_entry(archive, i, &entry);
        printf("%s\n", entry.path);
    }
    arcforge_archive_extract(job, archive, "photos", NULL, NULL);
    arcforge_archive_free(archive);
}
arcforge_job_free(job);
```

[The C test program](../crates/ffi/tests/c/arcforge_test.c) uses every function.

### Jobs, status codes and messages

Every operation takes a **job**: its limits (`arcforge_job_set_limits`), its
progress callback (`arcforge_job_set_progress`) and its cancellation flag
(`arcforge_job_cancel`). A call returns an `arcforge_status`; on failure,
`arcforge_job_message` gives a sentence that says what failed, valid until the
next call with that job. `arcforge_status_name` names a status. A successful
call can also give warnings, sentences about what it did that the caller should
know, such as a symbolic link `arcforge_create` stored with a target that is
absolute or leads out of the archive: `arcforge_job_warning_count` and
`arcforge_job_warning` read them, valid until the next call with the job. In
Rust they are `CreateSummary::warnings`.

| Status | Meaning |
| --- | --- |
| `ARCFORGE_STATUS_OK` (0) | Success |
| `INVALID_ARGUMENT` (1) | A NULL or invalid argument, an unknown entry or option, a path that is not UTF-8 |
| `IO` (2) | A file could not be read or written, or does not exist |
| `INVALID_ARCHIVE` (3) | The archive is damaged or not what its format says |
| `UNSUPPORTED` (4) | No provider reads it, or this build cannot do the operation |
| `LIMIT_EXCEEDED` (5) | A limit of the job stopped the call |
| `CANCELED` (6) | The job was canceled |
| `SOURCE_CHANGED` (7) | The archive or the destination changed on disk during the call |
| `PASSWORD_REQUIRED` (8), `WRONG_PASSWORD` (9) | An encrypted archive |
| `UNSAFE_PATH` (10) | An entry would be written outside the destination |
| `DESTINATION_EXISTS` (11) | The destination exists, or a file conflicts with the conflict choice Stop |
| `INSUFFICIENT_SPACE` (12) | The destination disk would fall under its free-space reserve |
| `MEMORY_NEEDED` (13) | A decoder needs more memory than the limit allows |
| `CHECKSUM_MISMATCH` (14) | Data does not match its checksum |
| `PROVIDER_UNAVAILABLE` (15) | The format's provider is not available on this machine, such as a helper that is not installed |
| `MISSING_PART` (16) | A volume of a multi-part archive is missing |
| `OTHER` (99), `INTERNAL` (100) | Anything else; `INTERNAL` is a bug in the library |

The numbers are stable within the ABI version, and a later version may add new
ones: treat an unknown status as `OTHER`. The Rust `ErrorCode` has the same
numbers.

### Ownership

- A function that returns a new object returns it through an out pointer, and the
  object has its own free function: `arcforge_job_free`, `arcforge_archive_free`,
  `arcforge_string_free`. Each accepts NULL.
- An entry's `path` and the archive's `arcforge_archive_format` belong to the
  archive handle and stay valid until it is freed.
- `arcforge_job_message` and `arcforge_job_warning` belong to the job and stay
  valid until the next call with it.
- `arcforge_version` and `arcforge_status_name` are static.
- The library never frees what the caller passes, and keeps no pointer to it
  after the call returns, except the progress callback's `user_data`, which it
  keeps until the callback is replaced or the job freed.
- Paths and passwords are UTF-8. On Windows the library converts paths to UTF-16;
  pass forward slashes or backslashes.

### Threads and progress

Calls block: the caller owns the threading. A job serves one call at a time;
`arcforge_job_cancel` is the exception, and works from any thread and from the
progress callback. An archive handle may serve several reading calls on
different threads at once.

The progress callback runs on the calling thread or on a thread the library
starts for the work, never on two threads at once and never after its call
returns. It reports a new phase at once and otherwise at most every 100 ms. It
must not start another call with the same job. A Rust panic never crosses into C:
it returns `ARCFORGE_STATUS_INTERNAL`.

### Limits and safety

Without limits, a call runs as the user's own command does in the app: it has no
size or time bound, and extraction stops only to keep 256 MiB free on the
destination disk. A program that handles untrusted archives should set limits on
entries, bytes read, bytes written, decoder memory and time. The same guarantees
as in the app hold through both interfaces:

- Extraction never writes outside its destination; an entry that would leave it
  fails the call with `UNSAFE_PATH` before any file is written.
- A new folder must not exist; an existing one follows the conflict choice.
- Delete, rename and create write a new file, verify it, and only then put it in
  place. A failed or canceled call leaves the source archive and the destination
  as they were.

## Capability report

`arcforge_capabilities` and `capabilities().to_json()` return the support report
of this build on this machine: the same JSON as the `data` member of
`afc formats --json` from the same build. `cargo xtask verify-library`
compares the two for every release target. A macOS package of the free edition
reports what the free edition does.

## Packages and checks

`cargo xtask package` builds the library with each unsandboxed bundle, from the
same build, and writes `arcforge-library-{version}-{target}{variant}.{zip|tar.gz}`
with its `.sha256` beside the bundle. Each package carries `LICENSE`, `NOTICE`,
`THIRD_PARTY_NOTICES.md`, `licenses/`, `DEPENDENCIES.json` and the bundle's
`BUILD-INFO.json`. [The release contract](release.md#c-library-packages)
describes the checks.

```sh
cargo xtask package --target x86_64-unknown-linux-gnu
cargo xtask verify-library --target x86_64-unknown-linux-gnu
cargo xtask library-header   # after a change to crates/ffi
```

`verify-library` needs a C compiler for the target, `pkg-config` on Linux, and
the Xcode command-line tools on macOS. It builds the C program against the shared
and the static library and runs both, also under AddressSanitizer on x86_64
Linux. It compares the capability reports, and builds and runs the Rust example
as a program outside the workspace. The results are written to
`{package}.evidence.json` beside the package.
