# Development

## Toolchain and prerequisites

The macOS UI tests use `python3` from the developer tools to create
[workspace fixtures](verification/macos-workspace.md) and read back ZIPs.
These checks use the Python standard library.

Use the pinned **Rust 1.100.1** toolchain from `rust-toolchain.toml`. Commit `Cargo.lock` and use locked dependencies for repeatable local and CI builds. Install the native linker, SDK, and desktop development libraries required by the target platform; these are separate from the Rust toolchain.

`cargo xtask verify-library` builds C programs against the [C library](library.md) package: it needs the platform's C compiler (Visual Studio's MSVC tools on Windows, the Xcode command-line tools on macOS, GCC or Clang on Linux) and, on Linux, `pkg-config`.

Windows packages also need the .NET 8 SDK or later, which runs the pinned WiX 5.0.2 that builds the MSI; see [Windows installer](release.md#windows-installer). Building and testing without packaging does not need it.

Linux desktop builds need the window-system development dependencies used by egui/eframe. The GTK alert helper, `arcforge-alert-gtk`, also needs GTK 4 and libadwaita 1.2 or later with their development files (`libgtk-4-dev` and `libadwaita-1-dev` on Debian and Ubuntu). The CLI and core can be developed without launching a desktop session. CI defines the packages installed for its tested Linux environment; keep that list synchronized with changes to the UI backend.

For a headless FreeBSD 15.1 amd64 build, see the [guest prerequisites,
filesystem limits and replay commands](freebsd.md).

### Linux native file panels at runtime

The Linux desktop services workflow runs the platform tests in nested GNOME
and Plasma sessions on disposable runners. It reads the color scheme through
the Settings portal, sends a notification and dismisses a real file chooser
after AT-SPI sees it. Both sessions use GNOME Keyring as their Secret Service.
The test writes, reads and deletes a synthetic item in an isolated collection.
This covers the common D-Bus client on Plasma. It leaves KWallet-specific
prompts and appearance to the manual desktop checks.

The portable Linux build first uses the session's XDG FileChooser portal. A GNOME, GTK, or KDE backend supplies its native Open, Save, and folder panels. If the portal request fails, the bundled GTK helper opens an owned file chooser. The X11 window ID or exported Wayland surface stays valid until the chooser closes. Dismissing a portal dialog ends the request. A save with file types, such as New Archive's, talks to the portal over D-Bus directly: it starts a portal that D-Bus starts on demand before the request, so the first save after login uses the portal too, and any answer ends the request, including one ArcForge cannot read, which is reported as an error rather than followed by a second chooser.

A development build without the GTK helper can still use the desktop FileChooser portal. When `zenity` is executable on the application's `PATH`, the development build uses pinned `rfd` 0.18.0, which tries the portal and falls back to Zenity. When the portal is unavailable and neither fallback is installed, ArcForge reports the chooser failure and keeps the open archive and selection.

The GTK portal under nested Mutter and the KDE portal under nested Plasma 6.3 kept the Open dialog above ArcForge and restored archive-list keyboard focus after dismissal. When a separate container denied the portal request, the Zenity fallback opened but could drop behind the workspace. [Wayland file chooser evidence](../screenshots/linux-file-chooser/README.md)

**Open by Path** uses a separate GTK or KDE input dialog because the
FileChooser portal provides file selection. The owner sends the current
draft over the helper's private input pipe and keeps the pipe and parent
handle alive through Open or Cancel. An untouched draft retains its exact
native path bytes. A helper that cannot present an owned prompt allows
ArcForge to use the next compatible helper or its workspace path form.

The portable Linux bundle installs `arcforge-alert-gtk` next to the `arcforge` executable. It shows an owned libadwaita message dialog with GNOME button order and styles. The presenter supplies the window as `x11:WINDOW` under X11 or exports an `xdg-foreign` handle via ashpd under Wayland. A development build finds the GTK helper next to its executable or at `ARCFORGE_ALERT_GTK`. The helper also displays owned extraction progress. ArcForge sends the latest sample over a private pipe, receives the user's action on the response pipe, and closes the input pipe to dismiss the window. The desktop portal handles file panels separately.

A report's details (the damaged entries, or the technical reason a file did not open) sit under a collapsed **Details** expander, as under See details on Windows.

A ZIP Save confirmation that can expire requires an alert helper installed
beside ArcForge. The application keeps one pipe open for that dialog. Closing
the pipe tells the GTK or Qt helper to choose Cancel in its event loop.
`ARCFORGE_ALERT_GTK` selects the helper for ordinary alerts.
When the helper is unavailable, ArcForge keeps the edits staged and reports
that it could not open the review.

Under KDE Plasma (`KDE` in `XDG_CURRENT_DESKTOP`), ArcForge first tries the [optional Qt companion](../crates/platform-linux/README.md#plasma-document-alerts). Without it, KDialog can show the questions it supports on X11 and on Wayland with KDE Gear 24.02 or later. These include the Save/Don't Save/Cancel question with Save as the default. The GTK route handles the cases KDialog cannot express, including Cancel as the default for Discard and Revert and Details alongside separate report actions. See the [design reference](reference/betterzip-6.md) for platform evidence and limits.

The GTK helper needs the GTK 4 and libadwaita runtime libraries (`libgtk-4-1` and `libadwaita-1-0`). When it is missing or cannot start, the alert falls back to `zenity`, which asks the same question without the button styles. zenity 3 is made modal to the ArcForge window with `--attach` under X11; zenity 4 has no option for a parent, so its question is a window of its own. zenity runs in the C.UTF-8 locale when the session has none. A locale the C library does not have, such as an `en_US.UTF-8` that was never generated, leaves GTK in the C locale, where zenity 3 and 4 refuse every option with text beyond ASCII and exit with 255 before showing anything (#238). When zenity refuses an option it is therefore asked again without `--attach`, for a build that lacks it, and only then in C.UTF-8, so the user's own locale is kept wherever zenity works in it. Verified on Debian 12 (zenity 3.44.0) and Debian 13 (zenity 4.1.90) under Xvfb, where the extraction question answered Extract, Review Metadata… and Cancel through the keyboard. When no supported program can present the alert, ArcForge keeps the archive or window open and reports the failure. Repeating the same action (closing the window again, for example) then discards the staged edits; any new edit in between makes ArcForge try to ask again.

The GTK X11 path is verified in CI under Xvfb with Openbox. The capture checks the modal state, dialog window type, and transient parent. Plasma has a separate [native capture record](../screenshots/kde-alerts/README.md).

On Windows, document alerts use the system TaskDialog with **Save**, **Don't
Save** and **Cancel** labels. The desktop and UI-test build scripts embed the
Common Controls v6 dependency for both supported MSVC targets. Escape and the
window close button cancel the transition and keep the staged edits.

Install/configure these through the distribution's desktop packages; the portable development archive does not supply a session bus, portal services, GTK 4, libadwaita or `zenity`. A portal backend that only implements another interface, such as Secret, is insufficient. The [pinned upstream runtime requirements](https://docs.rs/rfd/0.18.0/rfd/#xdg-desktop-portal-backend) describe the backend choices.

The current picker API can return `None` both for user cancellation and for backend failure. ArcForge preserves the existing document in either case and currently has no separate picker-backend error message; with neither backend usable, Open can appear to do nothing. Do not classify that as a successful cancellation test. Verify an actual file/folder panel in the application's desktop session; a successful build or rendered eframe window alone does not verify this integration.

Opening an archive member in the system's default application uses the `gio` executable, provided by `libglib2.0-bin` on Debian and Ubuntu. The desktop session needs an app registered for the file's type.

## Shared build interface

Run commands from the repository root:

```sh
cargo xtask check
cargo xtask layers
cargo xtask notices
cargo xtask skills
cargo xtask rars-pin
cargo xtask forks
cargo xtask build
cargo xtask test
cargo xtask build --release
cargo xtask package --release
cargo xtask package-universal
cargo xtask ci-matrix
cargo xtask verify-package --target x86_64-unknown-linux-gnu
cargo xtask gui-capture --directory target/native-gui/local-review
cargo xtask type-capture --directory target/native-type/local-review
```

`xtask` finds the Cargo workspace from the directory where you start it. A binary reused through a shared `CARGO_TARGET_DIR` checks the current checkout, including when you start it from a workspace subdirectory.

`check` is the standard local gate: formatting, scoped skills, dependency boundaries, license notices, tested baselines, Clippy, tests, and builds. `layers`, `notices`, `skills`, and `baselines` run their respective checks alone; `layers` also checks the [license of each crate](decisions/licensing.md). `skills-sync` regenerates Claude entry points from canonical repository skills; see [skill maintenance](agent-skills.md). `baselines` validates [`release/tested-baselines.json`](../release/tested-baselines.json), the systems, desktop sessions, scales and evidence for each release target, against the target manifest and the repository files it cites, and requires the generated [tested baselines page](verification/tested-baselines.md) to match; `baselines-sync` regenerates that page after an edit. `rars-pin` checks the rars commit ArcForge pins: both manifests and lockfiles name the same commit of the `arcforge` branch of stokaro/rars, the commit is on that branch, and the [rars reference](reference/rars.md) names it and its upstream base. It fetches the branches, so it needs Git and network access and `check` does not run it. Run it after changing the pin; see [syncing with upstream](reference/rars.md#syncing-with-upstream). `forks` lists the changed copies of other crates that are behind upstream ([rules](#keeping-forks-current)); it needs network access too. `advisories` looks for [security notices](#security-notices) about the locked dependencies, with network access and `cargo-deny`. `build`, `test`, and `package` use the shared Rust orchestration rather than requiring a particular shell. Target/profile options affect Cargo build/test steps, not source-only checks. Packaging always builds the release profile; supplying `--release` to `package` is optional. `library-header` writes `crates/ffi/include/arcforge.h` with cbindgen after a change to the C library; `check` fails while the header is out of date. `verify-library` builds and runs a C and a Rust program against a packaged [C library](library.md). `ci-matrix`, `verify-package`, `verify-library`, and `verify-release` share the [target manifest and release contract](release.md); see `cargo xtask --help` for their options. The target and profile can be supplied explicitly:

```sh
cargo xtask build --target x86_64-unknown-linux-gnu --release
cargo xtask test --target x86_64-unknown-linux-gnu --release
cargo xtask package --target x86_64-unknown-linux-gnu --release
```

`--variant free` builds, tests or packages the free edition for macOS, `--variant app-store` the sandboxed Mac App Store application, and `--variant unpacker-free` ArcForge Unpacker, instead of the full one; see [build variants](decisions/build-variants.md). ArcForge Unpacker compiles only the application and its crates, and runs only the tests written for it ([why](decisions/build-variants.md#arcforge-unpacker)). The tests of the workspace cover the free edition in an ordinary run too, because the edition is a field of the workspace.

Each variant compiles all dependencies again, into a folder of its name inside the target folder. Do not start the packaged App Store application on your own Mac: macOS creates a sandbox container for it in your Library, and it shares the bundle ID with the full application. `cargo xtask check --variant app-store` compiles and tests the whole workspace as that variant. After a change to code that asks for the variant, the three packages that do so are enough:

```sh
RUSTFLAGS='--cfg arcforge_variant="app-store"' CARGO_TARGET_DIR=target/app-store \
  cargo test --locked -p arcforge-core -p arcforge-ui-egui -p arcforge-quicklook-macos
```

A target triple alone does not install a linker, SDK, emulator, or runner. Use a compatible native environment for executing tests and packaging OS-specific applications. Cross-compilation and native smoke testing are separate results.

For focused iteration, run the affected Rust package directly with Cargo's `--locked` option. Use the shared checks before opening a PR so dependency-boundary and formatting regressions are caught as well.

## Run the application

```sh
cargo run --locked -p arcforge
cargo run --locked -p arcforge -- example.zip
cargo run --locked -p arcforge-cli -- --help
cargo run --locked -p arcforge-cli -- commands --json
cargo run --locked -p arcforge-cli -- doctor --json
cargo run --locked -p arcforge-cli -- list example.zip --json
cargo run --locked -p arcforge-cli -- info example.zip --json
cargo run --locked -p arcforge-cli -- preview example.zip --entry 0 --json
cargo run --locked -p arcforge-cli -- extract example.zip --output new-output --json
cargo run --locked -p arcforge-cli -- export listing example.zip --format csv --output listing.csv --json
cargo run --locked -p arcforge-cli -- names preview legacy.zip --filename-encoding cp850 --json
cargo run --locked -p arcforge-cli -- names export-profile legacy.zip --filename-encoding cp850 --output decisions.json --json
cargo run --locked -p arcforge-cli -- names convert legacy.zip --filename-profile decisions.json --comment-encoding cp850 --dry-run --json
```

The desktop opens a ZIP/ZIP64 browser with selected/all extraction into a new or existing folder. It accepts one native path at startup, a selection in the native Open panel, or a file drop; use `-- PATH` for a startup path beginning with a dash. On macOS it also opens the files Finder, the Dock, `open -a` and `NSWorkspace` send as an open-documents event, at launch and while it runs ([policy](zip-browser.md#opening-files-from-the-system)). Search, filename interpretation, archive reads, preview preparation and listing export run on a bounded worker outside the UI thread. The CLI implements `version`, `commands`, `doctor`, `list`, `info`, bounded `preview`, `extract`, `delete`, `rename`, `test`, `hash` and `export listing` through the shared core. `doctor` reports compiled capabilities without probing the machine or opening an archive. Planned commands still return explicit not-implemented errors. See [the ZIP contract](zip-browser.md) for limits, filename options, metadata revisions, and unsupported cases, and [archive listings](archive-listings.md) for export scopes and formats.

## Primary target matrix

Filename decisions, explicit profiles and UTF-8-copy conversion use the shared core. The [workflow verification manifest](filename-workflow-verification.md) records focused commands, exact fixture coverage, independent Python ZIP checks and native keyboard/system-panel scenes. CI runs the core/CLI/UI corpus on six targets and a separate bounded **ZIP filename interoperability** job. The latter retains actual tool versions, argv, locale settings, hashes and results; no generated large archives are committed.

| OS | x86-64 | ARM64 |
| --- | --- | --- |
| macOS | `x86_64-apple-darwin` | `aarch64-apple-darwin` |
| Windows | `x86_64-pc-windows-msvc` | `aarch64-pc-windows-msvc` |
| Linux | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` |

[`release/targets.json`](../release/targets.json) defines the native CI matrix and package layouts. Treat a target as verified only after its job has run successfully. A Linux local build does not validate macOS application startup or Windows integration.

## Development packages

The packager creates **unsigned portable development bundles by default**, containing the desktop application and CLI with applicable license notices. Trusted macOS release runs add `--sign-macos` for Developer ID signing and notarization:

- macOS: a ZIP containing `ArcForge.app` and the headless CLI.
- Windows: a ZIP containing the executables, and an MSI installer built from the same files.
- Linux: a `.tar.gz` containing the executables, with the GTK alert helper next to `arcforge`.

Each bundle includes the repository documentation and applicable source-reuse notices, with a SHA-256 sidecar for the final artifact. These bundles are for development testing. macOS builds also produce an unsigned development DMG, checked by `cargo xtask verify-dmg` and a native install, upgrade and uninstall check ([release contract](release.md#macos-development-disk-image)). `cargo xtask package-universal` merges the two macOS bundles in `dist` into one for both architectures ([universal macOS bundle](release.md#universal-macos-bundle)); it needs a Mac and compiles nothing. The Windows MSI is checked by `cargo xtask verify-msi` through installation, upgrade, rollback and removal on each architecture ([installer lifecycle evidence](release.md#installer-lifecycle-evidence)); it is unsigned until #61. On native Ubuntu, `cargo xtask package-deb` derives a [development DEB](release.md#linux-development-deb) from the matching portable bundle. On native Fedora, `cargo xtask package-rpm` derives a [development RPM](release.md#linux-development-rpm). `cargo xtask package-appimage` assembles a [development AppImage](release.md#linux-development-appimage) from the matching portable bundle and the pinned runtime kit. Automatic updates and the signed DMG remain work in the epic. Ordinary development packaging requires no signing credentials. Tag releases require signed and notarized macOS bundles; the [signing procedure](release.md#macos-developer-id-signing) explains credential setup and non-publishing validation runs.

CI runs commands from the unpacked bundle and writes native evidence for its archive hash and source revision. A final job requires the complete six-target set of archives, checksums, and evidence, and on main and in a signed build the universal macOS bundle with evidence from an Apple silicon and an Intel Mac. Tag builds verify that set, attach only Windows/Linux files to a draft GitHub Release, and compare the downloaded public assets with the prepared files. macOS files remain a signed Actions handoff for the planned website channel; they are not public GitHub Release assets. The unsigned macOS bundles are the free edition, signed ad hoc ([editions](decisions/macos-distribution.md)). See [release verification](release.md) for the commands, separate build/public inventories, and limits of the evidence.

The desktop enables the default fonts in egui/eframe 0.38. The bundle includes the [dependency terms](../licenses/dependencies.md), [original source notices](../licenses/dependency-source-notices.md), and [font licenses/metadata](../licenses/fonts/README.md), alongside the direct-source reuse notices. `cargo xtask notices` checks their hashes against Cargo.lock and the workspace configuration; `check` and `package` run that gate too.

After dependencies or features change, follow [license bundle regeneration](../licenses/README.md): install the pinned cargo-about 0.9.3 maintainer tool, populate the locked Cargo cache, run `python3 scripts/update_dependency_licenses.py`, review the result, and run `cargo xtask notices`. Normal builds use the committed snapshot and do not require Python or cargo-about.

## Publishing on crates.io

Six crates go to crates.io (#878): `arcforge-platform-fs`,
`arcforge-quantum`, `arcforge-asar`, `arcforge-sfx`, `arcforge-core` and
`arcforge-cli`, whose program is `afc`, so `cargo install arcforge-cli`
installs it. Each carries ArcForge's `LICENSE` and a README; `arcforge-core`
also carries the notices of the code it adapts, in `THIRD_PARTY_NOTICES.md`
and `licenses/`. Cargo packages only a crate's own folder, so these are copies,
and the licensing check of `cargo xtask check` keeps them equal to the
repository's files.

Every other crate has `publish = false`. The desktop application and its
crates (`arcforge`, `arcforge-ui-egui`, `arcforge-form`,
`arcforge-save-name`, `arcforge-alert-gtk`, `arcforge-platform-linux`) need
the PolyForm Strict platform crates and a fork of winit from GitHub; the
PolyForm Strict crates are not open source ([licensing](decisions/licensing.md));
the library facade and the C library wait for a decision of their own
([library](decisions/library.md#not-on-cratesio-yet)); `xtask`, the
research crates and the fuzz target are tools. `cargo xtask crates-io`
refuses a new workspace crate that is neither in its list nor
`publish = false`.

### ArcForge's builds of other crates

crates.io takes only dependencies it has. When a crate is packaged, Cargo
drops a Git source, a vendored path and a `[patch.crates-io]` entry, and
the package names the registry's crate of the same name, without
ArcForge's changes. Four dependencies of the published crates carry such
changes, so the owner decided on 2026-12-18 and 2026-12-19 to publish
them under ArcForge's prefix, with their license, authors and upstream
links kept. The desktop-only patches (winit, eframe,
accesskit_macos, smithay-clipboard) and the crates of stokaro/uturis are not
reached.

| Package | Built from | Upstream | License | What upstream's crate lacks | Needed by |
| --- | --- | --- | --- | --- | --- |
| `arcforge-rars` 0.13.7+arcforge | Git, `arcforge` branch of stokaro/rars | rars 0.13.6 | Apache-2.0 | The fork's modifications ([inventory](reference/rars.md)) | core, CLI |
| `arcforge-zip` 9.10.1+arcforge | `vendor/zip` | zip 9.10.1 | MIT | `deflate-miniz-oxide`, `write::miniz_oxide_level` and bounded `EntryDeflater` workers ([notices](../THIRD_PARTY_NOTICES.md#zip-writer-source)) | core, CLI |
| `arcforge-lzma-rust2` 0.27.1+arcforge | `vendor/lzma-rust2` | lzma-rust2 0.27.0 | Apache-2.0 | `XzStream::set_dictionary_limit`, a start at a later block, several filters in a block of `XzStream`, stricter block headers, and inline length decoding on ARM64 ([notices](../THIRD_PARTY_NOTICES.md#xz-decoder-source)) | core, CLI |

The workspace dependency keeps its key and names the package, so the code
still says `rars`, `zip` and `lzma_rust2`:

```toml
rars = { package = "arcforge-rars", git = "https://github.com/stokaro/rars", rev = "<pinned commit>" }
zip = { package = "arcforge-zip", path = "vendor/zip", version = "=9.10.1", default-features = false }
```

The workspace builds from the Git commit or the vendored copy; a package
names the crates.io version, which must hold the same source. Each
vendored manifest names the package `arcforge-<name>`, a version with
`+arcforge`, `docs.rs/arcforge-<name>` as its documentation and
`/Cargo.toml.orig` among the excluded files (Cargo refuses that file name
in a package), and keeps its `[lib] name`. The two are outside the
workspace (its `exclude` list), so each is packaged from its own folder.

`Cargo.lock` lists the new names, so the places that look a crate up there
by name use them: the provider records in
`crates/core/src/archive/support/records.rs`, which `verify-release`
compares with `Cargo.lock`, `xtask/src/release/exclusions.rs` (which maps
each package to the library name its symbols carry), and the dependency
notices, where `scripts/update_dependency_licenses.py` keeps each fork's
own license instead of ArcForge's.

A fork change made after a version is published needs a new version
number: crates.io treats two versions that differ only after `+` as one.
The fork then takes the next patch version with `+arcforge`, and the
records and `RARS_VERSION` in `crates/core/src/archive/rar/mod.rs` follow.
`cargo xtask crates-io` compares each fork with the package that crates.io
has under its version and names the files that differ, or the commit for
`arcforge-rars`.

For ZIP creation, `arcforge-zip` 9.10.1+arcforge adds `EntryDeflater`,
`DeflatedEntry` and `ZipWriter::write_deflated`. 9.8.2+arcforge lacks these
APIs.

`arcforge-lzma-rust2` 0.27.0+arcforge adds `XzStream::resume`,
`set_stop_between_blocks` and `between_blocks`, which the core uses to start
at a later block, and keeps enough history for an LZMA2 chunk when the
dictionary is smaller than the chunk. 0.26.0+arcforge lacks these changes.
0.27.1+arcforge reads several filters in one XZ block and checks the block
headers as xz does. It is based on lzma-rust2 0.27.0 as well.

All three were published on 2026-12-25, before the 0.2.0 crates, and
`arcforge-lzma-rust2` 0.27.1+arcforge is not published yet. Until a new
fork version is on crates.io, `cargo xtask crates-io` says that the core and the
CLI wait for it, so run it again after the forks are published and before the
first crate of ArcForge.

### Security notices

`cargo xtask advisories` compares `Cargo.lock` with the notices of
[RustSec](https://rustsec.org). It needs network access and `cargo-deny`
0.22.3 (`cargo install cargo-deny --version 0.22.3 --locked`). CI runs it every
Monday and for each change of `Cargo.lock`
(`.github/workflows/advisories.yml`).

Update the crate that a notice names. If a dependency holds the old version,
look for a release of that dependency first. Only when there is none, add an
exception to `deny.toml`. It needs a reason, with what the notice means for
ArcForge, and the last day on which it counts, at most three months ahead.
After that day the check fails until someone looked again. Say in `[bans]` who
may still bring the old version, so that nothing else does.

### Keeping forks current

These rules cover every changed copy of another project's crate: the folders
of `vendor/`, and winit and rars, which come from forks on GitHub. They also
cover the copies of hayro in [stokaro/uturis](https://github.com/stokaro/uturis),
which are [updated there](reference/pdf-renderer.md#the-dependency).

`cargo xtask forks` compares each copy with the newest release on crates.io.
For Git dependencies it uses `package.metadata.arcforge.upstream-version`
when present. Set this to the actual upstream release when the fork needs
a higher patch number. Update it when moving to a new upstream base.
CI runs it every Monday (`.github/workflows/forks.yml`) and fails when one is
behind. A copy whose update needs its own work is listed in `PLANNED` in
`xtask/src/forks.rs` with its issue, and does not fail the run.

1. Take the new release as published, and put ArcForge's changes on top.
   `git merge-file` with the old release as the base does this file by file.
2. Drop a change that upstream now has, or has solved as well.
3. Number the copy like the release it is based on, with `+arcforge`. If
   ArcForge changes a copy that is already on crates.io, it takes the next
   patch version. When upstream has published that number too, update to that
   release instead, so that one number never stands for two sources.
4. Run upstream's own tests on the changed source. A published crate may lack
   their data; take it from upstream's repository at the same commit.
5. Update the version and commit in `THIRD_PARTY_NOTICES.md` and the copy's
   reference page, the provider records in `crates/core`, the dependency
   notices and `docs/formats.md`.

The forks in the table above must be current before a release on crates.io.
rars has [its own steps](reference/rars.md#syncing-with-upstream): a new
commit must not be slower or pack larger than the one before.

### Order and versions

All crates ArcForge publishes carry the workspace version, `0.x` until 1.0,
except `arcforge-asar`, which has [its own](#a-crate-with-its-own-version).
The workspace dependencies on them name it exactly (`version =
"=0.4.0-dev"`), so they are released together, and Cargo refuses a build
in which one of those versions differs from the crate's own. A version on
crates.io is permanent; a fix is a new version.

The application, its installers and `afc` take the same version, so `main`
keeps a `-dev` version and never names one that crates.io or a package
manager could take for a release. A release is one commit that only drops
`-dev` (for example `0.1.0`): it changes `[workspace.package] version` and
the `version` of the four `arcforge-*` dependencies in the root
`Cargo.toml` together, and `Cargo.lock`, the dependency notices and
`docs/formats.md` with them (`python3 scripts/update_dependency_licenses.py`
and `ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core --lib
format_support_page`). The crates are published from that commit, which
gets a tag (`crates-v0.1.0`); the next commit on `main` names the next
version with `-dev` (`0.2.0-dev`), so every later build sorts after the
release.

Publish in this order, each after the crates it needs:

1. The forks: `arcforge-rars` from stokaro/rars, then `arcforge-lzma-rust2`
   and `arcforge-zip`.
2. `arcforge-platform-fs`, `arcforge-quantum` and `arcforge-asar`, which need
   nothing of ArcForge's. `arcforge-asar` only if crates.io does not have its
   version yet.
3. `arcforge-sfx`.
4. `arcforge-core`.
5. `arcforge-cli`.

### A crate with its own version

`arcforge-platform-fs`, `arcforge-quantum`, `arcforge-sfx`, `arcforge-core` and
`arcforge-cli` have the version of the workspace. They are parts of one program:
they change together, nobody is asked to use one with another version of the
next, and each names the exact version of the others.

`arcforge-asar` is a library for any program that reads or changes ASAR
archives. It has a version of its own, so that a release of ArcForge does not
give its users a new version without a change, and a fix in it does not wait for
ArcForge. The rules for such a crate:

- Its version is in its own `Cargo.toml`, without `-dev`: a normal requirement
  does not match a pre-release.
- `CHANGELOG.md` in its folder has a heading for the version.
- The root `Cargo.toml` asks for this version and later compatible ones,
  `version = "0.1.0"`, not `=0.1.0`.
- A change of the crate after a release raises the version in the same change,
  in all three places. Before 1.0, a change that breaks a user's program raises
  the second number.
- The commit that it is published from gets the tag `arcforge-asar-v0.1.0`.

`cargo xtask check` and `cargo xtask layers` refuse a crate that breaks one of
the first three. `cargo xtask crates-io` compares the files of its package with
the commit of the tag, and a difference is an error that says to raise the
version. If the clone does not have the tag, as before the first release, it says
that this was not checked. A new compiler in the workspace is not a change of the
crate, and neither are files that the package leaves out.

To give another crate a version of its own, add it to `OWN_VERSION` in
`xtask/src/crates_io.rs`. The check then names what is still missing.

### Versions of other crates

`arcforge-platform-fs`, `arcforge-quantum`, `arcforge-asar`, `arcforge-sfx` and
`arcforge-core` name the lowest version of each other project's crate that
ArcForge is tested with, such as `rustix = "1.1.6"`, and never an exact one.
Cargo builds one version of a crate for each compatible range. A program
that needs rustix 1.1.7 therefore cannot use a library that asks for
`=1.1.6`, and it would have to wait for a release of ArcForge for every fix
in such a crate. `cargo xtask check` and `cargo xtask layers` refuse an exact
version there, and `~` or an upper bound as well.

`Cargo.lock` fixes the versions of ArcForge's own builds, which all use
`--locked`. The exact versions stay for ArcForge's crates and forks, which
are released together, and for `arcforge-cli` and the desktop application,
which nothing depends on. `arcforge-asar` is asked for like another project's
crate.

### Commands

From a clean checkout of the release commit, with the owner's crates.io
token:

```sh
cargo login
cargo xtask crates-io           # every crate says "packaged and verified"
cargo publish --dry-run --locked -p arcforge-platform-fs
cargo publish --locked -p arcforge-platform-fs
# the same two commands for arcforge-quantum, arcforge-sfx,
# arcforge-core and arcforge-cli, in that order
```

`arcforge-asar` comes before `arcforge-core`, and only with a new version. It can
also be released alone:

```sh
git tag -s arcforge-asar-v0.1.0 -m "arcforge-asar 0.1.0"
cargo xtask crates-io           # also "the same as at its tag"
cargo publish --dry-run --locked -p arcforge-asar
cargo publish --locked -p arcforge-asar
git push origin arcforge-asar-v0.1.0
```

A dry run of a crate needs the crates before it on crates.io already, or
in the same command: `cargo publish -p A -p B` packages several crates,
verifies each against the packages of the others, and uploads them in
order. A vendored fork is published with
`cargo publish --manifest-path vendor/<name>/Cargo.toml`.

`cargo yank --version 0.1.0 arcforge-core` keeps new projects from
choosing a broken version; projects whose `Cargo.lock` already has it keep
building, and `--undo` takes the yank back. Yanking deletes nothing: a
version that leaked a secret stays downloadable, so the secret must be
changed. Yank the crates that depend on a yanked one too when they cannot
work without it.

## Verification

Tests use synthetic archives and isolated temporary directories for archive behavior. Test the same shared operation through core and CLI contracts, and add UI/native integration tests for behavior that the core cannot prove. The committed [classic ZIP fixture](../tests/fixtures/python-zipfile.hex) supplies independent Stored/Deflate input to tests and package smoke verification. The [ZIP64 fixture](../tests/fixtures/python-zip64.hex) exercises read access and transactional editing in the CLI and desktop controller. The optional [Python generator](../scripts/generate_zip_fixture.py) regenerates both. The [split ZIP sets](../tests/fixtures/split-zip-sets.hex) were written by Info-ZIP Zip 3.0 (`zip -s`, one of them ZIP64) and zip4j 2.11.5, and 7-Zip 26.02 tested each; [their generator](../scripts/generate_split_zip_fixture.py) writes the inputs, packs the sets and records the commands. The [stream corpus](../tests/fixtures/stream-corpus.txt) holds gzip, zlib, bzip2, XZ, LZMA, Zstandard, Brotli, lzip and compress files from the reference tools; [docs/streams.md](streams.md#evidence) gives the pinned image that regenerates it. Normal tests, builds and package verification consume the committed bytes. CI's stream interoperability job runs `scripts/verify_stream_interop.py` with the reference tools installed. The [TAR reference corpus](../tests/fixtures/tar-reference-corpus.txt) holds one tree written by GNU tar 1.35 (GNU and USTAR layouts), bsdtar 3.5.3 (restricted PAX) and XZ Utils, with a non-ASCII name, an empty file and a path longer than 100 bytes; [its generator](../scripts/generate_tar_fixtures.py) records the tools and member hashes. Package verification and the provider conformance harness read it. The [package reference corpus](../tests/fixtures/package-corpus.txt) holds AR, CPIO, XAR, DEB, RPM and PKG files written and read back by their own tools in Debian and Fedora containers and on macOS; [docs/packages.md](packages.md#reference-fixtures) gives the commands, and the corpus and conformance tests compare ArcForge with it.

The [provider conformance harness](conformance.md) runs every provider over the fixtures of [one manifest](../tests/fixtures/conformance-manifest.json): the shared negative cases, raw and transformed extraction, and an independent reader for every write. `cargo test -p arcforge-core --lib conformance` runs it; `ARCFORGE_CONFORMANCE_REPORT=<file>` also writes its JSON report. After changing a fixture, `scripts/update_conformance_manifest.py` records the expected entries from CPython, 7-Zip and UnRAR.

`cargo xtask check` does not run the checks that `verify-package` makes of the CLI in a bundle. This command runs them against a CLI that you built: every smoke command, with the contract for what `afc doctor --json` says about each provider (`validate_smoke_output` in `xtask/src/release/mod.rs`), and then the packaged conformance cases. Run it after a change to a provider record, a format or a conformance fixture:

```sh
cargo build --locked -p arcforge-cli
ARCFORGE_CONFORMANCE_CLI=target/debug/afc \
  cargo test --locked -p xtask packaged_conformance_passes
```

[Provider workflows](verification/provider-workflows.md) covers switching installer views, reading within partition boundaries and saving nested edits. Its [measurement instructions](verification/provider-workflows.md#reproduce-the-results) describe how to run longer listing, preview, streaming and cancellation checks separately from pull request tests.

### Changed PDF documents

`no_change_loses_a_file_in_silence` in `crates/core/src/archive/views/pdf/changes.rs` changes small PDF documents of each structure in one place: a bit, the length of the file, or a letter of a name. After each change the reader has to give the same files, or say what is wrong. The normal test takes a sample of the changes. After a change to the PDF reader, run all of them in a release build:

```sh
ARCFORGE_PDF_CHANGES=all cargo test --release --locked \
  -p arcforge-core --lib no_change_loses -- --nocapture
```

The output has a line for each document. The numbers after `unseen` are changes that leave no trace: another name, other data in a file without a checksum, another text, a line end more or less, and an older version of the document. `ARCFORGE_PDF_SAMPLES=table,updated` limits the run to these documents.

### Windows archive folders

Use an isolated Windows profile with a local NTFS volume. With a saved
test archive, choose **File › Open as folder**, open a member from a file
dialog, then choose **File › Archive folders › [archive] › Close folder**.
Do the same through **Open as folder with ArcForge** on an installed
build. Verify both a normal exit and a restart after a stopped helper.
A closed Explorer window alone leaves the view active.

The [Windows archive folders workflow](../.github/workflows/probe-windows-folders.yml)
runs on a manual dispatch or a push to `probe/p2-explorer-folders`.
Its disposable hosted VMs separate the standard-account reader test from
the interactive desktop. The former creates a temporary local user for
the [test](../scripts/check_windows_archive_folders.py) and removes that
account and workspace afterward. The latter uses the runner desktop,
a generated archive and the [window replay](../scripts/check_windows_archive_folder_ui.ps1).
The reader test also cancels reads during a long decode, reads another
file meanwhile, and opens and cancels large listings.
Check the Windows edition and account in each report. A Server capture
does not establish Windows 10 or Windows 11 client behavior. The regular
MSI check covers installation, invocation and removal.

For the optional Windows 11 [Explorer command](decisions/windows-installer.md#archive-folders),
start with unsigned binaries built from the same commit and for the same
architecture. In a Windows SDK environment, for example on ARM64, set
`$publisher` to the intended signing certificate's exact subject and choose a
new output directory. Set `$version` to the package's four-part version.

```powershell
$target = 'aarch64-pc-windows-msvc'
cargo build --locked --target $target -p arcforge
cargo rustc --locked --target $target -p arcforge-platform-windows --lib --crate-type cdylib -- --cfg arcforge_explorer_dll -D warnings
$stage = ./scripts/build_windows_folder_command.ps1 `
    -Application "target\$target\debug\arcforge.exe" `
    -Library "target\$target\debug\arcforge_platform_windows.dll" `
    -Publisher $publisher -Version $version -Output .\folder-command-stage
```

The [builder](../scripts/build_windows_folder_command.ps1) merges the identity
into a new copy of the desktop manifest and stages an external application
directory and an unsigned MSIX. It does not install or sign anything. Use
`x86_64-pc-windows-msvc` for x64. Keep application dependencies beside the
staged executable and sign the staged binaries and identity package before
distribution. A package registered with `Add-AppxPackage -Path $stage.Package
-ExternalLocation $stage.ExternalLocation` depends on that directory.
Remove the matching package registration before deleting it.

The [hosted replay](../scripts/check_windows_folder_command.ps1) uses a
temporary test identity and no release secrets. It checks a supported
selection and an unrelated item through the registered command, reads the
selected file from the new view and checks the archive again. It removes
its package and test certificate. Keep this replay off personal desktops.

### macOS archive folders

Run [the check](../scripts/check_macos_archive_volumes.py) only in a
disposable [virtual machine](#macos-test-vms). It mounts volumes, opens a
Finder window, kills the helper and ejects what is left.

```sh
cargo build --locked --release -p arcforge -p arcforge-cli
python3 -B scripts/macos_test_vm.py run 27 \
    --put target/release/arcforge --put target/release/afc \
    --put scripts/check_macos_archive_volumes.py --results OUT -- \
    'python3 -B check_macos_archive_volumes.py'
```

It compares every file of a stored and a compressed ZIP, a TAR.GZ and a solid
7z with the original, and it asks for the image as a foreign program. It also covers damaged
files, 100,000 files in one folder with `fsck_hfs`, a moved and a deleted
archive, 60 canceled openings, a helper that was killed, and the last file of a
TAR.BZ2 of 1 GB, which must open at once. `--slow` adds a TAR.XZ with a single
block, whose last file takes longer than macOS waits for one answer. That needs
3 GB on the disk and several minutes. Run it on macOS 13, 15, 26 and 27.

[Another check](../scripts/check_macos_finder_folders.py) uses the commands of
the packaged application as a person would: the menus, the questions about a
folder in use, a changed archive, a file that comes late, the setting and
Quit. It needs the accessibility access that the test machines give.

```sh
cargo xtask package
ditto -xk dist/arcforge-*-aarch64-apple-darwin.zip UNPACKED
ditto -ck --keepParent UNPACKED/ArcForge.app ArcForge.zip
python3 -B scripts/macos_test_vm.py run 27 --put ArcForge.zip \
    --put scripts/check_macos_finder_folders.py \
    --put scripts/check_macos_archive_volumes.py \
    --put scripts/use_macos_app.swift --results OUT --get results -- \
    'ditto -xk ArcForge.zip . && python3 -B check_macos_finder_folders.py'
```

Names of its functions after the command select single checks.

### Linux archive folders

The `afc mount` build uses the pure Rust interface of `fuser` without a
link to libfuse. Other commands do not require a FUSE device. To test
mounts on a Linux host with `/dev/fuse`, install the distribution's
`fuse3` tools and run as a regular user from the checkout root.

```sh
cargo build --locked -p arcforge-cli --bin afc
python3 -B scripts/verify_linux_archive_mount.py --cli target/debug/afc
```

The verifier creates its own runtime directory and synthetic archives.
It checks actual reads and directory traversal, permission flags, links,
locked files, explicit unlock, wrong passwords, encrypted names,
cancellation, external unmount, idle expiry, source
changes and cleanup. Unit tests can run without a device. They cannot
verify the kernel path. See the [command contract](automation.md#read-an-archive-as-a-folder-on-linux)
and the [Linux file manager research](../research/linux-archive-folder/README.md).

### Speed beside ouch and the system tools

`scripts/benchmark_ouch_comparison.py` times a packaged `afc` beside ouch and the system's `tar`, `zip` and `unzip` on the six cases of ouch's benchmark, with hyperfine, and checks every archive and extracted tree with Python's own readers outside the timed runs. It needs the package archive with its SHA-256 sidecar, ouch, hyperfine 2.0 or later, Git and Python 3.11 or later; it waits for a quiet machine before each case. The [comparison page](verification/ouch-comparison.md#reproduce) gives the command, the results on macOS arm64 and Linux x86_64, and the causes where ArcForge is slower. `python3 -B -m unittest discover -s scripts -p test_benchmark_ouch_comparison.py` tests the driver without the tools.

### Volumes without owners or hard links, and network volumes

Four ignored tests save files on a real volume. Pass an empty folder on it as `ARCFORGE_FAT_TEST_DIR`.

- `volume_without_owners_takes_every_save` needs a volume that keeps no owners: FAT, exFAT, a network folder, an NTFS or FUSE mount on Linux, or on macOS an APFS image attached with `-owners off`.
- `fat_volume_publication` creates, changes, converts, splits and joins archives, also with Cancel and with the name taken, and checks that no private folder stays. Run it on a volume without hard links (FAT or exFAT) and on NFS, SMB and FUSE, `sshfs` and `exfat-fuse` among them.
- `network_volume_inputs` adds files that were just written to a new archive, and checks that a file which changes meanwhile is reported. Run it on SMB and NFS. `sshfs` and exFAT keep times of whole seconds, so there it cannot notice a file that was written again with the same length in the same second.
- `volume_that_refuses_the_mark_keeps_the_files`, on macOS only, extracts a downloaded archive. On a share that refuses `._` files it expects the files and a warning. On exFAT or FAT it expects the mark, and an error for a file whose `._` name the archive itself has taken.

```sh
ARCFORGE_FAT_TEST_DIR=/media/stick/test cargo test --locked -p arcforge-core --all-features --lib \
  -- --ignored volume_without_owners_takes_every_save fat_volume_publication network_volume_inputs
```

### Cross-volume download mark

On macOS or Windows, pass a writable directory on a different volume from the system's temporary directory as `ARCFORGE_DOWNLOAD_MARK_TEST_VOLUME`. The test uses the system's temporary directory as the source. Both volumes must support the platform's download mark (for example, two APFS or two NTFS volumes).

```sh
cargo test --locked -p arcforge-core --all-features --lib \
  archive::temporary::tests::keep_and_recover_preserve_the_download_mark_across_volumes \
  -- --exact --ignored
```

The test confirms a rename crosses devices before exercising Keep at a chosen path, Keep in Folder with an occupied name, and recovery after the session ends. It checks the bytes and download mark of each output, the previously occupied file, and the original archive. The [Windows x64 and ARM64 run](https://github.com/stokaro/arcforge/actions/runs/49024278084) passed on `7bff953e`. The macOS 27.2.1 ARM64 run passed on `3d932f7cd` using two APFS volumes with the default core features.

### Official UnRAR in CI

The RAR tests in `arcforge-core` check every archive they save with official
UnRAR when `ARCFORGE_UNRAR` names it; without it they still decode each
archive with rars. CI's native job downloads UnRAR 7.23 from RARLAB at run
time, checks its SHA-256, sets `ARCFORGE_UNRAR`, and runs
`cargo test -p arcforge-core --lib archive::rar` again. The same UnRAR reads
the RAR files that the [provider conformance harness](conformance.md) and the
packaged CLI write, and on Linux x86_64 the RAR fixtures of the conformance
manifest. Nothing from RARLAB is committed or bundled.

| Target | Download | SHA-256 |
| --- | --- | --- |
| Linux x86_64 | <https://www.rarlab.com/rar/rarlinux-x64-723.tar.gz>, `rar/unrar` | `759b4b6aa0d9f77131882162951193f3a0e54bf60e1d8dc4255aa308accab588` |
| macOS x86_64 | <https://www.rarlab.com/rar/rarmacos-x64-723.tar.gz>, `rar/unrar` | `da1fb3c3d7748136c9b369b683d574b372cb1ed049a634a81f85d93918346d8f` |
| macOS arm64 | <https://www.rarlab.com/rar/rarmacos-arm-723.tar.gz>, `rar/unrar` | `68b393c000758d477fde43c955ff7542f12f76f3f5e87cdda923152fc791bd4d` |
| Windows x86_64 and arm64 | <https://www.rarlab.com/rar/winrar-x64-723.exe>, `UnRAR.exe` taken out with 7-Zip | `8ff0daf3ed564cc743c0e23ff2e253997ffc74460f9673f0b6dd037b2db4ce7b` |

RARLAB publishes no UnRAR 7.23 for Linux arm64 and no Windows arm64 build of
it; the arm64 Windows runner runs the x64 `UnRAR.exe` under emulation, and
the Linux arm64 leg runs the RAR tests without official UnRAR. The license
in each package (`license.txt`, `License.txt` in WinRAR) lets the UnRAR
components be used and passed on apart from the package; RAR and WinRAR
themselves are trial software, and CI runs only UnRAR. The license forbids
using RAR or UnRAR code to re-create the RAR compression algorithm; the
tests only run UnRAR on finished archives. To run the same check locally,
download the package for your system and set `ARCFORGE_UNRAR` to its UnRAR.
UnRAR 6 cannot decode RAR 7 compression, so the one test that needs it asks
UnRAR for its version and skips the UnRAR check below 7.

For visual work, record the fixture, window size, scale, theme, OS, and reference version. Compare repeatable states rather than unrelated screenshots. Report the commands and platforms actually verified in the PR, along with any pending checks.

`gui-capture` launches the actual native desktop with a developer-only feature,
waits for real text and PNG preview results and rendered frames, and writes PNGs
plus source/runtime/scale/font provenance into a new directory. It requires a
native display session and Python 3 for the original fixture generator. Normal
release packaging does not enable the capture feature. See [native GUI captures](native-captures.md)
for the six-target CI steps, additional macOS 26 capture job, optional macOS window
chrome capture, and the distinction between native client pixels and a full OS window.
The Add and New Archive scenes use a synthetic input whose disk permissions and
projected ZIP mode differ. The harness checks the native review text, CLI Create
and Update dry runs, and the archives these operations write. Python independently
reads the payloads, ZIP permissions and timestamps in both headers.

`type-capture` draws the list next to the platform's own list at the same scale
and fails when the text's cap height or crispness differs; it needs the same
display session, plus Swift on macOS and GTK 4 with PyGObject on Linux. See
[the type comparison](native-captures.md#type-comparison-with-the-native-list).
The same specimen checks that the full modification time fits inside the
Modified cell. Both capture commands start ArcForge with `TZ=UTC`, because the
window shows recorded moments in the local time zone. The captured report includes the text and clipping bounds in pixels.
The type specimen also waits for the visible text, image, unknown type, and folder
icons. Known types must resolve from AppKit, the Windows Shell, or the Linux GTK
helper. The unknown type uses the platform's generic document or ArcForge's fallback.
The type lookup uses each row's suffix or the folder type. It does not open or
extract an archive member.

### CI captures and the `ci-screenshots` label

On a pull request, CI runs the native GUI captures only when the pull request
has the `ci-screenshots` label. Without it the native legs skip `gui-capture`,
`type-capture` and the Linux packages only they use, and the macOS 26 job
(with its archive pointer and outline scroll checks) does not run. Pushes to
main, runs started by hand, the release workflow and tags always capture.

The pull request also runs two VoiceOver checks on disposable macOS 26
desktops. The jobs verify the packaged apps, use Guidepup setup 0.30.0 and
read the phrase VoiceOver reports after VO-Shift-F5 moves its cursor to
the Unpacker link or More Options in New Archive. The link stays unopened.
The [Windows replay](../.github/workflows/windows-caption.yml) checks
Narrator's speech recap for the prefilled name and More options. It also
switches native menus across monitors at 100% and 150%. On each display
the replay samples a patch of the toolbar normally covered by both File
and Edit. Each switch records how many consecutive samples showed the
uncovered toolbar, the sample count and the elapsed time. The edge case
checks placement separately because the popup opens upward. The
[document replay](../scripts/check_windows_document_windows.ps1) checks
pointer and keyboard switching, chooses Extract all after crossing the
end of the title bar and cancels after visiting both forms.
On Ubuntu x64 the [Orca driver](../scripts/check_x11_form_speech.py)
tabs to More Options and Fewer Options, presses Space and checks which
phrases Speech Dispatcher accepted. The audio output uses a temporary
PulseAudio sink. These records establish which text reached the speech
systems. Actual pronunciation and completion still need a listener.

Adding the label to an open pull request starts a run with the captures; later
pushes capture while the label stays. Any other label starts a run that skips
every job and cancels nothing. Its skipped jobs have the same names as the real
ones, so the pull request may list them as skipped in place of results that
had finished; the earlier run keeps those results, and the next push or
`ci-screenshots` run replaces the list. A re-run keeps the labels of its
original event, so add the label instead of re-running an older run.

Checks that assert other behavior run either way, though they take pictures
too: Quick Look, the macOS open-documents check, the Windows native input and
Explorer preview checks, and the MSI lifecycle. They keep the Windows software
OpenGL driver.

The captures also check the interface; a scene that misbehaves fails the run.
A pull request that changes the interface must carry `ci-screenshots` before
it is merged, and needs a green run with the label; a green run without it is
not enough. Interface changes touch `crates/ui-egui`, the platform shells
(`crates/platform-linux`, `crates/platform-macos`, `crates/platform-windows`,
`crates/alert-gtk`), `apps/arcforge`, the preview hosts
(`crates/preview-windows`, `crates/quicklook-macos`), the capture scenes and
their scripts (`xtask/src/gui_capture*`, `scripts/capture_*`,
`scripts/run_linux_gui_capture.sh`, `scripts/run_windows_native_desktop.ps1`),
or theme, font and icon assets (`assets/`). On an unlabeled pull request that
touches these paths, the first CI job writes a notice; it does not fail the run.

### macOS open-documents check

`scripts/check_macos_open_documents.py` opens archives in the packaged
`ArcForge.app` the way Finder does, with `open -a`, which sends an
open-documents Apple event. It needs a macOS desktop session, Python 3, and
no other copy of ArcForge running, since Launch Services would send the
events there. `--target` unpacks the bundle from `dist/` with `ditto`, or from
the folder of `--packages`, as CI's macOS native job does with the free edition
in `dist-free/`; `--app` takes a bundle that is already unpacked:

```sh
cargo xtask package
python3 scripts/check_macos_open_documents.py --target aarch64-apple-darwin \
  --directory target/open-documents-check
```

The first event launches ArcForge (cold); the next ones reach the running
process (warm): a name with a leading hyphen with another application in
front, which a plain `open -a` must bring ArcForge in front of; a
precomposed non-ASCII name in a folder with one, sent with `open -g`, which
must leave the other application in front; another `open -g` while
ArcForge is hidden, when eframe runs only the application's logic pass and
ArcForge must stay hidden; and a batch that contains a new archive, an open
archive and a hard link to an open archive. Distinct archives stay open in
separate windows and an activating request shows ArcForge again. The check
restores the application that was in front when it started, or Finder.
Restoring a minimized window is covered by unit tests only, since
minimizing another application's window needs accessibility permission.
`--protected-folders` adds a file in a new folder in `~/Downloads`, which
macOS protects; ArcForge may read it only because Launch Services opened it
on the user's behalf. Pass it on a CI runner, never on a desktop where a
consent prompt would appear.

An open document keeps its archive open. The check uses `lsof` to confirm
that the expected set of files, matched by device and inode, stays open
for two seconds. AppKit briefly holds a launch document's file while
delivering it, so a single sample cannot confirm that ArcForge opened it.
ArcForge uses settings and temporary folders inside the test directory.
The check requests the same quit as the Dock, and the bundle is
unregistered from Launch Services afterwards. `evidence.json` records the
macOS version, the package and executable hashes, the bundle's build
information, the exact `open` commands, each step's time and the
application's output. ArcForge logs each request by counts only, never by
name: received, resolved, then served or waiting for the current task, so
each step also records the lines it produced, and which of its files had
their change time moved, as Launch Services does when it records that it
opened a file. Such a change is not one of the archive. When a step fails, the
evidence adds where ArcForge stands: its process and
`NSRunningApplication` state, the front application, the on-screen windows
by owner, layer and bounds (no titles), the fixtures it holds, a
one-second `sample` of its threads in `sample.txt`, and the consent (TCC)
log lines that name it. `--screenshot-on-failure` also saves the screen as
`failure.png`; it needs screen recording permission, so CI passes it and a
desktop run does not.

### macOS toolbar overflow check

`scripts/check_macos_toolbar_overflow.swift` compares the toolbar's overflow
menu with the buttons that are not in the toolbar, at 1050 and 900 points.
This replay sets preferred pane widths of 230 and 422 points to exercise
both overflow groups. The workspace keyboard replay separately checks
the automatic pane proportions at full and compact widths. The toolbar replay
also follows Tab and Shift-Tab between the search field, the overflow button
and the archive list, with **Keyboard navigation** on and off. It sends real
clicks and keys and changes that setting, so it refuses to run anywhere except
on a GitHub-hosted runner. CI's macOS native jobs run it on macOS 15 with the
bundle that the open-documents check unpacked. Its `report.json` is in the
`toolbar-overflow` folder of the native GUI evidence.

### macOS keyboard check

`scripts/check_macos_keyboard_workflow.swift` opens, browses, searches,
renames, saves, extracts, sorts and closes an archive with the keyboard alone,
and reads the state after each step from the accessibility tree. Then it starts
ArcForge again with **Keyboard navigation** on, and Tab must reach each enabled
control of every page of Settings, of the filename review, of **Open by Path…**,
of the extraction sheets and of New Archive. Settings
is a native window of its own: the check opens it with Command-Comma, moves
through its pages with the arrow keys, and expects the keyboard back in the
archive list after Command-W.

The full audit needs `scripts/check_macos_accessibility_tree.swift` as a compiled tool and
runs only on a GitHub-hosted runner, on a display that is large enough for
the window (`capture_macos_window.swift --fit-desktop`). No CI job runs this full audit.
Start it from a probe branch after a change to the keyboard focus, to Settings
or to the sheets. Its output folder also holds a fixture of 4 GiB, so upload
only the `.json`, `.txt` and `.png` files.

For [B20 and M09](verification/macos-workspace.md#regression-cases),
the focused `--workspace-inspector` mode also accepts an explicitly
disposable virtual Mac. In a fresh test guest with Accessibility, input
and screen recording access, unpack the direct build and run

```sh
xcrun swiftc -warnings-as-errors scripts/check_macos_keyboard_workflow.swift -o keyboard
mkdir out
ARCFORGE_DISPOSABLE_MAC=1 ./keyboard /Applications/ArcForge.app/Contents/MacOS/arcforge --workspace-inspector "$PWD/out"
```

This mode uses its own portable settings and a 900 × 580 point window.
It launches once with Keyboard navigation on and once with it off,
then verifies restoration of the original setting. Inspect
`out/replay.json` and the three window captures. The second launch
uses the accessibility action on a skipped button. The hosted VoiceOver
check separately tests the reader's speech and activation keys.
Keep the fixture and settings private.

For an independent run in a fresh disposable Apple silicon guest, the
same virtual hardware and environment checks also allow
`--workspace-light` or `--workspace-dark`. Prepare
`out/Archive fixtures` with `scripts/macos_workspace.py prepare`,
compile `scripts/set_hosted_macos_reduce_motion.swift` next to the
driver as `motion`, and start with Increase Contrast and Reduce
Transparency off. Use one fresh guest per appearance and discard
it on exit, including on failure. Run
`scripts/check_macos_workspace_pixels.swift` on the output and
`scripts/macos_workspace.py before` on the fixtures. Other modes of
the keyboard driver still require a hosted runner.

The full-edition macOS job also runs the shorter `--workspace-light` and
`--workspace-dark` routes of this driver with the packaged direct build.
They use [Field notes.zip](verification/macos-workspace.md) to check all
five views, search focus, hiding and restoring both panes, a round trip
through Preview and full screen, and extending the selection with the
keyboard. If Control-F2 fails in both the app and TextEdit, the driver
records the limitation and uses AXPress to open View.
In the `macos-direct-replay` artifact,
each appearance has its own `replay.json` and full-window captures.
The short routes use no large conflict fixture and need no AX audit tool.

### macOS test VMs

Quick Look, Finder, open and save panels, clicks, privacy prompts and DMG
installs need a logged-in macOS desktop, and a GitHub runner round trip
takes about an hour. For iteration, use a disposable macOS VM on the shared
Apple silicon VM host, named with `--host` or `ARCFORGE_VM_HOST` (an SSH
destination). Inside a VM, Quick Look, Finder
automation, synthetic clicks, panels and privacy grants are allowed. On the
VM host itself and on a developer Mac they stay forbidden, since they change
the owner's settings and can raise prompts there. Final PR evidence still
comes from the GitHub runners: a VM result speeds up a fix, it does not
replace that evidence.

The VMs run with [Tart](https://github.com/cirruslabs/tart) 2.42.0, licensed
under FSL-1.1-ALv2, which permits internal use with no limit on hosts or
cores. Tart is unpacked from its signed release into `~/.tart/app` on the
host, because Homebrew refuses to install while the host's Command Line
Tools are older than its macOS; its VMs live in `~/.tart/vms`. The golden
images stay on the host, built from the Cirrus Labs base images:

| Golden image | Base image | macOS when built | Disk in use |
| --- | --- | --- | --- |
| `arcforge-macos12-golden` | `ghcr.io/cirruslabs/macos-monterey-base` | 12.5.1 (21G83) | 22 GB |
| `arcforge-macos13-golden` | `ghcr.io/cirruslabs/macos-ventura-base` | 13.7.4 (22H420) | 31 GB |
| `arcforge-macos14-golden` | `ghcr.io/cirruslabs/macos-sonoma-base` | 14.8.7 (23J520) | 28 GB |
| `arcforge-macos15-golden` | `ghcr.io/cirruslabs/macos-sequoia-base` | 15.7.7 (24G720) | 31 GB |
| `arcforge-macos26-golden` | `ghcr.io/cirruslabs/macos-tahoe-base` | 26.6.2 (25G83) | 32 GB |
| `arcforge-macos27-golden` | `ghcr.io/cirruslabs/macos-golden-gate-base` | 27.3 (26C62) | 35 GB |

Each has 4 CPUs, 8 GB of memory and a 1920×1080 display; the user `admin`
(password `admin`) logs in automatically, the screen never locks or
sleeps, and System Integrity Protection is off. The macOS 12 image has
only Apple's Python 3.8.9 and Swift 5.6, so a script meant to run there
must not need anything newer.

There is no macOS 11 image: Apple's Virtualization framework runs macOS
guests on Apple silicon from macOS 12 on
([Eclectic Light](https://eclecticlight.co/2026/04/29/virtualisation-on-apple-silicon-macs-is-different/)),
and Cirrus Labs publish no Big Sur base image. Testing on 11 needs a Mac
that boots it.

The Monterey base image still uses Tart's first disk layout, which Tart
2.32 and later no longer read. For that image the script downloads the
Tart 2.31.0 release into a temporary folder on the host, checks its
SHA-256, clones the image with it into a separate Tart home, moves the VM
into `~/.tart/vms` and deletes the folder; Tart 2.42.0 runs the VM. The
Monterey image also has no Tart guest agent, so the golden build sets it
up over SSH with the password, from the developer Mac.

The privacy grants are written into the system and user TCC databases of
the golden image, which SIP being off allows: Accessibility, Screen
Recording, Input Monitoring, synthetic events, and Automation of Finder,
System Events and ArcForge. They go to SSH sessions
(`/usr/libexec/sshd-keygen-wrapper`, which macOS holds responsible for
every process an SSH session starts, such as `python3`, `osascript`,
`swiftc` helpers and `screencapture`), Terminal, `osascript`, Python and
the Tart guest agent. macOS 15 and later also ask every 30 days whether a
process may bypass the private window picker. The golden build takes one
capture over SSH, dismisses that alert and moves the date in replayd's
`ScreenCaptureApprovals.plist` to 2100; macOS 12 to 14 do not ask, and
their golden build skips that step. Clones start with every grant in place
and show no prompt.

`scripts/macos_test_vm.py` runs on a developer Mac and reaches the host
and the guests over SSH, with the host as the jump host. `run` clones a
golden image (a copy-on-write APFS clone), starts it headless with its
virtual display, waits for SSH and the desktop, copies files in, runs the
command, copies the results out and deletes the clone, also when the
command failed. For example, the Quick Look check as CI runs it:

```sh
cargo xtask package --target aarch64-apple-darwin
python3 scripts/macos_test_vm.py run 26 --screenshot \
  --put dist/arcforge-0.4.0-dev-aarch64-apple-darwin.zip --put scripts \
  --put tests/fixtures/native-preview.hex:tests/fixtures --get out -- \
  'ditto -x -k arcforge-[0-9]*.zip bundle && GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted \
     python3 -B scripts/check_macos_quicklook.py \
     --app bundle/arcforge-*/ArcForge.app --output out --automation --open-in-app'
```

The click helper posts mouse events only where those two variables say
it runs on a disposable hosted desktop, as on a GitHub runner; without
them the Open in ArcForge step reports the click as blocked.

On the macOS 12 to 14 images, `scripts/check_macos_quicklook_user_route.py`
follows the manual Quick Look test #666 from a Safari download to the
uninstall; [its evidence](../screenshots/quicklook-lifecycle/README.md#macos-12-to-14-666)
gives the command.

The command runs as `admin` in a login zsh in the home folder, where
`--put SRC[:DIR]` copies its files. Results land in
`target/macos-test-vm/CLONE` (or `--results`), with `vm.json` recording the
macOS build, the exit status and the seconds of each step; the exit status
is the command's. A clone reaches SSH about 10 seconds after the clone
starts and is deleted in a few seconds; the Quick Look check above takes
about 6.5 minutes from clone to delete, 5.5 of them in the check.

The [Finder measurements](decisions/finder-archive-volume.md#reproduce) use
the macOS 26 and 27 images.

`--keep` leaves the clone running for `python3 scripts/macos_test_vm.py
ssh CLONE`, `status` lists the VMs and their disk use, and `clean` deletes
every clone. To reset a golden image, rebuild it; the base image (18 to
27 GB compressed) is downloaded again and deleted afterwards:

```sh
python3 scripts/macos_test_vm.py golden 15 --rebuild
```

Apple's license allows two macOS VMs on one Mac at a time, and the host
also runs other work, so the script refuses to start a VM while two run
(VirtualBuddy's count too) and caps a VM at 6 CPUs and 12 GB of memory.
Each clone gets a new MAC address and a one-day DHCP lease on the host's
VM network, which allows about 250 clones a day. The images show macOS
notifications, such as Software Update and, on macOS 26, the Tart agent's
background activity; they do not take the keyboard focus.

System Integrity Protection is off in the golden images, and no check
run with SIP off has met a Files & Folders prompt. A check of what a
normal Mac asks needs a clone with SIP on; the Downloads prompt of #671
showed up only there. Enable it in a
clone, never in a golden image. On the host, start the clone with
`tart run --no-graphics --recovery --vnc-experimental NAME`, which
writes a VNC address on 127.0.0.1 with its password to its output
instead of opening Screen Sharing. Reach that port through an SSH tunnel
with a VNC client such as vncdotool, choose Options and Continue, open
Utilities > Terminal, run `csrutil enable`, accept full boot security and
authenticate as `admin` (macOS 26 asks for the user name first), then
run `halt` and start the clone normally. `csrutil status` then reports
it enabled and `bputil -d` shows Full Security. The grants already in
the image keep working. With SIP on, `tccutil reset All
com.stokaro.arcforge` clears ArcForge's own decisions, but only while
Launch Services has the bundle registered. Delete the clone afterwards
by name; `clean` removes only clones named like the script's own.

### Shortcuts actions in a test VM

`scripts/check_shortcuts_vm.py` checks the Shortcuts actions of a packaged
ArcForge in fresh clones of the golden images. It reproduces the table
"Runs from the `shortcuts` command" in
[screenshots/shortcuts/README.md](../screenshots/shortcuts/README.md),
the comparison with the CLI and the install and removal checks after it:

```sh
cargo xtask package --target aarch64-apple-darwin --variant free --release
python3 scripts/check_shortcuts_vm.py --host HOST vm 27 --package dist-free
```

Pass any available versions after `vm`, for example `27 26 15`.
The macOS 27 check gives its disposable clone a 60 GB virtual disk to
leave room for staging the stored ZIP. The golden image stays unchanged.
`--package` takes the app ZIP or the folder that holds it. For each
version, `vm` clones the golden image with `macos_test_vm.py run`, copies
the package, the script and `check_shortcuts_vm_ui.swift` into the clone,
runs the script's `guest` part there, copies the report out and deletes
the clone (`--keep` leaves it running). The guest part:

1. copies ArcForge to /Applications, checks that `pluginkit` lists the
   extension only after ArcForge was opened once, and quits it;
2. writes the test files into `~/Documents`: `in/Photos` (6 entries), a
   1.5 GB random file in `in/big`, a 4.7 GB stored ZIP of three clones of
   it, a ZIP with a test password and a ZIP with four bytes of `a.txt`
   flipped;
3. compiles the Accessibility helper, which then presses Always Allow,
   Allow or OK in Shortcuts' own consent windows ("access your “out”
   folder?", "output 1 file?") every second and records each one;
4. makes one blank shortcut per case in the Shortcuts window (New
   Shortcut, one Comment action) and writes each case's name and actions
   over a blank in `~/Library/Shortcuts/Shortcuts.sqlite`;
5. runs every case with `shortcuts run NAME`, interrupting the long ones
   with SIGINT where the case says so, and checks the exit status, the
   message, the files written or left alone, hidden files left in `out`
   and `ex`, the extension's log lines and that the ArcForge app did not
   start. Check the interrupt, the extension's cancellation request
   and the canceled result with zero outputs in the same job. The
   extraction must log that request within 3 seconds of starting,
   including the 0.5 second wait before the interrupt. A shortcut that runs past its time
   limit is stopped, with a screenshot in the report;
6. compares the archives with the CLI's (SHA-256 of `Photos.zip` and
   `Photos.tar.gz`, of every extracted file, `test` and `extract` of the
   damaged ZIP) and the `com.apple.quarantine` attribute. The CLI
   must skip only the damaged member (exit 11). The action leaves
   nothing unless Keep Partial Result was on;
7. removes the app, runs a shortcut that must fail because ArcForge is
   not installed, copies the app back and runs it again. Shortcuts can
   need some seconds more than `pluginkit` to see the action again, so
   that run is repeated every 5 seconds for up to 30 seconds while
   Shortcuts reports it missing. On both systems it at times still does
   after that, until ArcForge is opened; the check then opens it once, as
   a user would, tries for another 30 seconds and notes the opening in
   the report and the table. Shortcuts words
   that failure itself, and not always the same way: "This action
   requires ArcForge to be installed.", on macOS 15 some seconds later
   "an action could not be found", and on both systems at times
   `WFActionErrorDomain error 16`. The case accepts each.

Writing the database is for test machines only. Shortcuts imports only
signed `.shortcut` files, and signing one needs an Apple Account, which
the test VMs do not have. A shortcut Shortcuts did not make itself does
not show up in its library, so the check fills blanks that the app made.
The guest part refuses to run unless `ARCFORGE_DISPOSABLE_MAC=1`, which
`vm` sets in the clone, and refuses a Mac that already has ArcForge in
/Applications.

The check prints a pass or FAIL line for each case and check, and exits
nonzero on any failure. One version takes about 13 minutes from clone to
delete on the shared host; most of it goes to the test files, the blank
shortcuts and the TAR, bzip2 case, which took 190 to 450 seconds
depending on the host's load. Results land in `target/shortcuts-vm/macos-VERSION`
(or `--output`): `vm.json` from `macos_test_vm.py`, and in `report/` the
full `report.json`, `extension.log` (the extension's log during the run)
and `prompts.json` (each consent window and the button pressed).

In the chained extraction the next action uses Extracted Folder as its
destination. It must create Report.zip there and Test Archive must
read it. An encrypted input must stop the chain before creation.

The cases are rows of `CASES` in the script: the shortcut's name, the
README row it reproduces, its actions with their parameters, and the
expected exit status, message, files and log lines. A new action or
behavior adds a row there. The table records the original run. The
current Free edition uses `af-long-zip` (ZIP level 9 on three 1,500 MiB
files) for the long job. Before cleanup the check reads all three ZIP
members and compares every byte with the sources. Full still uses
TAR with bzip2. Both jobs must run for at least 65 seconds and finish.
Other cases outside the table include the install and removal checks
described below it, and `af-format-empty`, a Create Archive
action with Format left empty on the shortcut's first run, which must
make a ZIP. Before Format had its empty default, Shortcuts on macOS 26
started that action and then waited without asking for any access until
the run was stopped ([decision](decisions/shortcuts.md#actions)); the
case keeps that from coming back.

`scripts/test_check_shortcuts_vm.py` runs in CI without a VM; it checks
that every README row has a case, that the actions use only parameters
the intents in `crates/shortcuts-macos/swift/Intents.swift` declare, the
database writer against a reduced schema, and the output, log and report
parsing.

The check does not cover the Shortcuts editor (how the actions and their
parameters look there), runs started from the Shortcuts app instead of
the `shortcuts` command, the full edition beyond the shared cases (it
skips the two free-edition refusals, and no case checks its 7z archives
or presets yet), a Mac with System Integrity Protection on, or Intel
Macs. The sandboxed editions have no Shortcuts actions; the check
refuses them.
