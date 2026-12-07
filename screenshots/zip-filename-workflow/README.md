# Reviewed ZIP filename decisions and UTF-8 copies

Original ArcForge captures for [PR #131](https://github.com/stokaro/arcforge/pull/131), covering issues #22, #23, #25, #74 and #75. All **30 original PNGs from that capture set** (ten each on macOS 26, Windows x64 and Linux x64) were inspected at their original dimensions. They are unmodified output from the running native application and operating-system capture helpers.

Captured PR head: [e9b61ba](https://github.com/stokaro/arcforge/tree/e9b61badba1c9036b2064488347598c547dce09f). The actual CI checkout is [6e69982](https://github.com/stokaro/arcforge/commit/6e69982159b884d4f5245df5a0e4ab033018809a), whose tree `1e96a651acef153eb28bbf723606a70181a9c0fb` is identical to that head. [CI run 46199105830](https://github.com/stokaro/arcforge/actions/runs/46199105830), attempt 1, completed successfully. Every manifest records clean source and unchanged executable hashes before/after capture. PR #131 delivered the implementation and original JSON evidence and removed the temporary read-only evidence-transfer jobs. [PR #132](https://github.com/stokaro/arcforge/pull/132), merged as [ab592701](https://github.com/stokaro/arcforge/commit/ab592701ba2c82adf6516c169c842df655b04db3), published the 30 original PNGs. This documentation update reconciles the gallery and publication metadata. The images record the pinned PR #131 capture snapshot; they do not establish the appearance or behavior of later `main` revisions.

The [verification matrix](verification-matrix.json) records all seven native variants, original file hashes, build commands, fixture, runtime and artifact provenance. Original scene JSON and `capture-run.json` are retained for each variant. The original manifests also reference earlier scenes 01–18 kept in their linked CI artifacts; those files are outside this gallery's selected subset.

## Committed image evidence

The 30 representative PNGs (scenes 19–28 on macOS 26 ARM64, Windows x64 and Linux x64) are committed beside their original scene JSON. They were downloaded again from the linked CI artifacts, and each file's SHA-256, byte length and PNG IHDR dimensions were checked against the [verification matrix](verification-matrix.json) before publication. The bytes are unmodified: no image was generated, composited, cropped or re-encoded. The other four native variants keep metadata only; their PNGs remain in the linked CI artifacts.

## Actual native Save As panels

Scene 26 opens and captures the operating system's Save As panel and verifies its cancellation. Scene 27 subsequently supplies a deterministic fixture destination to the ordinary Save As worker and verifies the resulting archive. These are separate checks: the driver does not type a filename and click the native Save button.

### macOS 26 ARM64

![Actual macOS 26 ARM64 Save As panel](macos-26-aarch64-apple-darwin/26-filename-conversion-save-panel-native-window.png)

[Original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070)

1280 × 884 pixels; `/usr/sbin/screencapture -x -o -l`. Original PNG SHA-256: `dd613c88902a387988ac7eda03c83423db9c14c3671e5e3c0d142af29dfc3404`. See the [original capture manifest](macos-26-aarch64-apple-darwin/capture-run.json) for ownership, bounds and cancellation.

### Windows x64

![Actual Windows x64 Save As panel](x86_64-pc-windows-msvc/26-filename-conversion-save-panel-native-window.png)

[Original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975)

611 × 473 pixels; `System.Drawing.Graphics.CopyFromScreen (SRCCOPY)`; desktop-copy. Original PNG SHA-256: `ffe94e01e68f146226895783645c263b80a61a7db142b1a0f68cdceb9993fc8b`. See the [original capture manifest](x86_64-pc-windows-msvc/capture-run.json) for ownership, bounds and cancellation.

### Linux x64

![Actual Linux x64 Save As panel](x86_64-unknown-linux-gnu/26-filename-conversion-save-panel-native-window.png)

[Original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359)

1098 × 847 pixels; `X11 XGetImage of visible Openbox frame bounds; Pillow PNG encoding`. Original PNG SHA-256: `a339f17cc5d243fc50466f22c873b5fcb7f129528c0a5a369cdd181f8e0a955e`. See the [original capture manifest](x86_64-unknown-linux-gnu/capture-run.json) for ownership, bounds and cancellation.

## Interaction sequence

| Scene | Action and checked result | macOS 26 | Windows x64 | Linux x64 |
| --- | --- | --- | --- | --- |
| 19 — Group preview | CP850 proposed for the selected group; declared Unicode and outside entries retain their policy. | [PNG](macos-26-aarch64-apple-darwin/19-filename-group-preview-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/19-filename-group-preview.png) | [PNG](x86_64-unknown-linux-gnu/client/19-filename-group-preview.png) |
| 20 — Cancel | Escape restores the original policy, clean document and selected IDs. | [PNG](macos-26-aarch64-apple-darwin/20-filename-cancelled-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/20-filename-cancelled.png) | [PNG](x86_64-unknown-linux-gnu/client/20-filename-cancelled.png) |
| 21 — Remember | Pointer enables Remember; Command/Ctrl+Enter applies the explicit choice without dirtying the archive. | [PNG](macos-26-aarch64-apple-darwin/21-filename-remembered-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/21-filename-remembered.png) | [PNG](x86_64-unknown-linux-gnu/client/21-filename-remembered.png) |
| 22 — Reset | Reset and Apply return to Automatic for browsing; unresolved placement remains blocked. | [PNG](macos-26-aarch64-apple-darwin/22-filename-reset-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/22-filename-reset.png) | [PNG](x86_64-unknown-linux-gnu/client/22-filename-reset.png) |
| 23 — Restore | Reopen restores the verified saved profile. Fresh-process behavior is tested separately in core/CLI. | [PNG](macos-26-aarch64-apple-darwin/23-filename-restored-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/23-filename-restored.png) | [PNG](x86_64-unknown-linux-gnu/client/23-filename-restored.png) |
| 24 — Conversion preview | Name/comment/flag/Unicode-extra effects are visible before staging. | [PNG](macos-26-aarch64-apple-darwin/24-filename-conversion-preview-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/24-filename-conversion-preview.png) | [PNG](x86_64-unknown-linux-gnu/client/24-filename-conversion-preview.png) |
| 25 — Undo/Redo | One staged conversion is undone and redone; selected IDs and source bytes remain stable. | [PNG](macos-26-aarch64-apple-darwin/25-filename-conversion-staged-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/25-filename-conversion-staged.png) | [PNG](x86_64-unknown-linux-gnu/client/25-filename-conversion-staged.png) |
| 26 — Native Save As | Actual operating-system Save panel is captured with ownership checks and then cancelled. | [PNG](macos-26-aarch64-apple-darwin/26-filename-conversion-save-panel-native-window.png) | [PNG](x86_64-pc-windows-msvc/26-filename-conversion-save-panel-native-window.png) | [PNG](x86_64-unknown-linux-gnu/26-filename-conversion-save-panel-native-window.png) |
| 27 — Saved copy | The normal Save As worker publishes the fixture copy; the reopened document is clean and Python verifies the output. | [PNG](macos-26-aarch64-apple-darwin/27-filename-conversion-saved-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/27-filename-conversion-saved.png) | [PNG](x86_64-unknown-linux-gnu/client/27-filename-conversion-saved.png) |
| 28 — Collision | Case-conflicting paths are visible and Apply is disabled. | [PNG](macos-26-aarch64-apple-darwin/28-filename-collision-native-window.png) | [PNG](x86_64-pc-windows-msvc/client/28-filename-collision.png) | [PNG](x86_64-unknown-linux-gnu/client/28-filename-collision.png) |

On macOS, Undo/Redo invokes the installed AppKit Edit-menu item through its normal callback and checks the queued command and resulting document history. Windows/Linux use application keyboard events. This establishes the recorded input path; it does not claim physical keyboard delivery to macOS. Tooltip hover is not part of the native sequence.

## Platform coverage and provenance

| Native variant | Native CI job | Original artifact | Displayed PNG dimensions | PNGs visually inspected |
| --- | --- | --- | --- | --- |
| `aarch64-apple-darwin` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226114) | [15284632219](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284632219) | metadata only | 0 |
| `aarch64-pc-windows-msvc` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226108) | [15284861812](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284861812) | metadata only | 0 |
| `aarch64-unknown-linux-gnu` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226157) | [15285112238](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285112238) | metadata only | 0 |
| `macos-26-aarch64-apple-darwin` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147140750) | [15285116070](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | 1280 × 884 | 10 |
| `x86_64-apple-darwin` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226145) | [15284529619](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284529619) | metadata only | 0 |
| `x86_64-pc-windows-msvc` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226122) | [15285505975](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | 1024 × 768; Save As 611 × 473 | 10 |
| `x86_64-unknown-linux-gnu` | [Passed](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226133) | [15284504359](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) | 1280 × 800; Save As 1098 × 847 | 10 |

macOS representative images include actual native window chrome. The nine ordinary Windows/Linux scenes are client-area screenshots from the production Glow window; scene 26 is an OS-window capture with native chrome. The four other variants have verified manifests and all ten original scene JSON files here, but their PNGs were not visually inspected. Their image hashes/dimensions were validated by the native/export jobs and remain recorded in the matrix. Do not infer visual sign-off for those variants from compilation or metadata.

| Representative host | Recorded OS version | Regular / semibold font | Pixels per point | Theme |
| --- | --- | --- | --- | --- |
| macOS 26 ARM64 | ProductName: macOS ProductVersion: 26.7.2 BuildVersion: 25G332 | System Font / System Font | 1 | light |
| Windows x64 | Microsoft Windows [Version 10.0.26100.33828] | Segoe UI / Segoe UI Semibold | 1 | light |
| Linux x64 | Linux runnervm0j63q 7.0.0-1020-azure #21~24.04.2-Ubuntu SMP PREEMPT Tue Nov 10 01:36:36 UTC 2026 x86_64 x86_64 x86_64 GNU/Linux | Open Sans / Open Sans Semibold | 1 | light |

Linux uses Xvfb, Openbox and the GTK XDG FileChooser portal; the PNG is the actual running GTK chooser. Windows uses the pinned CI-only Mesa WGL runtime described in [capture documentation](../../docs/native-captures.md). The Windows metadata identifies desktop-copy versus native HWND PrintWindow rendering for each capture; neither mode substitutes a painted dialog. These scenes do not test other Linux portal backends, hardware GPUs, other display scales or dark native appearance.

Every transported original PNG and JSON byte stream was decoded and independently SHA-256 checked before preparing publication; dimensions were checked against PNG IHDR and the original metadata. SHA-256 helpers were checked against standard test vectors. Artifact ZIP digests in the matrix come from GitHub's API; the ZIP archives themselves were not independently downloaded and hashed. Temporary read-only CI transfer jobs preserved the original PNG/JSON bytes, checked provenance and bounds, and were removed after review. No images were generated, composited, cropped or re-encoded.

## Fixture and reproduction

The [fixture generator](../../scripts/generate_filename_workflow_fixture.py) creates an original mixed CP850/EFS archive, comments and a separate case-collision archive. Main fixture SHA-256: `63a1ce6c1532af6ab5ce9c3b1a59629a5a5ab61fe8b02f137b0406eb44637948`. Collision fixture SHA-256: `c41962b59070915630a52b161179958b96b2b0d020bb1e7b01745646c91a0020`. Generator SHA-256: `60cac3799d95696508d57b82302ae2cd646dcce0ce2dc0e0ba1ca61e75699812`. Source fixtures remain unchanged after capture.

```sh
git checkout e9b61badba1c9036b2064488347598c547dce09f
cargo xtask gui-capture --target NATIVE_TARGET --directory NEW_DIRECTORY
```

On Linux CI, use `bash scripts/run_linux_gui_capture.sh --target NATIVE_TARGET --directory NEW_DIRECTORY` with the documented native dependencies. `gui-capture` builds the debug application with `native-capture` and its pinned lockfile/toolchain. The application deadline is 120 seconds, driver deadline 150 seconds and per-scene acknowledgement 45 seconds. The manifest records the exact command, executable hash, runner image, window state, fonts and source identity. See [workflow verification](../../docs/filename-workflow-verification.md) for focused tests and the independent ZIP conformance command.

## Selected conversion on GNOME and Plasma Wayland

The [Wayland replay](https://github.com/stokaro/arcforge/actions/runs/47902990148)
used clean development packages from main
`77c4f90f68252c473c5475193300f390337344fa`. The two-entry fixture displays
`Café.txt` from its CRC-bound Unicode Path extra and stores
`Outside-élan.txt` with the UTF-8 flag already set.

The replay selected `Café.txt`, opened **File > Convert filenames to UTF-8…**,
and chose **Selected entries / folders**. The review showed one representation
change, the same display name, and the local and central flag change to
`0800`. After Cancel, the same Wayland surface kept keyboard focus and the
original file stayed selected. The replay reopened the review, staged the
conversion, undid it with Ctrl+Z, and redid it with Ctrl+Shift+Z. The status
showed one pending conversion after Stage and Redo and cleared after Undo.
The original ZIP stayed byte-identical in all four cases. The
[follow-up below](#saved-conversion-on-gnome-and-plasma-wayland) also verifies
saving through both system file choosers.

| Desktop | Original composed frames | Reports |
| --- | --- | --- |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64, 200% | [Light review](gnome-wayland-arm64/01-light-selected-review.png) · [Dark after Cancel](gnome-wayland-arm64/02-dark-after-cancel.png) | [Light](gnome-wayland-arm64/light-replay.json) · [Dark](gnome-wayland-arm64/dark-replay.json) |
| Plasma and KWin 6.6.7 on Ubuntu 26.04.1 x64, 100% | [Light review](plasma-wayland-x64/01-light-selected-review.png) · [Dark after Redo](plasma-wayland-x64/02-dark-after-redo.png) | [Light](plasma-wayland-x64/light-replay.json) · [Dark](plasma-wayland-x64/dark-replay.json) |

The GNOME captures are 3000 × 1940 pixels and the Plasma captures are
1600 × 1000 pixels. Both show the desktop and native window decorations. [GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/47902990148/artifacts/16098260670) ·
[Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/47902990148/artifacts/16095624581) ·
[Replay driver and fixture](https://github.com/stokaro/arcforge/blob/15607f286c5b71767d175d5d7e55a5ab22f674b7/scripts/probe_wayland_utf8_review.py)

## Visual review and remaining differences

| Area | Observed result and limit |
| --- | --- |
| Window / toolbar | Real AppKit window and toolbar on macOS; existing portable Windows/Linux toolbar. Native file panels are retained on every OS. Overall BetterZip toolbar grouping and document-proxy parity remain open. |
| Typography | Actual regular/semibold faces are recorded above. Review panels and banners are opaque and readable. Transition labels use plain words so the embedded Linux font does not show missing arrow glyphs; count labels and the singular filename banner are corrected. |
| Review layout | Parameters and Apply/Cancel stay in the existing workspace. Full Previous/Proposed paths retain horizontal scrolling in fixed-height virtual rows. Compact candidate IDs keep ordinary evidence rows readable; full escaped origins/IDs/paths are available in the tooltip. Native tooltip hover was not exercised. |
| Panes / rows | Normal workspace retains Favorites, outline and inspector. Selection and the outside provisional entry survive review/reset/reopen; the review temporarily uses the central workspace. This is an ArcForge adaptation, not a supplied BetterZip encoding-dialog replica. |
| Inspector / preview | Existing ordinary inspector remains visible after review. These filename fixtures do not establish image-preview fidelity or new inspector features. |
| Failure / saved state | Pending conversion, clean saved copy and case-collision diagnostics are visible; Apply is disabled for collisions. Unfocused native macOS chrome is reported as captured, without altering the pixels. The saved-result footer still uses generic plural wording for a single conversion. |

The [reference inventory](../../docs/reference/betterzip-6.md) retains the wider BetterZip acceptance gaps. This gallery verifies the filename workflow's stated scenes; it does not establish full UI parity, accessibility, drag/drop, every native control path, or unsupported ZIP writing variants.

## Selected conversion and native Save As on Windows

The [native Windows replay](https://github.com/stokaro/arcforge/actions/runs/47907225910)
used clean development packages from main `77c4f90f68252c473c5475193300f390337344fa`
and the same two-entry fixture as the Wayland replay. From the Win32 File
menu, both architectures reviewed one selected change, returned to the
same selected row on Escape, and staged exactly one conversion. Ctrl+Z
cleared it and Ctrl+Y restored it.

Ctrl+Shift+S opened the owned system Save As picker. The replay entered
the destination through the native File name field. The next Task Dialog
displayed that path and the local and central header changes. The test
confirmed the copy did not exist before Save Copy. After confirmation,
the new ZIP reopened on the original workspace. An independent ZIP
reader checked both UTF-8 flags and filename records, removed Unicode
Path extras, unchanged data and the other entry's unchanged metadata,
and valid CRCs. The source stayed byte-identical.

| Native session, light at 96 DPI | Selected review | System Save As | Save Copy in focus | Report and original artifact |
| --- | --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [Workspace](windows-x64/02-conversion-review.png) | [Picker](windows-x64/05-owned-save-as.png) | [Task Dialog](windows-x64/06b-save-copy-focused.png) | [Report](windows-x64/replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47907225910/artifacts/16098149962) |
| Windows 11 ARM64, build 26200 | [Workspace](windows-arm64/02-conversion-review.png) | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47907225910/artifacts/16097614097) | [Task Dialog](windows-arm64/06b-save-copy-focused.png) | [Report](windows-arm64/replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47907225910/artifacts/16097614097) |

The [reopened x64 copy](windows-x64/07-saved-copy.png) shows both entries
after saving. The retained frame sizes are 902 × 661 pixels with native
workspace chrome, 611 × 473 for the picker, and 373 × 269 for the Task Dialog.
The ARM64 reopening report passed. Its final image was captured during
the dialog-close fade, so the gallery uses the settled x64 image for the
result. An earlier replay reached the picker with matching behavior but
stopped at its UI Automation lookup. The keyboard path exercised the
visible picker and confirmed Save Copy on both architectures.

## Saved conversion on GNOME and Plasma Wayland

A [follow-up native replay](https://github.com/stokaro/arcforge/actions/runs/47909376046)
repeated the selected conversion on the same clean main packages. Ctrl+Shift+S
opened the GTK portal Save As on GNOME and the KDE portal Save As on Plasma.
The replay accepted the suggested ZIP filename and confirmed Save Copy in the
owned native alert. The new archive reopened on the original Wayland surface
and regained keyboard focus. The independent ZIP verifier matched the changed
local and central records, the unconverted entry, both payloads, and CRCs.
The source stayed byte-identical across all four runs.

| Session | System Save As | Save Copy in Light and Dark | Reports and original artifact |
| --- | --- | --- | --- |
| GNOME Shell 46, Mutter 46.2, ARM64 at 200% | [GTK picker](gnome-wayland-arm64/light-save-as.png) | [Light](gnome-wayland-arm64/light-save-review.png) · [Dark](gnome-wayland-arm64/dark-save-review.png) | [Light](gnome-wayland-arm64/light-save-replay.json) · [Dark](gnome-wayland-arm64/dark-save-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47909376046/artifacts/16100760242) |
| Plasma and KWin 6.6.7, x64 at 100% | [KDE picker](plasma-wayland-x64/light-save-as.png) | [Light](plasma-wayland-x64/light-save-review.png) · [Dark](plasma-wayland-x64/dark-save-review.png) | [Light](plasma-wayland-x64/light-save-replay.json) · [Dark](plasma-wayland-x64/dark-save-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47909376046/artifacts/16100462137) |

The original composed frames include the desktop and window controls
at 3000 × 1940 pixels on GNOME and 1600 × 1000 on Plasma. The GTK portal picker
kept its light surface in the dark-app run. The owned GTK confirmation and
the ArcForge window followed Dark. The KDE picker and confirmation both
followed the Plasma appearance. The artifacts include both picker appearances
and the reopened copy for each run.
