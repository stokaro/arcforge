# Development

## Toolchain and prerequisites

Use the pinned **Rust 1.100.1** toolchain from `rust-toolchain.toml`. Commit `Cargo.lock` and use locked dependencies for repeatable local and CI builds. Install the native linker, SDK, and desktop development libraries required by the target platform; these are separate from the Rust toolchain.

Linux desktop builds need the window-system development dependencies used by egui/eframe. The GTK alert helper, `arcforge-alert-gtk`, also needs GTK 4 and libadwaita 1.2 or later with their development files (`libgtk-4-dev` and `libadwaita-1-dev` on Debian and Ubuntu). The CLI and core can be developed without launching a desktop session. CI defines the packages installed for its tested Linux environment; keep that list synchronized with changes to the UI backend.

### Linux native file panels at runtime

The desktop uses pinned `rfd` 0.18.0 with the `xdg-portal` backend. Open and extraction-parent selection need a working graphical user session and either:

- The `libdbus-1` runtime library, a session D-Bus, `xdg-desktop-portal`, and a desktop portal backend that implements **FileChooser**, such as the GTK, GNOME, or KDE backend.
- The `zenity` executable on the application's `PATH`, which `rfd` uses when its portal request fails.

Document alerts (the unsaved-changes question with Save, Don't Save or Cancel, the revert and discard questions, and the reports after Test Archive or a failed open) are shown by `arcforge-alert-gtk`, a helper installed next to the `arcforge` executable. The portal has no message-dialog interface, so the helper runs as a process of its own and shows a libadwaita message dialog that is modal and transient for the ArcForge window, with the buttons in the GNOME order and styles. ArcForge names its window to the helper as `x11:WINDOW` under X11, or exports it through the `xdg-foreign` protocol (via ashpd) under Wayland. A development build finds the helper next to its own executable when it was built in the same target directory, or at the path in `ARCFORGE_ALERT_GTK`.

A report's details (the damaged entries, or the technical reason a file did not open) sit under a collapsed **Details** expander, as under See details on Windows.

A ZIP Save confirmation that can expire requires the GTK helper shipped with
ArcForge. The application keeps one pipe open for that dialog. Closing the
pipe tells the helper to choose Cancel in its GTK event loop. This review
uses the helper beside the executable. `ARCFORGE_ALERT_GTK` continues to
select the helper for ordinary alerts.
When the helper is unavailable, ArcForge keeps the edits staged and reports
that it could not open the review.

Under KDE Plasma (`KDE` in `XDG_CURRENT_DESKTOP`) the unsaved-changes question is asked with `kdialog` instead, so it has the Plasma style: Save, Don't Save and Cancel with Save as the default, transient for the ArcForge window. kdialog is used only on X11, only for questions it can ask exactly (two actions and Cancel, or one action and Cancel, where Return chooses the first action and there are no details), and only when its `--help` lists every option ArcForge passes, because kdialog exits 1 both for "No" and for an option it does not know. An exit 1 whose output says Qt lost or could not open its X connection (the dialog's client killed, as xkill does) is not taken as "No" either; the GTK helper asks again. kdialog runs on Qt's X11 backend, so it can attach under XWayland too. The Discard and Revert questions, where Return must choose Cancel, the reports with details, and every alert under Wayland still use the GTK helper on Plasma. The kdialog path was checked by hand with kdialog 22.12 under Xvfb and Openbox; no CI job runs Plasma.

The helper needs the GTK 4 and libadwaita runtime libraries (`libgtk-4-1` and `libadwaita-1-0`). When it is missing or cannot start, the alert falls back to `zenity`, which asks the same question without the button styles. zenity 3 is made modal to the ArcForge window with `--attach` under X11, and asked again without it if it refuses the option; zenity 4 has no option for a parent, so its question is a window of its own. Without either of them ArcForge cannot ask: it keeps the archive or window open and says that the question needs `zenity`. Repeating the same action (closing the window again, for example) then discards the staged edits; any new edit in between makes ArcForge try to ask again.

