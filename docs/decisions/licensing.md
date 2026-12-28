# Decision: licenses by component

Status: owner-decided, 11 December 2026.

## Decision

| Component | License |
| --- | --- |
| `crates/platform-macos`, `crates/platform-windows`, `crates/quicklook-macos`, `crates/spotlight-macos`, `crates/store-macos`, `crates/share-macos`, `crates/shortcuts-macos`, `crates/preview-windows` | [PolyForm Strict 1.0.0](../../licenses/PolyForm-Strict-1.0.0.txt) |
| Everything else: the core, the Quantum decoder (`crates/quantum`), the ASAR library (`crates/asar`), the command-line program, `crates/platform-fs`, the shared interface (`crates/ui-egui`, `crates/form`, `crates/save-name`), `apps/arcforge`, the Linux crates, `xtask` and the scripts | [MIT](../../LICENSE) |

The core and the command-line program stay open source without limits. The
native parts of the Windows and macOS applications can be read, built and used
for noncommercial purposes, and not changed, shared or sold by others.

Only the code that nothing but Windows and macOS uses moves. The interface is
shared with Linux and stays under MIT, so a Linux distribution can build and
package ArcForge. Someone can also build an interface of their own for Windows
or macOS on the MIT parts; the owner accepted that.

## What it means for the packages

- The Windows and macOS packages contain code under both licenses, and both
  texts ship in them: `LICENSE` and `licenses/PolyForm-Strict-1.0.0.txt`.
  `NOTICE` says which folders are under which.
- `afc` and the Linux packages contain ArcForge code under MIT only.
- PolyForm Strict allows no commercial use and no sharing of copies. It applies
  to the free macOS build and to the Windows application. The paid editions
  need terms of their own for their buyers: macOS in
  [#641](https://github.com/stokaro/arcforge/issues/641), and Windows, where a
  paid edition is planned, in
  [#807](https://github.com/stokaro/arcforge/issues/807).
- What was published before this change stays under MIT.

## Rules for new code

- Code that Linux also uses goes into an MIT crate. Put only what belongs to
  Windows or macOS into the four crates.
- Nothing under MIT depends on the four crates, except the desktop program
  `apps/arcforge`, which starts the platform's shell. Nothing under MIT
  compiles one of their files either, with `#[path]` or an `include` macro.
- Calls to Windows and macOS that the core or the command-line program needs
  (files, the console, the credential store, free memory) go into
  `crates/platform-fs`.
- Adapted third-party source keeps its own license and notices in every folder.
- `cargo xtask layers` checks the license of each crate, its license file,
  these dependencies and the files an MIT crate compiles in.

The manifests say `LicenseRef-PolyForm-Strict-1.0.0`, because the SPDX list has
no identifier for this license.
