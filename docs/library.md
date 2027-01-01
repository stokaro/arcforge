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
| Browse a folder index | `Archive::folder_index` | `arcforge_archive_folder` |
| Read part of a stored ZIP or raw TAR file | `Archive::positioned_reads` | `arcforge_archive_reads` |
| Prepare compressed files for range reads | `Archive::decoded_cache` | `arcforge_archive_cache` |
| Test checksums | `Archive::test` | `arcforge_archive_test` |
| Extract all or some entries | `Archive::extract` | `arcforge_archive_extract` |
| Delete entries into a copy | `Archive::delete` | `arcforge_archive_delete` |
| Rename an entry into a copy | `Archive::rename` | `arcforge_archive_rename` |
| Create ZIP, 7z, TAR, TAR in gzip or XZ | `create` | `arcforge_create` |
| Write a ZIP from readers to a file or a stream | `ZipWriter` | |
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

For ASAR archives alone there is a small crate that needs none of this,
[`arcforge-asar`](../crates/asar/README.md).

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

The SDK and the C library need no desktop session. The credential store of the
system, which the application and `afc` use for remembered passwords, is the
feature `password-store` of `arcforge-core`. It is off here, and on Linux only
it brings a D-Bus client. A program gives a password with each call.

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
absolute or leads out of the archive, or that an app can refuse to open with its
changed [ASAR archive](asar.md#the-app-can-refuse-a-changed-archive). They come
when the call is done, so copy such an archive before you replace it:
`arcforge_job_warning_count` and `arcforge_job_warning` read them, valid until
the next call with the job. In Rust they are `CreateSummary::warnings` and
`SaveSummary::warnings`.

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
| `PROVIDER_UNAVAILABLE` (15) | The format's provider does not work here, such as one whose codec failed its self-check |
| `MISSING_PART` (16) | A volume of a multi-part archive is missing |
| `OTHER` (99), `INTERNAL` (100) | Anything else; `INTERNAL` is a bug in the library |

The numbers are stable within the ABI version, and a later version may add new
ones: treat an unknown status as `OTHER`. The Rust `ErrorCode` has the same
numbers. Its codes 17 to 19 (`ReaderFailed`, `InvalidName`, `DuplicateName`) come
only from `ZipWriter`, which the C library does not have.

### Ownership

- A function that returns a new object returns it through an out pointer, and the
  object has its own free function: `arcforge_job_free`, `arcforge_archive_free`,
  `arcforge_folder_free`, `arcforge_reads_free`, `arcforge_member_free`,
  `arcforge_cache_free`, `arcforge_string_free`. Each accepts NULL.
- An item's name and link target are read-only UTF-8 byte slices borrowed from
  the folder handle, valid until that handle is freed. Use the byte lengths.
  The slices have no trailing NUL. Empty slices use NULL.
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
  with `..` fails the call with `UNSAFE_PATH` before any file is written. An absolute
  path is written below the destination, as
  [the app does](zip-browser.md#extraction).
- What the call does not create, such as a device or a link that leads out of the
  destination, is counted in `skipped`, and in Rust in `ExtractSummary::left_out`.
- A new folder must not exist; an existing one follows the conflict choice.
- An entry whose data is damaged is left out, and the others are extracted.
  `skipped` counts it, `verified` is false, and in Rust
  `ExtractSummary::unread` counts such entries and `warnings` gives the
  reasons.
- An archive that ends too early, or has a damaged header, can hold more than
  its list shows. The listed entries are extracted, `verified` is false, a
  warning names the place, and in Rust `ExtractSummary::archive_damage` has it.
  When the checksum of a whole compressed stream is wrong, the text says that the
  contents of the extracted files can be wrong.
- An entry whose name the destination cannot hold, or that another entry has
  already there, gets a
  [new name](zip-browser.md#names-the-destination-cannot-use).
  `ExtractSummary::changed_names` lists each one with the path in the archive,
  and in C each one is a warning of the job. In Rust,
  `ExtractOptions::with_strict_names` fails the call instead, before any file
  is written. The C interface does not have this option: its options struct
  keeps its size within an ABI version.
- Delete, rename and create write a new file, verify it, and only then put it in
  place. A failed or canceled call leaves the source archive and the destination
  as they were.

## Writing a ZIP from readers

`create` is for files on a disk. `ZipWriter` is for a program that has its data
elsewhere, such as a server that makes a download of files from a database or an
object store ([#1120](https://github.com/stokaro/arcforge/issues/1120)). It takes
one entry after another from a `Read` and writes the ZIP to an open file, which
needs no name, or to a stream.

```rust,no_run
use std::fs::File;
use std::io::Read;
use arcforge_sdk::{EntryOptions, ErrorCode, Job, ZipMethod, ZipOptions, ZipWriter};

fn download(names: &[&str], file: File) -> arcforge_sdk::Result<File> {
    let job = Job::new();
    let mut zip = ZipWriter::new(file, &ZipOptions::default(), &job)?;
    for name in names {
        // JPEG files do not get smaller.
        let options = match name.ends_with(".jpg") {
            true => EntryOptions::default().with_method(ZipMethod::Stored),
            false => EntryOptions::default(),
        };
        match zip.add(name, fetch(name), &options) {
            Ok(_) => {}
            // The object is gone: the ZIP goes on without it.
            Err(error) if error.code() == ErrorCode::ReaderFailed => eprintln!("{error}"),
            Err(error) => return Err(error),
        }
    }
    let (file, summary) = zip.finish()?;
    println!("{} entries, {} bytes", summary.entries, summary.bytes_written);
    Ok(file)
}
# fn fetch(_: &str) -> impl Read { std::io::empty() }
```

- **Failures.** The code of an error says who failed: the reader
  (`ReaderFailed`, with its own error as the source), the target (`Io`,
  `InsufficientSpace`), the name (`InvalidName`, `DuplicateName`), a limit, or the
  stop (`Canceled`). In a file, a failed entry is cut off again and the next one
  can follow. A stream cannot take anything back, so the ZIP has to be written
  again when a part of the entry was sent.
- **Limits.** `Limits::max_output_bytes` counts what the entries of the archive
  have together. An entry that failed does not count.
- **Memory.** It does not grow with an entry. The list of the entries takes
  about 100 bytes and the name for each.
- **Records.** In a file, the local header of each entry has its sizes and its
  checksum, and no data descriptor follows. A stream has them there for entries
  of up to 64 KiB compressed, and `ZipInputStream` of Java refuses a longer one
  that is stored, so use Deflate in a stream for such programs, at level 0 for data
  that is compressed already: the blocks inside hold it as it is, and the reader
  finds their end. File Explorer (Windows 11 and Windows Server 2025) and the
  Archive Utility (macOS 15 and 26) extract a ZIP from a stream with entries of
  200,000 bytes in each of these forms, stored ones too. ZIP64 is used where it is needed.
- **Names.** UTF-8, with `/` between folders. An absolute path, `..`, a
  backslash and an empty part are refused on every system. Names that differ in
  case are two entries. The documentation of `ZipWriter` has all rules.
- **Methods.** Stored, Deflate (the default), bzip2, LZMA
  ([#1121](https://github.com/stokaro/arcforge/issues/1121)) and Zstandard.
  Check the reader first. For example, Python's `zipfile` added
  [Zstandard in 3.14](https://docs.python.org/3.14/library/zipfile.html#zipfile.ZIP_ZSTANDARD).
  Info-ZIP reads bzip2 but lacks LZMA and Zstandard.
- **Zstandard.** Use `EntryOptions::default().with_method(ZipMethod::Zstd)`
  for [method 93](https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT).
  Levels 1 (default), 2 and 3 select Fast, Better and Best in `zstd-codec`.
  These are SDK presets. The numbers differ from those of the `zstd`
  command. They require a memory budget of 3, 7 and 9 MiB respectively.
  The writer checks `Limits::max_memory_bytes` before starting an entry,
  as it does for LZMA.
- **Equal output.** The same calls give the same bytes, unless there is a
  password. An entry without a time gets 1 January 1980. The local time that a ZIP
  records depends on the time zone of the computer.
- **Times.** The local time of a ZIP is from 1980 to 2107. An earlier time becomes
  the first one and a later time the last one. The UTC time beside it is exact from
  1970 to January 2038, and not written outside of that.
- **The file.** It has to be empty and open for writing, and one that was opened to
  append is refused. `finish` gives it back.
  The writer does not use the position of the file, so a clone can read from it
  meanwhile, but nothing else may write to it.
- **The end.** `finish` writes the list of the entries. It neither reads the ZIP
  back nor syncs it: `Archive::test` and `File::sync_all` do. When the file is open
  for reading too, `finish` looks at the header and the last bytes of each entry
  again, which finds a program that wrote over them. A file is a ZIP only after
  `finish` succeeded.

## Read-only folder index

An archive can list `photos/2026/map.png` without listing either directory.
Build a folder index to enumerate `photos`, then `2026`, then `map.png`.
The index owns its names. It can outlive the archive. Building the index
reads the open listing, with no reads of member data and no output files.
An index grants no access to encrypted data. For an explicitly authorized
mount, `ArchiveSnapshot::protected_folder_reads` creates a separate
[checked reader](architecture.md#read-only-archive-folders-on-linux).
Use a fresh snapshot with the supplied password for this session only.
On Windows, [Open as folder](automation.md#read-an-archive-as-a-folder-on-windows)
exposes eligible members through File Explorer. On macOS, [Open as Folder in
Finder](automation.md#read-an-archive-as-a-folder-on-macos) does so in a
read-only volume.
On Linux, use [Open as Folder or `afc mount`](automation.md#read-an-archive-as-a-folder-on-linux)
to browse a saved archive in a file manager.

```rust,no_run
use arcforge_sdk::{Archive, FolderId, FolderPlatform, Job, OpenOptions};

let job = Job::new();
let archive = Archive::open("photos.zip", &OpenOptions::default(), &job)?;
let tree = archive.folder_index(FolderPlatform::MacOs, &job)?;
for n in 0..tree.child_count(FolderId::ROOT).unwrap() {
    let id = tree.child(FolderId::ROOT, n).unwrap();
    let item = tree.item(id).unwrap();
    println!("{} {:?}", item.name, item.source);
}
# Ok::<(), arcforge_sdk::Error>(())
```

In C, call `arcforge_archive_folder` with a job, the archive, a platform
and a pointer to an `arcforge_folder *`. After a successful call, start
with `ARCFORGE_FOLDER_ROOT`. Read `child_count` with `arcforge_folder_get`
and obtain each child ID with `arcforge_folder_child`, starting at zero.
Call `arcforge_folder_lookup` with **one** visible component, in UTF-8
with a trailing NUL. These two ID lookups return zero for a missing item
or invalid input. A folder ID belongs to one index. It is never zero.
An archive **entry** ID can be zero. Check the flags before using it.

- An implied folder has no source entry. An explicit directory fills it in
  without losing its children. The root has neither a parent nor a source.
  Use `for_entry` or `arcforge_folder_for_entry` to map a source back to
  the item. Hard links and copies can share a payload entry.
- macOS compares canonical Unicode equivalents and preserves case.
  Windows folds case, maps reserved characters to visible alternatives and
  gives device names a suffix, as in `CON_.txt`. Linux compares the original
  spelling. All three profiles can run on any host. See the [APFS and Windows
  session checks](../research/archive-folder-core/README.md#name-lookup-and-one-read-session-on-windows).
- A collision adds a number before the extension. Folders colliding after
  normalization keep separate children. A second explicit record of the
  same directory is reported as a duplicate. The original archive is unchanged.
- See `omissions()` or `arcforge_folder_omission_count` and
  `arcforge_folder_omission_at` for unresolved names, unsafe paths,
  unsupported links, special files and duplicate directory records.
  The macOS and Linux profiles show the names that extraction writes there,
  such as `What's new?.txt`. A backslash in a ZIP that Unix or macOS did not
  make separates folders in every profile.
  Windows can remap a component but cannot turn an absolute or parent
  path into a relative one. A symbolic link requires an unambiguous
  in-tree target in the metadata. Windows omits symbolic links.
- A job's entry limit applies separately to the source count and to visible
  items, including implied folders and excluding the root. Cancellation,
  a timeout or exceeding the item budget discards the whole index.
  The original archive handle remains usable.

## Reading a range of a member

For a ZIP with stored entries or a raw TAR, a reader can request part of
a file without copying the whole member to disk. The directory index
provides the payload ordinal. Use `data_entry` in Rust or `data_entry_id`
in C when `ARCFORGE_FOLDER_HAS_DATA` is set. Only use IDs from the same
snapshot. A folder item number has a different meaning.

```rust
use arcforge_sdk::{Archive, EntryId, Job, Result};

fn read_prefix(archive: &Archive, data: EntryId, job: &Job) -> Result<Option<Vec<u8>>> {
    let reads = archive.positioned_reads(job)?;
    let Some(file) = reads.open(data, job)? else {
        return Ok(None);
    };
    Ok(Some(file.read_at(0, 4096, job)?))
}
```

Reuse `reads` across files. The ZIP reader checks the directory and all
local metadata once per session. Each file open checks that member's own
local header and data descriptor. Raw TAR checks the selected header
records without reading earlier members. Directories and readable members
that need decoding (including sparse files) return `Ok(None)` in Rust or
`ARCFORGE_STATUS_UNSUPPORTED` in C. An unsupported compression method, a
missing password or a changed source returns an error. A provider can
also decline the session itself.

| Operation | Rust | C |
| --- | --- | --- |
| Check the source | `archive.positioned_reads(job)` | `arcforge_archive_reads` |
| Open a member | `reads.open(data, job)` | `arcforge_reads_open` |
| Get its length | `file.size()` | `arcforge_member_size` |
| Read bytes | `file.read_at(offset, requested, job)` | `arcforge_member_read_at` |

The offset is relative to the start of the uncompressed member. Each
successful call returns up to 128 KiB. Advance by the number of bytes
returned, including after a short read. A nonempty request at or beyond
EOF returns zero bytes. In C, pass an exclusive writable buffer and a
separate `size_t` for the count. On error the count becomes zero and the
buffer stays unchanged. A partial read **does not verify a file's CRC**.
Use the archive test or a completed extraction for integrity checking.

The session outlives the archive handle and a member outlives its session.
Keep the source file available and unchanged. Each operation has its own
job limits and cancellation. The entry limit applies to the whole listing
when starting a session and to one file when opening or reading a member.
Use a separate job on each thread. Finish all calls on a handle before
freeing it.

## Reading compressed members

If direct reads are unavailable, a worker can prepare **specific files**
from the listing. For example, when a file manager asks for two small
files from a solid archive, preparing both at once lets the provider
decode them in one pass. The API never chooses neighbors on its own.

The SDK and C API share the archive listing with the caller. A separate
[core constructor](architecture.md#private-copies-of-compressed-members)
lets the Linux folder command release that listing after building its
index. This does not change how SDK or C handles own their data.

```rust
use arcforge_sdk::{Archive, EntryId, Job, Result};

fn read_pair(archive: &Archive, first: EntryId, second: EntryId, job: &Job) -> Result<()> {
    let mut cache = archive.decoded_cache(2, 32 * 1024 * 1024, job)?;
    cache.prepare(&[first, second], job)?;
    if let Some(prefix) = cache.read_at(first, 0, 4096, job)? {
        println!("Read {} bytes", prefix.len());
    }
    Ok(())
}
```

Use the same data entry IDs as for direct reads. The example uses limits
of two files and 32 MiB of payload. A zero file or byte limit disables
preparation. Even an empty file occupies one slot. Keep the cache between
requests and use it on one worker at a time. It holds the listing after
the original archive handle is closed. Keep the archive unchanged and
available until the last read.

| Operation | Rust | C |
| --- | --- | --- |
| Start | `archive.decoded_cache(files, bytes, job)` | `arcforge_archive_cache` |
| Prepare distinct entries | `cache.prepare(&ids, job)` | `arcforge_cache_prepare` |
| Read up to 128 KiB | `cache.read_at(id, offset, capacity, job)` | `arcforge_cache_read_at` |
| Count private files | `cache.files()` | `arcforge_cache_files` |
| Count payload bytes | `cache.bytes()` | `arcforge_cache_bytes` |
| Remove copies | `cache.clear()` | `arcforge_cache_clear` |
| Release everything | `drop(cache)` | `arcforge_cache_free` |

A read never starts a decoder. A miss returns `Ok(None)` or an OK status
with `*hit = false`. A hit at EOF returns an empty buffer or `*hit = true`
and `*count = 0`. An unknown ID is an error. On a miss or error, the C
buffer stays unchanged. Use separate, writable count and hit slots.
Hold the cache exclusively during prepare, read, clear and free. A
progress callback must never call back into that cache.

Preparation returns the number of **new** copies. A request consisting
entirely of hits returns zero. Job limits on entry count and payload
size apply to the requested group, including hits. Each file must have
a known size and qualify for private preview and extraction. Pass the
target's data ID for a hard link. A link's own ordinal and encrypted
members are ineligible. A provider may decline this operation. When
space is short, the cache evicts the least recently used files outside
the group. A failed batch adds nothing, even when some files finished
before the failure. Evictions can still take effect. A complete copy
only has checksum verification when its provider performed that check.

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
