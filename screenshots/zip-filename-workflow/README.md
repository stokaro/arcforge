# Reviewed ZIP filename decisions and UTF-8 copies

Original ArcForge captures for [PR #131](https://github.com/stokaro/arcforge/pull/131), covering issues #22, #23, #25, #74 and #75. All **30 original PNGs retained in the linked CI artifacts** (ten each on macOS 26, Windows x64 and Linux x64) were inspected at their original dimensions. They are unmodified output from the running native application and operating-system capture helpers.

Captured PR head: [e9b61ba](https://github.com/stokaro/arcforge/tree/e9b61badba1c9036b2064488347598c547dce09f). The actual CI checkout is [6e69982](https://github.com/stokaro/arcforge/commit/6e69982159b884d4f5245df5a0e4ab033018809a), whose tree `1e96a651acef153eb28bbf723606a70181a9c0fb` is identical to that head. [CI run 46199105830](https://github.com/stokaro/arcforge/actions/runs/46199105830), attempt 1, completed successfully. Every manifest records clean source and unchanged executable hashes before/after capture. This gallery's publication adds evidence/documentation and removes temporary read-only evidence-transfer jobs; it does not change the captured application or capture-driver source.

The [verification matrix](verification-matrix.json) records all seven native variants, original file hashes, build commands, fixture, runtime and artifact provenance. Original scene JSON and `capture-run.json` are retained for each variant. The original manifests also reference earlier scenes 01–18 kept in their linked CI artifacts; those files are outside this gallery's selected subset.

## Image publication status

The exact source PNGs have been checked and visually reviewed. Publishing the 30 PNGs in this public repository is pending explicit image-publication approval. This topic currently commits the original JSON evidence and hash matrix; the original images remain in the linked CI artifacts. No blocked image is substituted, redrawn or encoded into another repository file.

## Actual native Save As panels

Scene 26 opens and captures the operating system's Save As panel and verifies its cancellation. Scene 27 subsequently supplies a deterministic fixture destination to the ordinary Save As worker and verifies the resulting archive. These are separate checks: the driver does not type a filename and click the native Save button.

### macOS 26 ARM64

[Actual macOS 26 ARM64 Save As — original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070)

1280 × 884 pixels; `/usr/sbin/screencapture -x -o -l`. Original PNG SHA-256: `dd613c88902a387988ac7eda03c83423db9c14c3671e5e3c0d142af29dfc3404`. See the [original capture manifest](macos-26-aarch64-apple-darwin/capture-run.json) for ownership, bounds and cancellation.

### Windows x64

[Actual Windows x64 Save As — original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975)

611 × 473 pixels; `System.Drawing.Graphics.CopyFromScreen (SRCCOPY)`; desktop-copy. Original PNG SHA-256: `ffe94e01e68f146226895783645c263b80a61a7db142b1a0f68cdceb9993fc8b`. See the [original capture manifest](x86_64-pc-windows-msvc/capture-run.json) for ownership, bounds and cancellation.

### Linux x64

[Actual Linux x64 Save As — original CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359)

1098 × 847 pixels; `X11 XGetImage of visible Openbox frame bounds; Pillow PNG encoding`. Original PNG SHA-256: `a339f17cc5d243fc50466f22c873b5fcb7f129528c0a5a369cdd181f8e0a955e`. See the [original capture manifest](x86_64-unknown-linux-gnu/capture-run.json) for ownership, bounds and cancellation.

## Interaction sequence

| Scene | Action and checked result | macOS 26 | Windows x64 | Linux x64 |
| --- | --- | --- | --- | --- |
| 19 — Group preview | CP850 proposed for the selected group; declared Unicode and outside entries retain their policy. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 20 — Cancel | Escape restores the original policy, clean document and selected IDs. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 21 — Remember | Pointer enables Remember; Command/Ctrl+Enter applies the explicit choice without dirtying the archive. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 22 — Reset | Reset and Apply return to Automatic for browsing; unresolved placement remains blocked. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 23 — Restore | Reopen restores the verified saved profile. Fresh-process behavior is tested separately in core/CLI. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 24 — Conversion preview | Name/comment/flag/Unicode-extra effects are visible before staging. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 25 — Undo/Redo | One staged conversion is undone and redone; selected IDs and source bytes remain stable. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 26 — Native Save As | Actual operating-system Save panel is captured with ownership checks and then cancelled. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 27 — Saved copy | The normal Save As worker publishes the fixture copy; the reopened document is clean and Python verifies the output. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |
| 28 — Collision | Case-conflicting paths are visible and Apply is disabled. | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285116070) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285505975) | [CI artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15284504359) |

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
