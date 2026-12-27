# Decision: build variants of the desktop app

Status: the owner set the [four products](macos-distribution.md) on 11 December
2026. The selection and the first two variants are
[#633](https://github.com/stokaro/arcforge/issues/633), the free one is
[#784](https://github.com/stokaro/arcforge/issues/784), ArcForge Unpacker Free is
[#643](https://github.com/stokaro/arcforge/issues/643).

| Variant | Product | State | What it leaves out |
| --- | --- | --- | --- |
| `full` (the default) | Local builds, Windows, Linux and the paid direct download for macOS | Built | Nothing |
| `app-store` | ArcForge in the Mac App Store, paid | Development packages and native App Sandbox workflows verified. Signed candidate acceptance is in [#639](https://github.com/stokaro/arcforge/issues/639). | Only what Apple's rules or the sandbox forbid, see [its capabilities](../mac-app-store-capabilities.md) |
| `free` | The macOS build on GitHub | Built | [The owner's list](macos-distribution.md#what-the-free-github-build-leaves-out), [in detail](#what-the-free-edition-has) |
| `unpacker-free` | ArcForge Unpacker Free in the Mac App Store, free | Development packages and native ZIP and TAR.GZ workflows verified. Signed candidate acceptance is in [#643](https://github.com/stokaro/arcforge/issues/643). | All but opening and extracting ZIP and TAR in gzip, [in detail](../unpacker-free.md); [how](#arcforge-unpacker-free) |

## One explicit input

```sh
cargo xtask package --target aarch64-apple-darwin --variant free
cargo xtask verify-package --target aarch64-apple-darwin --variant free
cargo xtask verify-dmg --target aarch64-apple-darwin --variant free
cargo xtask test --variant app-store
cargo xtask package --target aarch64-apple-darwin --variant unpacker-free
```

`check`, `build`, `test`, `package`, `verify-package`, `verify-dmg` and
`bench-package` take `--variant`. Without it they use the full variant. Nothing
else selects one: not a credential, the current directory, a receipt or the state
of the machine. Other commands refuse the option. All variants but the full one
exist only for macOS; `xtask` refuses them for another target, and the core does
not compile with their cfg there.

`verify-release` has no choice to make. A complete set of packages without
Developer ID signatures has the free edition for macOS, and a signed set has the
full one.

`check`, `build` and `test` compile the whole workspace, except for
`unpacker-free`; [its section](#arcforge-unpacker-free) says what they compile
there.

## A compiler cfg, not a Cargo feature

`--variant app-store` compiles every crate with
`--cfg arcforge_variant="app-store"`.

A Cargo feature was rejected. Features only add, and Cargo unites them over the
workspace. `cargo xtask check`, `build` and `test`, the boundary check and the
license inventory all run with `--all-features`: they would compile the App
Store variant each time, and nothing would check the full one.

A cfg from a build script was rejected because it reaches only the package of
that script. A crate without the script would be compiled as the full variant in
an App Store bundle.

A cfg in the compiler flags reaches the whole dependency graph and is off unless
someone sets it. Cargo keeps it in the fingerprint of each crate, so a change of
variant recompiles even in a shared folder. It also works in
`[target.'cfg(…)'.dependencies]`: a variant can drop a dependency, which #643
needs for the providers it must not contain. The check-cfg lists in the two
`[lints]` tables name the four variants, so a misspelled one is a warning, and
an error in the checks.

The price is a second build of all dependencies, about as large as the first.

`xtask` adds the cfg to the caller's `RUSTFLAGS` and refuses flags that already
name `arcforge_variant`, because they would select a variant behind the option.

## What keeps the variants apart

| What | Full | Free | App Store | Unpacker Free |
| --- | --- | --- | --- | --- |
| Cargo output | The workspace's target folder | `free` inside it | `app-store` inside it | `unpacker-free` inside it |
| Packages | `dist/` | `dist-free/` | `dist-app-store/` | `dist-unpacker-free/` |
| File name | `arcforge-{version}-{target}.zip` | `arcforge-{version}-{target}-free.zip` | `arcforge-{version}-{target}-app-store.zip` | `arcforge-{version}-{target}-unpacker-free.zip` |
| Disk image | `arcforge-{version}-{target}-unsigned.dmg` | `arcforge-{version}-{target}-free-unsigned.dmg` | None | None |
| `variant` in `BUILD-INFO.json` | `full` | `free` | `app-store` | `unpacker-free` |
| `channel` in `BUILD-INFO.json` | `direct-download` on macOS, `github-release` on Windows and Linux | `github-release` | `mac-app-store` | `mac-app-store` |
| Text in each macOS executable | `arcforge-build-variant=full;` | `arcforge-build-variant=free;` | `arcforge-build-variant=app-store;` | `arcforge-build-variant=unpacker-free;` |
| Application | ArcForge.app, `com.stokaro.arcforge` | The same | The same | ArcForge Unpacker Free.app, `com.stokaro.arcforge.unpacker`, its own icon |
| In the bundle | The app, `afc` beside it and inside it, the Quick Look extension, the Spotlight importer, the Share extension, the Shortcuts actions | As the full one | The app and its Quick Look extension | The app alone |
| About | Name and version | Also "Free edition" | Also "Mac App Store edition" | Name and version |
| Signed entitlements | [Developer ID entitlements](../../release/developer-id) give the application and Quick Look extension their shared App Group. Ad-hoc development bundles use the Free entitlements. The Share extension has its [sandbox entitlement](../../crates/share-macos/ArcForgeShare.entitlements) in every signature, and the Shortcuts actions [theirs](../../crates/shortcuts-macos/ArcForgeShortcuts.entitlements). | The extension's [sandbox entitlements](../../crates/quicklook-macos/ArcForgeQuickLook.entitlements), and those of the Share extension and the Shortcuts actions | Exactly the files in [`release/app-store`](../../release/app-store) | The App Store application's [`ArcForgeUnpackerFree.entitlements`](../../release/app-store/ArcForgeUnpackerFree.entitlements) |
| Folder of settings and cached files | `ArcForge` | `ArcForge` | `ArcForge`, in the container | `ArcForge Unpacker Free`, in its own container |

The first three have the same bundle identifier, so macOS takes them for one
application: installing one replaces another. The full and the free one also
share their settings file. ArcForge Unpacker Free is another application with
its own container, so it is installed beside any of them.

Packaging reads the text back from every executable before it signs, and
`verify-package` does so again in the unpacked archive. Either one fails on
another variant, on an executable without the text and on one with the code of
two. `verify-package` also fails on another `BUILD-INFO.json`, other
entitlements, a file the variant does not have, and Developer ID evidence in an
App Store bundle. The release gate fails on an App Store package in its folder,
on an unsigned full edition for macOS and on a free one among signed packages.
`scripts/macos_sign.py sign` signs only the full variant with a Developer ID.

`BUILD-INFO.json` records the product, variant, and intended distribution
channel. Package verification rejects a channel that disagrees with the
variant and target. A full macOS development bundle also names
`direct-download`. Its Developer ID signature and notarization require
separate evidence in `MACOS-SIGNING.json`.

The [macOS 15 ARM64 package replay](https://github.com/stokaro/arcforge/actions/runs/49134906473)
built the four development variants from the same clean source at `185a89c57`.
For each ZIP, `verify-package` checked the variant, executable markers,
entitlements, and bundle contents. The replay also read the two copies of
`BUILD-INFO.json` in the ZIP and checked that they agree on the channel in the
table above. The Store editions used their ad hoc development profiles as in
the [earlier bundle and entitlement checks](https://github.com/stokaro/arcforge/actions/runs/49122798113).

## Where a difference belongs

The core and the CLI stay complete in every variant except `unpacker-free`, which
has no CLI and a core with two readers. A difference goes to one of these places:

- **What the window offers.** One capability set, `EditionFeature`, next to
  `BuildVariant` in `crates/core`. `crates/ui-egui/src/edition.rs` says which
  feature each command belongs to, and the workspace asks where it makes a
  command. A command that an edition leaves out has no menu item, toolbar button,
  shortcut or drop route, and is not shown disabled. The worker asks once more
  before it runs a job. The variant is a field of the workspace, so one test run
  asks for each of them. Do not spread `cfg` over the interface.
- **Code that must be absent.** A `cfg` on the module or on the dependency. The
  Quick Look extension does this: its App Store build has no code that opens
  ArcForge ([`no_open_in_app.rs`](../../crates/quicklook-macos/src/macos/no_open_in_app.rs)).
- **Identity, files and signature.** `xtask/src/variant.rs`, the methods of
  `Target` and the entitlements.
- **Where updates and code come from.** `BuildVariant::may_update_itself` and
  `BuildVariant::may_load_outside_code` are false in the two store editions,
  because App Review lets only the Mac App Store update them and forbids code
  added later. A future updater (#100) or plugin host (#114) asks them, so the
  full and free variants keep both; packaging refuses updater keys, network
  entitlements and extra bundles in the store packages
  ([details](../mac-app-store-capabilities.md#updates-and-code-from-outside)).
- **Platform permissions.** Always Open with ArcForge keeps the system consent
  flow. If Launch Services refuses the change inside the sandbox, Formats shows
  how to use Finder's Get Info and Change All. The [native evidence](../mac-app-store-capabilities.md#macos-integration)
  covers the macOS 26 consent and macOS 15 denial paths.

The two types with the variants are `BuildVariant` in
`crates/core/src/build_variant.rs` and `Variant` in `xtask/src/variant.rs`. Their
matches name all four, so each place has an answer for each variant.

Code for a variant goes to `crates/core`, `crates/ui-egui` or `xtask`, and to a
platform crate only when it calls that system. The macOS shell does not know the
variants: the application gives it the name of the edition and the answer for each
command (`arcforge_platform_macos::Edition`).

The table in `crates/ui-egui/src/tests/commands.rs` has every command of the
window with its place in the menus and the editions that have it. The compiler
refuses the table without a new command, and the test fails when the editions in
it differ from what `edition.rs` says.

## ArcForge Unpacker Free

The owner decided on 11 December 2026 that it goes to the store with the paid
application, and that it opens and extracts unencrypted ZIP and TAR in gzip, with
read-only browsing and previews, and nothing else. What it leaves out must not be
in its binary. [What it opens and leaves out](../unpacker-free.md) is the user's
side; this is how the build does it.

| Part | How it is left out |
| --- | --- |
| RAR and 7-Zip providers, bzip2, xz, LZMA and Zstandard codecs | `[target.'cfg(not(arcforge_variant = "unpacker-free"))'.dependencies]` in `crates/core/Cargo.toml`. The modules that use them are swapped for files named `absent.rs` with the same types and no code, through `#[cfg_attr(arcforge_variant = "unpacker-free", path = …)]`. The registry registers neither provider, and `StreamFormat::ALL` has gzip alone. |
| Archive encryption | `aes`, `hmac`, `sha1` and the other ciphers come only with the providers above; the `zip` crate is compiled without `aes-crypto`. Its reader would still link the ZipCrypto cipher, so ArcForge decodes the Stored and Deflate data of an entry itself (`provider/entry_data.rs`), in every variant, and uses the crate only for the metadata. The PDF preview uses `uturis-pdf` without its feature `encryption`, so it has no ciphers and refuses an encrypted PDF. The registry refuses an encrypted ZIP before it lists it. `credentials::system_store()` has no Keychain. |
| Previews of TIFF pictures | `uturis-picture` is built without its features `tiff-lzma` and `tiff-zstd`. A TIFF with one of these compressions is not shown, and the preview says so. `crates/ui-egui/Cargo.toml` turns these features and `encryption` on for all other editions. |
| Formats through another route | Detection keeps only the ZIP readers and a TAR archive's payload, so Open As, a nested archive and a renamed file reach the same two. A TAR without gzip and a gzip file without TAR are refused with the reason. |
| Writers | The operations that create, change, convert or recover archives begin with `capabilities::require_creating()` or `require_editing()`. `BuildVariant::CURRENT` is a constant, so in this edition each returns an error at its first line, and the compiler leaves out what follows and every function only that code calls. `crates/core/src/lib.rs` allows the dead code this leaves. |
| Commands | `EditionFeature::Creating`, `Editing` and `Passwords` are not in the edition, and `crates/ui-egui/src/edition.rs` maps each command to one. Outside the tests the workspace asks `BuildVariant::CURRENT`, a constant again, so the guards at the start of the interface's writing paths leave their code out too. Help has Create Archives with ArcForge, which opens [the documentation](../unpacker-free.md). |
| CLI and Quick Look extension | The release target packages the application alone. `Variant::has_quick_look_extension` controls the extension. The CLI creates and changes archives, and the extension previews a wider set of formats. |

`cargo xtask build --variant unpacker-free` builds the application. `test` runs
the core's tests of the edition (`crates/core/tests/unpacker.rs`), the
interface's (`crates/ui-egui/src/tests/unpacker.rs`), and the tests of the macOS
shell and of the application; `check` runs Clippy on the same. The other tests of
the core and the interface create and change archives in every format; they run
in the full variant, where the interface's tests also ask each edition.

`cargo xtask package --variant unpacker-free` and `verify-package` fail when the
application's dependency graph has one of the excluded packages
(`xtask/src/release/exclusions.rs`) or when its executable names one of them, the
ZIP writer or cipher, or a cipher of the PDF reader, in a symbol or a source path. The brotli decoder stays:
the PDF preview links it for character maps.

## What the free edition has

The owner's list names what is left out. This is what follows from it for each
part of the window, with the cases that the list leaves open:

| Part | In the free edition |
| --- | --- |
| New Archive | ZIP, TAR with its compressions, and one file as gzip, XZ and the other single-file streams. RAR, 7z, CAB and WIM are not in the list of formats. **As small as possible** is a TAR with XZ, and **A backup that can be repaired** is off and says why. There is no page Parts, and the page Protection says that this edition writes archives without a password. |
| An open RAR, 7z, WIM or ASAR | Read-only. The Information page of the inspector gives the reason, as for other read-only archives. Add, Delete, New Folder, Edit Comment, Save and Save As are off, as they are for those. |
| An archive in several files | Opens from any of its files, and tests and extracts, in every format, RAR too. It is read-only, also a ZIP or TAR that the edition changes as one file. |
| An open ZIP or TAR | Files and folders are added, also by a drop and by Paste, and deleted, with Undo, Redo, Save and Save As. Edit Comment, Filename Encoding, Convert Filenames to UTF-8 and Portable Cleanup stay. None of them is on the list: they store the names that the files have in another way, or remove files that another system does not need. |
| New Folder | Stays, and the folder's name can be typed when it is created, as one step with it. Later it cannot be changed. |
| Moving entries | Left out with renaming: Cut and Paste of entries, and a drag inside the archive. Copying with Option held stays, because it adds an entry. Edit > Cut stays for text fields. |
| The archive's own file | File > Rename…, Move To… and Move to Trash stay. They change nothing inside an archive. |
| Opening a file in another application | Stays, with the choice of an application for each type, which is called Preferred App instead of Preferred Editor. ArcForge does not take over what that application saves. A temporary copy that changed is still offered before it is deleted, so that work is not lost. |
| Repair Archive and Rebuild Volumes | Stay, also for RAR: they recover what a damaged archive has. |
| Passwords | An encrypted archive opens with its password, and the password can be remembered. |
| Settings | No Filters and no Presets page. A default preset is ignored, so New Archive starts with ZIP. Formats says "not in this edition" where the full edition creates or changes a format. |
| Files left by the full edition | The settings are the same file. The free edition does not change the saved presets, filters, default preset or choices of its missing parts, and Reset Settings keeps the presets and filters. Recovery after a crash only moves a finished or temporary file that it finds and writes no archive, so it is the same. |
| Toolbar | The same buttons. None of them is for something on the list, so a layout saved by either edition fits the other. |
| `afc` | Complete. |
