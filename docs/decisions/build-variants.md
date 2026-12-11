# Decision: build variants of the desktop app

Status: the owner set the [four products](macos-distribution.md) on 11 December
2026. The selection and the first two variants are
[#633](https://github.com/stokaro/arcforge/issues/633).

| Variant | Product | State | What it leaves out |
| --- | --- | --- | --- |
| `full` (the default) | Local builds, Windows, Linux and the paid direct download for macOS | Built | Nothing |
| `app-store` | ArcForge in the Mac App Store, paid | Built. The system integrations are [#635](https://github.com/stokaro/arcforge/issues/635) | Only what Apple's rules or the sandbox forbid, see [its capabilities](../mac-app-store-capabilities.md) |
| `free` | The macOS build on GitHub | Planned, [#784](https://github.com/stokaro/arcforge/issues/784) | [The owner's list](macos-distribution.md#what-the-free-github-build-leaves-out) |
| `unpacker-free` | ArcForge Unpacker Free in the Mac App Store | Planned, [#643](https://github.com/stokaro/arcforge/issues/643) | All but reading ZIP and TAR.GZ |

## One explicit input

```sh
cargo xtask package --target aarch64-apple-darwin --variant app-store
cargo xtask verify-package --target aarch64-apple-darwin --variant app-store
cargo xtask test --variant app-store
```

`check`, `build`, `test`, `package` and `verify-package` take `--variant`.
Without it they build the full variant. Nothing else selects one: not a
credential, the current directory, a receipt or the state of the machine. Other
commands deliver the full variant only and refuse the option.

The two planned variants have their names, folders and places in the code, but
`xtask` refuses to build them and the core does not compile with their cfg.
Without their limits each would be the full application under another name. #784
and #643 remove that refusal (`Variant::require_limits` and the `compile_error!`
in `crates/core/src/build_variant.rs`) when they implement the limits.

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

| What | Full | App Store |
| --- | --- | --- |
| Cargo output | The workspace's target folder | `app-store` inside it |
| Packages | `dist/` | `dist-app-store/` |
| File name | `arcforge-{version}-{target}.zip` | `arcforge-{version}-{target}-app-store.zip` |
| `variant` in `BUILD-INFO.json` | `full` | `app-store` |
| Text in each macOS executable | `arcforge-build-variant=full;` | `arcforge-build-variant=app-store;` |
| Signed entitlements | None for the app and the CLI; the extension's [own](../../crates/quicklook-macos/ArcForgeQuickLook.entitlements) | Exactly the files in [`release/app-store`](../../release/app-store) |

Packaging reads the text back from every executable before it signs, and
`verify-package` does so again in the unpacked archive. Either one fails on
another variant, on an executable without the text and on one with the code of
two. `verify-package` also fails on another `BUILD-INFO.json`, other
entitlements, a file the variant does not have, and Developer ID evidence in an
App Store bundle. The release gate reads `dist/` and fails on an App Store
package in it. `scripts/macos_sign.py sign` refuses to sign that variant with a
Developer ID.

`BUILD-INFO.json` names the product and the variant, and the variant implies the
channel: each variant goes to its own one. A full macOS bundle for the direct
download also has `MACOS-SIGNING.json`, the evidence of its Developer ID
signature; one without that file is a development build.

## Where a difference belongs

The core and the CLI stay complete in every variant, except in the binary of
`unpacker-free`. A difference goes to one of these places:

- **What the window offers.** One capability set, next to `BuildVariant` in
  `crates/core`, which the workspace asks. It does not exist yet: the App Store
  variant has every command of the window, so #784 adds the set with its first
  members. A command that is not in the set has no menu item, toolbar button,
  shortcut or drop route, and is not shown disabled. Keep the variant in a field
  of the workspace, so one test run can ask for each of them. Do not spread
  `cfg` over the interface.
- **Code that must be absent.** A `cfg` on the module or on the dependency. The
  Quick Look extension does this: its App Store build has no code that opens
  ArcForge ([`no_open_in_app.rs`](../../crates/quicklook-macos/src/macos/no_open_in_app.rs)).
- **Identity, files and signature.** `xtask/src/variant.rs`, the methods of
  `Target` and the entitlements.
- **What only one version of macOS refuses.** Not a variant. Always Open with
  ArcForge works in the sandbox on macOS 26 and not on macOS 15, so the App Store
  variant keeps it.
- **What the sandbox takes from a part of a command.** A method of `BuildVariant`
  with the reason. `runs_programs` leaves the program step out of the presets of
  the sandboxed editions; everything else of a preset stays. `is_sandboxed` turns
  on the [questions for file access](../architecture.md#file-access-in-the-app-sandbox).

The two types with the variants are `BuildVariant` in
`crates/core/src/build_variant.rs` and `Variant` in `xtask/src/variant.rs`. Their
matches name all four, so each place has an answer for each variant.

Code for a variant goes to `crates/core`, `crates/ui-egui` or `xtask`, and to a
platform crate only when it calls that system.
