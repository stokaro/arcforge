# Decision: build variants of the desktop app

Status: the owner set the [four products](macos-distribution.md) on 11 December
2026. The selection and the first two variants are
[#633](https://github.com/stokaro/arcforge/issues/633), the free one is
[#784](https://github.com/stokaro/arcforge/issues/784).

| Variant | Product | State | What it leaves out |
| --- | --- | --- | --- |
| `full` (the default) | Local builds, Windows, Linux and the paid direct download for macOS | Built | Nothing |
| `app-store` | ArcForge in the Mac App Store, paid | Built, not yet usable: file access is [#634](https://github.com/stokaro/arcforge/issues/634) | Only what Apple's rules or the sandbox forbid, see [its capabilities](../mac-app-store-capabilities.md) |
| `free` | The macOS build on GitHub | Built | [The owner's list](macos-distribution.md#what-the-free-github-build-leaves-out), [in detail](#what-the-free-edition-has) |
| `unpacker-free` | ArcForge Unpacker Free in the Mac App Store | Planned, [#643](https://github.com/stokaro/arcforge/issues/643) | All but reading ZIP and TAR.GZ |

## One explicit input

```sh
cargo xtask package --target aarch64-apple-darwin --variant free
cargo xtask verify-package --target aarch64-apple-darwin --variant free
cargo xtask verify-dmg --target aarch64-apple-darwin --variant free
cargo xtask test --variant app-store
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

`unpacker-free` has its name, folder and places in the code, but `xtask` refuses
to build it and the core does not compile with its cfg. Without its limits it
would be the full application under another name. #643 removes that refusal
(`Variant::require_limits` and the `compile_error!` in
`crates/core/src/build_variant.rs`) when it implements the limits.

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

| What | Full | Free | App Store |
| --- | --- | --- | --- |
| Cargo output | The workspace's target folder | `free` inside it | `app-store` inside it |
| Packages | `dist/` | `dist-free/` | `dist-app-store/` |
| File name | `arcforge-{version}-{target}.zip` | `arcforge-{version}-{target}-free.zip` | `arcforge-{version}-{target}-app-store.zip` |
| Disk image | `arcforge-{version}-{target}-unsigned.dmg` | `arcforge-{version}-{target}-free-unsigned.dmg` | None |
| `variant` in `BUILD-INFO.json` | `full` | `free` | `app-store` |
| Text in each macOS executable | `arcforge-build-variant=full;` | `arcforge-build-variant=free;` | `arcforge-build-variant=app-store;` |
| About ArcForge | Name and version | Also "Free edition" | Also "Mac App Store edition" |
| Signed entitlements | None for the app and the CLI; the extension's [own](../../crates/quicklook-macos/ArcForgeQuickLook.entitlements) | As the full one | Exactly the files in [`release/app-store`](../../release/app-store) |

The three have the same bundle identifier, so macOS takes them for one
application: installing one replaces another. The full and the free one also
share their settings file.

Packaging reads the text back from every executable before it signs, and
`verify-package` does so again in the unpacked archive. Either one fails on
another variant, on an executable without the text and on one with the code of
two. `verify-package` also fails on another `BUILD-INFO.json`, other
entitlements, a file the variant does not have, and Developer ID evidence in an
App Store bundle. The release gate fails on an App Store package in its folder,
on an unsigned full edition for macOS and on a free one among signed packages.
`scripts/macos_sign.py sign` signs only the full variant with a Developer ID.

`BUILD-INFO.json` names the product and the variant, and the variant implies the
channel: each variant goes to its own one. A full macOS bundle for the direct
download also has `MACOS-SIGNING.json`, the evidence of its Developer ID
signature; one without that file is a development build.

## Where a difference belongs

The core and the CLI stay complete in every variant, except in the binary of
`unpacker-free`. A difference goes to one of these places:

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
- **What only one version of macOS refuses.** Not a variant. Always Open with
  ArcForge works in the sandbox on macOS 26 and not on macOS 15, so the App Store
  variant keeps it.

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

## What the free edition has

The owner's list names what is left out. This is what follows from it for each
part of the window, with the cases that the list leaves open:

| Part | In the free edition |
| --- | --- |
| New Archive | ZIP, TAR with its compressions, and one file as gzip, XZ and the other single-file streams. RAR and 7z are not in the type list. ArcForge protects and splits only RAR archives, so without RAR there is no choice of a password, volumes or recovery data, and the review does not mention encryption. |
| An open RAR or 7z | Read-only. The Information page of the inspector gives the reason, as for other read-only archives. Add, Delete, New Folder, Edit Comment, Save and Save As are off, as they are for those. |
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
| `arcforge-cli` | Complete. |