The X11 path is verified in CI (Xvfb with Openbox): the capture requires the dialog to be transient for the ArcForge window, with the modal state and the dialog window type. That Openbox centers it on the window was checked by hand in the same setup. **The Wayland path is not verified**: no CI job or local session runs a Wayland compositor, so attaching the dialog to the window with an exported `xdg-foreign` handle is untested.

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
cargo xtask build
cargo xtask test
cargo xtask build --release
cargo xtask package --release
cargo xtask ci-matrix
cargo xtask verify-package --target x86_64-unknown-linux-gnu
cargo xtask gui-capture --directory target/native-gui/local-review
cargo xtask type-capture --directory target/native-type/local-review
```

`check` is the standard local gate: formatting, scoped skills, dependency boundaries, license notices, Clippy, tests, and builds. `layers`, `notices`, and `skills` run their respective checks alone. `skills-sync` regenerates Claude entry points from canonical repository skills; see [skill maintenance](agent-skills.md). `build`, `test`, and `package` use the shared Rust orchestration rather than requiring a particular shell. Target/profile options affect Cargo build/test steps, not source-only checks. Packaging always builds the release profile; supplying `--release` to `package` is optional. `ci-matrix`, `verify-package`, and `verify-release` share the [target manifest and release contract](release.md); see `cargo xtask --help` for their options. The target and profile can be supplied explicitly:

```sh
cargo xtask build --target x86_64-unknown-linux-gnu --release
cargo xtask test --target x86_64-unknown-linux-gnu --release
cargo xtask package --target x86_64-unknown-linux-gnu --release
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
cargo run --locked -p arcforge-cli -- export-listing example.zip --format csv --output listing.csv --json
cargo run --locked -p arcforge-cli -- filename-preview legacy.zip --filename-encoding cp850 --json
cargo run --locked -p arcforge-cli -- filename-profile legacy.zip --filename-encoding cp850 --output decisions.json --json
cargo run --locked -p arcforge-cli -- convert-filenames legacy.zip --filename-profile decisions.json --comment-encoding cp850 --dry-run --json
```

The desktop opens a ZIP/ZIP64 browser with selected/all extraction into a new or existing folder. It accepts one native path at startup, a selection in the native Open panel, or a file drop; use `-- PATH` for a startup path beginning with a dash. Search, filename interpretation, archive reads, preview preparation and listing export run on a bounded worker outside the UI thread. The CLI implements `version`, `commands`, `doctor`, `list`, `info`, bounded `preview`, `extract`, `delete`, `rename`, `test`, `hash` and `export-listing` through the shared core. `doctor` reports compiled capabilities without probing the machine or opening an archive. Planned commands still return explicit not-implemented errors. See [the ZIP contract](zip-browser.md) for limits, filename options, metadata revisions, and unsupported cases, and [archive listings](archive-listings.md) for export scopes and formats.

## Primary target matrix

Filename decisions, explicit profiles and UTF-8-copy conversion use the shared core. The [workflow verification manifest](filename-workflow-verification.md) records focused commands, exact fixture coverage, independent Python ZIP checks and native keyboard/system-panel scenes. CI runs the core/CLI/UI corpus on six targets and a separate bounded **ZIP filename interoperability** job. The latter retains actual tool versions, argv, locale settings, hashes and results; no generated large archives are committed.

| OS | x86-64 | ARM64 |
| --- | --- | --- |
| macOS | `x86_64-apple-darwin` | `aarch64-apple-darwin` |
| Windows | `x86_64-pc-windows-msvc` | `aarch64-pc-windows-msvc` |
| Linux | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` |

[`release/targets.json`](../release/targets.json) defines the native CI matrix and package layouts. Treat a target as verified only after its job has run successfully. A Linux local build does not validate macOS application startup or Windows integration.

## Development packages

The packager creates **unsigned portable development bundles** containing the desktop application and CLI, with applicable license notices:

- macOS: a ZIP containing `ArcForge.app` and the headless CLI.
- Windows: a ZIP containing the executables.
- Linux: a `.tar.gz` containing the executables, with the GTK alert helper next to `arcforge`.

Each bundle includes the repository documentation and applicable source-reuse notices, with a SHA-256 sidecar for the artifact. These bundles are for development testing. DMG, MSI/NSIS, AppImage, DEB/RPM, signing/notarization, automatic updates, and production installation/upgrade tests remain work in the epic. Development packaging must not require signing credentials.

CI runs commands from the unpacked bundle and writes native evidence for its archive hash and source revision. A final job requires the complete six-target set of archives, checksums, and evidence. Tag builds verify that set before creating a draft release and compare the downloaded uploaded assets with the prepared files. See [release verification](release.md) for the commands, exact asset inventory, and limits of the evidence.

The desktop enables the default fonts in egui/eframe 0.37. The bundle includes the [dependency terms](../licenses/dependencies.md), [original source notices](../licenses/dependency-source-notices.md), and [font licenses/metadata](../licenses/fonts/README.md), alongside the direct-source reuse notices. `cargo xtask notices` checks their hashes against Cargo.lock and the workspace configuration; `check` and `package` run that gate too.

After dependencies or features change, follow [license bundle regeneration](../licenses/README.md): install the pinned cargo-about 0.9.3 maintainer tool, populate the locked Cargo cache, run `python3 scripts/update_dependency_licenses.py`, review the result, and run `cargo xtask notices`. Normal builds use the committed snapshot and do not require Python or cargo-about.

## Verification

Tests use synthetic archives and isolated temporary directories for archive behavior. Test the same shared operation through core and CLI contracts, and add UI/native integration tests for behavior that the core cannot prove. The committed [classic ZIP fixture](../tests/fixtures/python-zipfile.hex) supplies independent Stored/Deflate input to tests and package smoke verification. The [ZIP64 fixture](../tests/fixtures/python-zip64.hex) exercises read access and transactional editing in the CLI and desktop controller. The optional [Python generator](../scripts/generate_zip_fixture.py) regenerates both. Normal tests, builds and package verification consume the committed bytes.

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
The same specimen checks that the full UTC modification label fits inside the
Modified cell. The captured report includes the text and clipping bounds in pixels.
The type specimen also waits for the visible text, image, unknown type, and folder
icons. Known types must resolve from AppKit, the Windows Shell, or the Linux GTK
helper. The unknown type uses the platform's generic document or ArcForge's fallback.
The type lookup uses each row's suffix or the folder type. It does not open or
extract an archive member.
