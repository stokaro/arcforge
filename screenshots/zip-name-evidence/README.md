# ZIP filename evidence

Actual ArcForge captures for [#21](https://github.com/stokaro/arcforge/issues/21), under [#7](https://github.com/stokaro/arcforge/issues/7). Both filename scenes passed on all seven native CI environments; all fourteen images were inspected. The macOS 26, Windows x86-64 and Linux x86-64 pairs below preserve the original PNG bytes.

## Verified source and run

- [CI run 46168077422](https://github.com/stokaro/arcforge/actions/runs/46168077422), attempt **1**: all nine jobs succeeded, including six release targets, the additional macOS 26 GUI job and the complete release bundle check.
- Clean CI checkout: `d23e61408a033ad28688d7e5b435f13062d4ff62`, the PR merge of head `33b382c2bdb6990bea56bed65af42271d3b227e4` with main `392941d714065026ba0b07a53d294e240a149baa`.
- Source tree: `474906ef46ecd0e4fd6be8a93c60446d52a59c02`, independently compared with reviewed local commit `55acfb8defa627a80eac51d44fd21add639fbfda` and the published head. Subsequent gallery and verification-document changes do not change the captured application or fixture.
- Build: `cargo build --locked --target <target> -p arcforge --features native-capture`, debug profile, production eframe Glow renderer. These are capture builds, not packaged release executables.
- Driver: [`cargo xtask gui-capture`](../../docs/native-captures.md), using the ordinary archive worker and inspector radio handler.

Each original ZIP's size and SHA-256 matched the GitHub artifact API. An independent verifier checked the clean source/run/attempt, source-pinned producer and fixture, completed capture, image/scene hashes and paired identities. Both PNGs from every target were then inspected at their actual dimensions. [verification-matrix.json](verification-matrix.json) records all seven artifact IDs, hashes, runtimes and states. Each gallery target also includes complete derived provenance. Original artifacts remain attached to the CI run subject to GitHub retention.

## Fixture and interaction

The original 210-byte archive comes from [generate_name_evidence_fixture.py](../../scripts/generate_name_evidence_fixture.py), with exact bytes retained in [zip-name-evidence.hex](../../tests/fixtures/zip-name-evidence.hex). Its SHA-256 is `772318f3536db2e0e4518762dc70a38a50e29a27308652fa3bbb8bcffb00b5ed`.

Both raw names are `legacy.txt`. Each header has a valid version-1 Unicode Path field whose CRC matches its own raw name, but the Unicode names disagree: `Local name.txt` and `Central name.txt`.

1. **Conflict:** open through the worker, expand filename metadata and scroll until both candidates are visible. The row displays `Central name.txt`; neither alternative is selected and the model remains unresolved.
2. **Selection:** wait for queued input and smooth scrolling to finish, then deliver pointer press/release to the visible local radio. Wait for the ordinary policy worker. The radio becomes selected and the row displays `Local name.txt`.

Across each pair, provenance records `conflict` → `resolved`, candidate `null` → `local-unicode:0`, two candidates, stable snapshot/revision/entry ID `0`, no staged edits and unchanged fixture bytes. The revision is `a8042a490483dc06420c8c2de8d8f5042d0469547ad96134c20022065c4abec6`. Snapshot/process IDs are stable within a pair, not across independent jobs. The visible controls and changed name are present in the pixels; no separate conflict-warning banner is visible in these scrolled inspector views.

The current integrated harness names these scenes `17-filename-conflict` and
`18-filename-selected`, after listing export and CP850. The original artifacts
and source snapshots below retain their historical scene numbers 14 and 15.

## Gallery

All frames use light theme and scale 1. Viewports report `focused: false`; active-window styling is outside this evidence.

### macOS 26 ARM64 — native window

macOS **26.7.2**, build `25G332`, native desktop. The **1280 × 884** images include actual AppKit chrome; the client area is 1280 × 832. Typography uses system SFNS regular/semibold. Window controls have the recorded inactive appearance. [Capture provenance](macos-26-aarch64-apple-darwin/capture-provenance.json).

![Conflicting Unicode names on macOS 26](macos-26-aarch64-apple-darwin/01-filename-conflict.png)

![Local Unicode name selected on macOS 26](macos-26-aarch64-apple-darwin/02-filename-selected.png)

### Windows x86-64 — application client area

Windows `10.0.26100.33828`, image `win25-vs2026`, CI Mesa software rendering. **1024 × 768** client pixels, Segoe UI regular/semibold; system chrome is outside the capture. Candidate labels wrap but remain fully readable. [Capture provenance](x86_64-pc-windows-msvc/capture-provenance.json).

![Conflicting Unicode names on Windows](x86_64-pc-windows-msvc/01-filename-conflict.png)

![Local Unicode name selected on Windows](x86_64-pc-windows-msvc/02-filename-selected.png)

### Linux x86-64 — application client area

Ubuntu 24, kernel `7.0.0-1020-azure`, Xvfb X11 with Mesa software OpenGL requested. **1280 × 800** client pixels, embedded Open Sans regular/semibold. This virtual-display capture excludes a window-manager frame and does not establish physical-display behavior. [Capture provenance](x86_64-unknown-linux-gnu/capture-provenance.json).

![Conflicting Unicode names on Linux](x86_64-unknown-linux-gnu/01-filename-conflict.png)

![Local Unicode name selected on Linux](x86_64-unknown-linux-gnu/02-filename-selected.png)

## Full native matrix

Every row passed artifact/source/fixture/state verification and inspection of both images in the run above.

| Environment | Observed OS | Pixels | Capture | Artifact ID |
| --- | --- | --- | --- | --- |
| macOS 26 ARM64 | 26.7.2 (`25G332`) | 1280 × 884 | Native window | `15272393252` |
| macOS ARM64 | 15.8.2 (`24H232`) | 1280 × 880 | Native window | `15271923731` |
| macOS x86-64 | 15.7.9 (`24G830`) | 1280 × 880 | Native window | `15272507805` |
| Windows ARM64 | `10.0.26200.9974` | 1024 × 768 | Client area | `15272184499` |
| Windows x86-64 | `10.0.26100.33828` | 1024 × 768 | Client area | `15272234374` |
| Linux ARM64 | Ubuntu 24, kernel `7.0.0-1020-azure` | 1280 × 800 | Client area / Xvfb | `15272214201` |
| Linux x86-64 | Ubuntu 24, kernel `7.0.0-1020-azure` | 1280 × 800 | Client area / Xvfb | `15272581130` |

## Visual findings and limits

Both alternatives and their radios remain inside the inspector in every reviewed frame. The selected scene shows the local choice and changed table name; on macOS the Info heading changes too. The control no longer moves outside the visible area between readiness and capture.

The [BetterZip reference inventory](../../docs/reference/betterzip-6.md) remains the broader comparison. This feature retains the existing toolbar, three-pane workspace, alternating rows, Info and Preview. The filename control is an ArcForge adaptation without a matching reference-app control. These two scenes do not establish equivalence of toolbar/titlebar, typography, proportions, rows, inspector or preview. Narrow table columns still truncate some values; lower codec/recovery controls are not fully shown at this scroll position.

Model state, unchanged bytes and stable identities come from accompanying records. Pointer delivery is supported by the pinned driver source and resulting selection; scene metadata has no separate input-event receipt. The producer reported an unchanged executable hash before/after capture; executable bytes were not independently downloaded.

Coverage is limited to this small fixture, light mode, 1× scale and the observed CI runtimes. It does not establish all encodings, long-name layouts, accessibility, dark mode, physical GPU behavior or release-executable rendering. Broader encoding preview/group selection is [#22](https://github.com/stokaro/arcforge/issues/22); writer metadata preservation is [#25](https://github.com/stokaro/arcforge/issues/25).

## Earlier failures and correction

The [first PR CI run](https://github.com/stokaro/arcforge/actions/runs/46166522526) passed macOS capture but timed out between filename scenes on both Windows and Linux architectures. Smooth scrolling moved the radio after its position was queued for clicking. The corrected driver waits for settled scrolling and an empty input queue before another pointer action or readiness. A regression reproduced the miss; the corrected driver passed it at both observed viewport sizes. The successful run above includes that fix. See the [verification report](../../docs/verification/zip-filename-evidence.md).

Before publication, a local Linux startup at source `3d699dbd8a10b758d74ae544dd48717b8ee5f0ed` failed with exit code **1** because the executor had no X11 or Wayland display. It produced no image. The [raw output](linux-startup.log) and [runtime record](linux-startup.json) remain historical evidence. Executable SHA-256 `bdfb37c1b53af237921ccaea87412d0c4646975b68172a0d8f2de358ec2d4c45` belongs only to that attempt; its shared build-output path is mutable and the binary was not retained as an immutable artifact.
