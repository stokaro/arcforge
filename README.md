# ArcForge

A cross-platform archive manager written in Rust. Its goal is to be the reference archive manager to use: its own interface, native on every OS, with the best ideas taken from BetterZip 6, [OpenZip](https://github.com/burakgon/openzip-mac) and other current tools. MIT-covered reuse retains attribution.

ArcForge browses and extracts ZIP/ZIP64 and [7z archives](docs/sevenz.md) and previews their files. It also creates standalone 7z archives with Store or LZMA2. It opens a single file compressed as gzip, zlib, bzip2, XZ, LZMA, Zstandard, LZ4, Brotli, lzip or Unix compress, and writes most of those from one file; see [single-file streams](docs/streams.md). It reads, creates and edits USTAR, PAX and GNU TAR archives, raw or compressed, and opens a `.tar.gz` and the like in one step; see [TAR archives](docs/tar.md). Classic ZIP supports staged rename and deletion with Undo, Redo, Save and Save As in the desktop. The desktop and headless CLI share filename interpretation, streaming extraction, and the verified ZIP save transaction. See the [ZIP contracts](docs/zip-browser.md) and [implementation epic](https://github.com/stokaro/arcforge/issues/1).

## Screenshots

### macOS

![ArcForge on macOS with the AppKit toolbar, archive outline, and a color study open in the image preview](screenshots/desktop-workspace/macos-26-layout/light-1280-archive/02-image-inspector.png)

### Windows

![ArcForge on Windows with the caption menu, archive outline, and a color study open in the image preview](screenshots/desktop-workspace/windows-server-2025-gallery/01-image-preview.png)

### Linux

![ArcForge on KDE Plasma Wayland with Breeze window controls, archive outline, and a color study open in the image preview](screenshots/desktop-workspace/plasma-wayland-gallery/01-image-preview.png)

[More screenshots and capture details](screenshots/README.md)

## Run and build

Install Rust and the native linker/SDK for your platform. The repository pins Rust **1.100.1**; rustup selects it automatically. Linux desktop builds also need the development libraries listed in [CI](.github/workflows/ci.yml).

```sh
cargo run --locked -p arcforge
cargo run --locked -p arcforge -- example.zip
cargo run --locked -p arcforge-cli -- commands --json
cargo run --locked -p arcforge-cli -- doctor --json
cargo run --locked -p arcforge-cli -- list example.zip --json
cargo run --locked -p arcforge-cli -- list example.zip --csv
cargo run --locked -p arcforge-cli -- test example.zip --json
cargo run --locked -p arcforge-cli -- hash example.zip --entry 0 --json
cargo run --locked -p arcforge-cli -- preview example.zip --entry 0 --json
cargo run --locked -p arcforge-cli -- extract example.zip --output new-output --json
cargo run --locked -p arcforge-cli -- create new.zip notes.txt
cargo run --locked -p arcforge-cli -- convert example.zip --output converted.7z --dry-run --json
cargo run --locked -p arcforge-cli -- delete example.zip --entry 0 --output edited.zip --json
cargo run --locked -p arcforge-cli -- rename example.zip --entry 0 --name new.txt --output renamed.zip --json
cargo run --locked -p arcforge-cli -- export listing example.zip --format csv --output listing.csv --json
cargo xtask check
cargo xtask package
```

`cargo xtask check` runs formatting, dependency-boundary checks, Clippy, tests, and builds. Packaging creates an unsigned release-profile development bundle and its SHA-256 checksum in `dist/`. See [development.md](docs/development.md) for target selection, prerequisites, and verification limits.

## What works now

- [Read an archive as a folder on Linux](docs/automation.md#read-an-archive-as-a-folder-on-linux) from **File › Open as Folder** or with `afc mount example.zip`. Use **File › Mounted Archives** or `afc mount --list` to find it again. Requires FUSE 3.
- ZIP/ZIP64 metadata, stable entry IDs within a snapshot, and original filename/extra-field/comment bytes.
- A BetterZip 6-oriented workspace with filesystem Favorites, a virtualized Outline/Flat contents table, selection, search, and Info/Preview. Open one archive through a native picker, startup argument, or file drop. [Reference decisions and remaining gaps](docs/reference/betterzip-6.md) and [actual screenshots](screenshots/README.md) record the current fidelity.
- Bounded text/hex previews of complete Stored/Deflate entries up to 256 KiB, with CRC32 verification. Archive reads, filename reinterpretation, search preparation, and previews run on one cancellable worker outside the UI thread.
- Double-click a file to open a verified temporary copy in the system's default application. [ZIP file-opening behavior](docs/zip-browser.md#open-a-file-in-the-default-app)
- RAR archives of every generation, RAR 1.3 to RAR 7, solid or not: browse, preview, test, hash and extract, through ArcForge's copy of the rars Rust crate. A solid archive is decoded once for a whole extraction or test. Symbolic links are created when their target stays inside the destination, and hard links and file copies are linked to or copied from their file. Encrypted files and archives, headers included, open with a password asked for in the platform's own prompt, and volume sets open from any of their volumes. [Encrypted RAR archives](docs/zip-browser.md#encrypted-rar-archives) · [Volume sets](docs/zip-browser.md#rar-volume-sets) New Archive and `create --format rar|rar4` write RAR 5 or RAR 4 archives, stored or at RAR's five levels, solid or not, and decode each one before publishing it. Save and Save As delete and rename entries and folders and set or clear the comment in RAR 1.5 to 5 archives: the archive is written again with every retained file packed again, and decoded and compared with the source before it is published. Encrypted, locked, RAR 1.3 and RAR 7-compressed archives are not edited. New RAR archives can carry a recovery record, and RAR 5 volume sets recovery volumes; Repair Archive writes a repaired copy from a recovery record, and Rebuild Volumes rebuilds missing or damaged volumes from recovery volumes, as RAR's `r` and `rc` do, never changing the files they read. [Format support](docs/formats.md#rar-rar) · [Editing RAR archives](docs/zip-browser.md#editing-rar-archives) · [RAR recovery data](docs/zip-browser.md#rar-recovery-data)
- AR, CPIO and XAR archives, and Debian, RPM and macOS installer packages: browse, preview, test, hash and extract, read only. A package opens as the files it would install, with its control files, headers, scripts and signature members in Package Data; scripts are shown as text and never run, and signatures are reported, never checked. [Packages](docs/packages.md) · [Format support](docs/formats.md)
- Windows images, without mounting them: WIM, ESD and split SWM files with stored, XPRESS, LZX and LZMS data open with a folder for each image. ArcForge also creates a WIM with one image and edits files inside the images of a WIM that is not split or solid; the images it does not touch stay as they were. [Windows images](docs/wim.md)
- Selected/all Stored/Deflate extraction into a new folder or directly into an existing one, with explicit choices for existing files and folders (ask or stop, skip, replace, keep both, keep newer, merge), a list of existing items in the desktop, a dry run in the CLI, flat layout and skipped empty folders. Portable name/collision checks, bounded streaming, CRC verification, cancellation, and an explicit report of completed, replaced, skipped and partial output. Replacement never truncates the old file and links are never followed.
- Rename or delete entries in classic ZIP, undo or redo staged changes, then Save over the opened archive or use Save As for another name. Both verify the new ZIP before it replaces anything.
- ZIP files in Deflate64, BZIP2, LZMA, Zstandard, XZ and PPMd, and files encrypted with WinZip AES or ZipCrypto, are previewed, tested and extracted; a wrong password, a missing one, unsupported encryption and damage are told apart. New Archive, Save, Archive > Set Password… and the CLI's `create` and `password` write AES-256 and decrypt the result before publishing it; ZipCrypto is never written. A save refuses a change that would break the signature of a JAR, APK or Office file. [Encrypted ZIP archives](docs/zip-browser.md#encrypted-zip-archives)
- Filename evidence and manual archive/per-entry interpretation controls, including explicit recovery and strict CP850. GUI and CLI share an [explicit codec registry](docs/filename-codecs.md). Reinterpretation preserves source bytes and entry identity.
- Shared archive/selection properties and explicit CSV or escaped-text [listing export](docs/archive-listings.md), with exact entry IDs, source validation and no overwrite of existing output.
- A bounded, UI-independent [native preview hierarchy model](docs/native-preview-model.md), retaining duplicate records and accurate hidden-item totals. A [Quick Look extension](crates/quicklook-macos/README.md) shows the outline of a ZIP, 7z, RAR, TAR, compressed TAR, single compressed file, CPIO, XAR or package in Finder on macOS, with Name, Date Modified and Size columns, hidden items on request, and Open in ArcForge. macOS uses one Quick Look extension per file type; if another app's preview appears, see [turning the other one off](crates/quicklook-macos/README.md#if-another-apps-preview-appears). A [Spotlight importer](crates/spotlight-macos/README.md), which you install from the ArcForge menu, lets Spotlight find a 7z, RAR or other archive by the names of the files inside it, and a [Share extension](crates/share-macos/README.md) puts files shared from Finder or another app into a new archive. On Windows, the [Explorer preview handler](crates/preview-windows/README.md) shows it in File Explorer's preview pane for every listed format.
- One command catalog shared by GUI and CLI, with explicit implemented/planned states; `commands` also lists the CLI's own tools.
- CLI command discovery, capability diagnostics, listing, previews, extraction, deletion, rename, copying inside the archive, adding files from disk and scoped listing export. The CLI also checks entry integrity, computes and verifies entry SHA-256 digests, and streams a CSV listing. Every `--json` document carries `schema_version`, every failure has its exit code, and Ctrl+C waits for a true report of what was kept. [CLI contracts](docs/zip-browser.md#cli-use), [command-line contract](docs/automation.md#command-line-contract)
- Named [presets](docs/presets.md) for creating and extracting archives, in the settings file the desktop and the CLI share.
- Rust build orchestration, enforced dependency boundaries, portable packaging, and a six-target native CI matrix.

`formats` lists every tracked format family with the status of each operation, the provider that implements it and the issues that own the rest; [docs/formats.md](docs/formats.md) is generated from the same records. `doctor --json` reports compiled capabilities per format variant. `info ARCHIVE --json` reports the provider and operations for that archive. ZIP64 supports browsing and extraction. Classic ZIP also supports staged delete, rename, Save and Save As (`replace_archive` and `save_copy`). The CLI creates verified ZIP and ZIP64 archives from disk inputs. Desktop creation and adding or replacing entries are tracked in the M1 roadmap. [Provider architecture](docs/architecture.md#shared-operations) · [Filename encoding roadmap](https://github.com/stokaro/arcforge/issues/7)

Scripts can use the headless CLI with native arguments and structured results. See the [automation examples and architecture decision](docs/automation.md). On macOS 15 and later, the Shortcuts app has ArcForge's Create Archive, Extract Archive and Test Archive actions, which work without opening the app; see [Shortcuts](docs/install-macos.md#shortcuts). Other programs can use the same operations through `libarcforge`, a C library, or its Rust facade `arcforge-sdk`; see [the library](docs/library.md).

## Workspace

| Path | Responsibility |
| --- | --- |
| `crates/core` | Portable models, capabilities, command catalog, and shared behavior |
| `crates/ui-egui` | egui presentation over the shared core |
| `apps/arcforge` | Thin eframe desktop entry point |
| `apps/arcforge-cli` | Standalone CLI without GUI dependencies |
| `crates/sdk`, `crates/ffi` | The library for other programs: a Rust facade and the C library over it |
| `xtask` | Checks, builds, tests, and development packaging |

The core and CLI cannot depend on UI/windowing libraries. `cargo xtask layers` checks the resolved dependency graph, including transitive, development, build, and target-specific dependencies. New workspace crates must be registered in that checker. `cargo xtask notices` checks that dependency and font notices match their recorded inputs; the same gate runs before packaging. See [architecture.md](docs/architecture.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## Product goal

Browse an archive like a folder, preview its contents, extract selected items, edit files in another application, and save changes back into the archive. The workspace has filesystem Favorites, a central archive outline, a detailed file table, a preview and information inspector, a compact toolbar and familiar desktop workflows. The [design/UX skill](.agents/skills/arcforge-design-ux/SKILL.md) sets the quality bar and requires recorded design decisions and native screenshot evidence. Open design gaps are tracked in the [design reference](docs/reference/betterzip-6.md).

## Planned capabilities

- Additional view modes, expanded previews, and multiple windows.
- Add, move and replace entries, and save changes in place.
- External-editor round trips and explicit handling of nested archive changes.
- ZIP64 writing; 7z and TAR (with compressed TAR composition), adding files to RAR archives, and additional formats.
- Encryption, split-volume handling, conflict resolution, and independent batch jobs.
- Further desktop and CLI operations through the shared Rust core.
- Platform integrations and automated build, package, and release workflows.

The macOS packages of CI are the free edition of ArcForge. It opens every format but writes only ZIP and TAR, and it has no passwords or volumes for new archives, no presets and filters, no renaming inside an archive and no Update from Disk; [installing on macOS](docs/install-macos.md#what-the-free-edition-leaves-out) has the list. A build from this source, the Windows and Linux builds, and `afc` everywhere have everything described here.

The epic defines the format-by-format capability matrix, implementation phases, and acceptance criteria. Planned capabilities are not claims of existing implementation.

## Platforms and distribution

| Platform | Architectures | Development bundle | Planned production distribution |
| --- | --- | --- | --- |
| macOS | Apple Silicon and Intel | ZIP with `.app` and CLI, per architecture and universal; unsigned DMG (free edition from CI) | Free edition: ad hoc signed DMG, not notarized; paid editions: Developer ID signed, notarized DMG and Mac App Store |
| Windows | x86_64 and ARM64 | ZIP with executables | Installer and portable archive |
| Linux | x86_64 and ARM64 | Tarball with executables | AppImage, distribution packages, and tarball |

The [CI workflow](.github/workflows/ci.yml) builds, tests, and packages each target on a native runner. This matrix describes configured coverage; successful jobs are the evidence for a specific commit. A target triple alone does not provide cross-compilation SDKs or linkers. [FreeBSD core and CLI builds](docs/freebsd.md) are secondary. Browser and WebAssembly support are future work.

Ordinary development bundles are unsigned and are not production installers. On macOS 11 or later, the development disk image installs ArcForge by dragging it to Applications; [installing on macOS](docs/install-macos.md) covers Gatekeeper's Open Anyway, the command-line tool, upgrades and removal. A version tag additionally signs and notarizes both macOS bundles and prepares a **draft** GitHub release; it does not automatically publish a release. Windows and Linux bundles remain unsigned. Installer integration and upgrade tests remain product work. See the [macOS signing procedure](docs/release.md#macos-developer-id-signing) for credentials and non-publishing validation runs.

## Implementation approach

Follow the engine-first approach demonstrated by [ArtCraft / PhotoCraft](https://github.com/storytold/photocraft) and the study/build/compare workflow described by [Craft Anything](https://github.com/storytold/craft-anything): document reference behavior, implement a UI-independent Rust command engine, build a thin Rust desktop UI, and verify both behavior and appearance against repeatable scenarios.

The workspace reuses PhotoCraft's Cargo-environment helper and adapts its dependency-layer checker under the MIT option of its dual license. Workspace organization, shared commands, and packaging conventions also draw on the ArtCraft ecosystem. [The reuse inventory](docs/artcraft-reuse.md) records exact upstream commits, files, modifications, and license notices. ArtCraft branding and application assets are not used.

egui/eframe is the initial GUI toolkit. Native integration, broader format support, and reference fidelity still require the capability checks in the epic. Headless rendering tests do not establish native menus, accessibility, file associations, or complete drag-and-drop behavior. RAR reading, creation and editing go through the rars Rust crate, built from the `arcforge` branch of ArcForge's fork, stokaro/rars, with ArcForge's fixes, including repair from recovery records and rebuilding volumes from recovery volumes; official `rar` stays an optional, versioned fallback. See the [RAR provider decision](docs/decisions/rar-provider.md).

## License

ArcForge's original source has two licenses, by folder:

- The code that only the Windows and macOS applications use, in `crates/platform-macos`, `crates/platform-windows`, `crates/quicklook-macos`, `crates/spotlight-macos`, `crates/share-macos`, `crates/shortcuts-macos` and `crates/preview-windows`, is source-available under the [PolyForm Strict License 1.0.0](licenses/PolyForm-Strict-1.0.0.txt). You may read it, and build and use the applications with it for personal and other noncommercial purposes. Changing it, sharing copies, reusing it and any commercial use need written permission from Stokaro.
- Everything else, which includes the core, the command-line program, the shared interface and the Linux integration, is open source under the [MIT License](LICENSE).

The Windows and macOS applications contain code under both licenses. The command-line program and the Linux application contain ArcForge code under MIT only. Versions published before this change were released under MIT and stay under it. This summary helps you read the licenses; their texts are what applies. The [licensing decision](docs/decisions/licensing.md) has the reasons and the rules for new code.

Adapted ArtCraft source retains its MIT notices. Rust dependencies and embedded assets retain their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [licenses/](licenses/). No OpenZip application source is included.
