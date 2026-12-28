# Linux parity and reliability plan

[Gallery](README.md) · [Menu coverage](Commands.md) · [Existing native capture procedure](../../native-captures.md) · [Package notes](../../release.md)

**Goal.** A Linux user can complete the applicable Mac and Windows workflows, see the same scope, make the same consequential decisions and recover their work. Exact target names, metadata and host actions vary with filesystem and desktop capabilities. A visual match is neither required nor sufficient.

**Baseline.** Use the [reviewed source tree](https://github.com/stokaro/arcforge/tree/1106d2c4791f419b27187d34ae30fa0b817fdcfe). Record the revision actually tested. The following is a proposed acceptance suite. Existing scripts are starting points, not proof that all these cases already run.

## Evidence contract

Per run, record the case ID, source and fixture revision, OS and architecture, package, running display backend, compositor and shell, Xwayland availability, scale factor, locale, font and theme, file manager, relevant chooser and credential backend, storage type and feature probes. Include one timeline of user commands, operation IDs, owner IDs, dialogs, cancellation and terminal outcomes. Use synthetic paths and credentials. Remove real account identifiers, grants and secrets from logs and artifacts.

Use **pass**, **fail**, **blocked**, **not run** or **documented exception** for each case × environment. A blocked or unexecuted case cannot be green. An exception needs a specific missing prerequisite, visible explanation, working alternative and owner. Preserve the actual error alongside the normalized category. A backend outage cannot become an unsupported archive.

## Environment matrix

| Run | What it must demonstrate | Evidence to retain |
| --- | --- | --- |
| GNOME, native Wayland, Files | Portal owner and cancellation, activation, drop offer timing, IME, accessibility, dark appearance | Compositor capture, actual session type, observed portal, AT-SPI trace and persisted files |
| Plasma, native Wayland, Dolphin | Qt credential UI when installed, Settings menu, registered actions, scale transition, focus | Action origin, selected paths, actual handler and credential provider. A GNOME Keyring run on Plasma does not verify KWallet prompts. |
| X11, Xfce and Thunar | Window ID parenting, keyboard navigation, clipboard-only URI list, hover refusal and release outside | WM family, actual X11 backend, target-side file manifest and keyboard replay |
| Native Wayland without Xwayland | Launch, open, built-in preview, extraction, internal transfer, direct drag and absence of external file-list clipboard | Prove absence of the X server. Exercise a genuine Wayland client separately from an X11 client on Wayland. |
| Minimal session and missing services | No portal, no helper, no session bus, locked or absent secret store, no notification service, no file manager | One isolated failure at a time plus one combined run. Capture the route, count of prompts and remaining working operations. |
| Package coverage | DEB and RPM installations, relocated AppImage, Flatpak and Snap where distributed | Package-owned files, installed desktop entry, actual app ID, update and removal, associations retained, omissions explained |
| Hardware and rendering | Supported x86-64 and ARM64, integrated and discrete graphics where available, a software-rendering run and live mixed DPI | Actual renderer and scale. Do not equate headless layout with physical frame pacing or a compositor capture. |

Use a fast deterministic subset on changes to affected code. Run compositor, package, scale and large-data cases on the extended lane and before release. Rotate Nemo and a second X11 window manager for compatibility. Avoid multiplying unrelated axes. A bug on one configuration adds a pinned replay on that configuration.

## Required scenario replays

| ID and states | Reproduction | Automated assertion |
| --- | --- | --- |
| R01 · [A05](A.md#a05) [A06](A.md#a06) [N01](N.md#n01) [N02](N.md#n02) | Open one archive twice using the same profile. Repeat with a different profile and then without a session bus. Reject the activation request. | One dispatch per request. Keep identity per profile and display session. No stolen focus, lost work or repeated execution. |
| R02 · [A08](A.md#a08) [A09](A.md#a09) [E15](E.md#e15) [H30](H.md#h30) | Use a protected directory, wrong remembered value, locked keyring and successful one-time input. Repeat with no Secret Service. | Never persist a rejected password or log protected names. A working one-time path stays available. A failed remember action cannot invalidate the completed open. |
| R03 · [A10](A.md#a10) [A11](A.md#a11) [A13](A.md#a13) [A17](A.md#a17) | Remove a required volume, pick a wrong one, then the correct one. Repeat with missing ZIP directory and dependent WIM. | Reject incorrect parts, preserve previous selections and retain the correct distinction between unavailable, partial and corrupt content. Recovered listings cannot overwrite the source. |
| R04 · [B02](B.md#b02) [B04](B.md#b04) [B05](B.md#b05) [B06](B.md#b06) [B07](B.md#b07) [B19](B.md#b19) [N06](N.md#n06) | Provide two records with identical display paths and different contents. Select index 41, switch views, sort and hide the active column. | Keep that record’s bytes, preview, export and edit target. Collapse or filter out a member and check that invisible actions cannot fire. Compare the chosen physical identity in all views. |
| R05 · [B10](B.md#b10) [B12](B.md#b12) [B15](B.md#b15) [N05](N.md#n05) | Run archive search, Files search, input method composition and command search concurrently. Toggle filesystem hidden entries and cancel composition. | Query ownership is independent. A composed character cannot invoke a command. No stale background result or unintended extraction. |
| R06 · [C08](C.md#c08) [C09](C.md#c09) [C12](C.md#c12) [C13](C.md#c13) [C14](C.md#c14) [C16](C.md#c16) | Test entries at and just beyond 25 MiB and 64 MiB uncompressed. Switch selection or change the source during a slow read. | No automatic large read. A direct 4 KiB page stays explicitly unchecked. Bound decoded content independently. Superseded work never repaints, retains a copy or populates a stale digest. |
| R07 · [C10](C.md#c10) [C11](C.md#c11) [C21](C.md#c21) [C22](C.md#c22) [C27](C.md#c27) | Open an image with Space, navigate and exit. Read a PDF, switch to Hex and return. Inject a renderer failure on a verified document. | Reuse the correct checked data. Preserve focus and the last page. Keep extraction and appropriate byte views. Selection does not launch another program. |
| R08 · [D01](D.md#d01) [D03](D.md#d03) [D06](D.md#d06) [D07](D.md#d07) [D08](D.md#d08) [D09](D.md#d09) | Select three images. Set two conflicts with different choices. Add a directory at the third target after review. | Recheck only invalid choices, retain the first two valid ones. Cancel before dispatch leaves no new files. Confirm yields exactly the reviewed names and contents. |
| R09 · [D10](D.md#d10) [D11](D.md#d11) [D15](D.md#d15) [D21](D.md#d21) [L14](L.md#l14) [L15](L.md#l15) | Test empty filter, duplicate basenames, native path bytes, NFC/NFD, case-only differences, long components and a target equal to the archive. | Never expand an empty selection to all. Preserve native bytes and guard source identity. Apply measured destination behavior. Check for duplicate outputs before writes. |
| R10 · [D16](D.md#d16) [D17](D.md#d17) [D18](D.md#d18) [D22](D.md#d22) [D31](D.md#d31) | Exercise ext4 and a restricted target, an inherited group and ACL, symlinks, hard links, special records, unpaired AppleDouble and a shared directory lacking a safe replacement stage. | Validate actual target paths. No escaping outputs or new device nodes. Verify modes, umask, times and reported omissions. A failed stage leaves the old target intact. |
| R11 · [E01](E.md#e01) [E02](E.md#e02) [E05](E.md#e05) [E06](E.md#e06) [E07](E.md#e07) [E08](E.md#e08) [E14](E.md#e14) | Pause after a write. Activate another archive, trigger a question, resume, stop near final publication. Fail a post-action in a successful run. | Keep job and destination ownership. Exactly one terminal result. Report retained outputs from disk. Successful writes survive a failed follow-up. Retrying the follow-up never repeats extraction. |
| R12 · [F01](F.md#f01) [F03](F.md#f03) [F07](F.md#f07) [F10](F.md#f10) [F11](F.md#f11) [F12](F.md#f12) [F13](F.md#f13) | Set a split size, move back to short mode, block a single part, stop before publication and again during open-after-create. | Options survive presentation changes. Review every part. Never clobber another file. Stop before publication removes unpublished output. Cancellation after publication preserves the complete set. |
| R13 · [F02](F.md#f02) [F06](F.md#f06) [F17](F.md#f17) [F25](F.md#f25) [F26](F.md#f26) [F27](F.md#f27) | Run GTK and Qt password paths, preserve Linux filename distinctions, change an input, and reject a writer/destination mismatch. | No password in process arguments, history, preset or diagnostic. An omission is reported and cannot cause source deletion. Unavailable features have an explicit alternative. |
| R14 · [G03](G.md#g03) [G05](G.md#g05) [G06](G.md#g06) [G07](G.md#g07) [G09](G.md#g09) [G28](G.md#g28) | Exercise text undo, document undo, changed backing file, interrupted Direct Mode and a failure after verification. | Original bytes and pending history survive. A checked unpublished copy is recoverable. A pending close continues only once following success. |
| R15 · [G10](G.md#g10) [G11](G.md#g11) [G12](G.md#g12) [G13](G.md#g13) [G14](G.md#g14) [G24](G.md#g24) [G30](G.md#g30) | Save an externally edited member after moving it. Save a nested archive with its parent changed. In another run cut across two documents and invalidate the source. | Recheck the approved version, stage only the intended member. Preserve a safe verified child. No source deletion until the right destination commits and the source is revalidated. |
| R16 · [H01](H.md#h01) [H02](H.md#h02) [H03](H.md#h03) [H04](H.md#h04) [H05](H.md#h05) [H06](H.md#h06) [H14](H.md#h14) [H15](H.md#h15) | Test damaged data, a recoverable RAR set, a lossy conversion, cleanup, three listing scopes and a mailbox missing an attachment. | Check complete and partial coverage, new-copy publication and original hashes. Require disclosed loss acceptance. Assert exported row IDs and correct affected message. |
| R17 · [I01](I.md#i01) [I03](I.md#i03) [I04](I.md#i04) [I07](I.md#i07) [I12](I.md#i12) [I13](I.md#i13) [I14](I.md#i14) | Mount a top-level ZIP twice, browse a nested sibling using its ! address, hold a reader, unmount the other path, then replace the source. | Mount paths stay distinct, nested browsing leaves the stored ZIP intact. Busy mount survives. Changed source stops stale reads. Validate helper termination separately from readiness. |
| R18 · [I09](I.md#i09) [I10](I.md#i10) [I11](I.md#i11) [I15](I.md#i15) [I29](I.md#i29) | Run a public listing with locked contents, encrypted names, denied FUSE access and restricted packages. | Refuse protected reads unless newly approved for this mount. No background password prompts. Explain helper and package limitations. Keep direct browsing and extraction available. |
| R19 · [I16](I.md#i16) [I17](I.md#i17) [I18](I.md#i18) [I19](I.md#i19) [I20](I.md#i20) | Invoke file manager actions with one ZIP and multiple inputs. Delay the URI list until the pointer stops. | Normal double-click stays with the user's default. Resolve one real drop target. Staged work remains owned by the original document. No duplicate creation draft. |
| R20 · [I21](I.md#i21) [I22](I.md#i22) [I23](I.md#i23) [I24](I.md#i24) [I25](I.md#i25) | Test X11 and native Wayland drop, early hover requests, cancellation, missing confirmation and a file clipboard with no text. Repeat without Xwayland. | Verify files from the receiver side. Sent paths are insufficient to prove delivery. Cancel cleans hover copies. Unsupported external clipboard cannot disable internal copy, ordinary text or extraction. |
| R21 · [I26](I.md#i26) [I27](I.md#i27) [L19](L.md#l19) | Launch a handler, cancel the chooser, lose the delivery response and hide FileManager1. | Release an unused copy. Preserve an uncertain handoff without a second launch. Reveal the actual directory or offer a copyable local path. |
| R22 · [J07](J.md#j07) [J16](J.md#j16) [J18](J.md#j18) [J20](J.md#j20) [J21](J.md#j21) [J27](J.md#j27) [K02](K.md#k02) | Import invalid presets, change a locally approved program, open newer preferences, lock the keyring and fail diagnostic copy. | No partial import, action or lost configuration. Revoked approvals require a deliberate new choice. Pasteboard success is reported only after acceptance. |
| R23 · [L01](L.md#l01) [L02](L.md#l02) [L03](L.md#l03) [L04](L.md#l04) [L05](L.md#l05) [L06](L.md#l06) [L07](L.md#l07) [L10](L.md#l10) | Simulate pre-dialog portal failure, cancellation, malformed Save response, broker restart and parent destruction. | Only an eligible startup failure can invoke a fallback. Cancel ends the request. Reject stale or unreadable responses. No second picker, orphan, invisible wait or write. |
| R24 · [L08](L.md#l08) [L09](L.md#l09) [L11](L.md#l11) [L12](L.md#l12) [L13](L.md#l13) | Revoke a portal grant, supply a non-local location, remove a destination mid-write and exceed quota during publication. | No inferred host path, writes to an uncovered mount point or false success after a failed final flush. Recover the draft and correct original. |
| R25 · [M01](M.md#m01) [M02](M.md#m02) [M03](M.md#m03) [M05](M.md#m05) [M10](M.md#m10) [M11](M.md#m11) [M15](M.md#m15) | Resize and reverse both panes, release a rubber-band selection outside the window, change scale at 100%, 125%, 150% and 200% while a dialog owns focus. | No stuck capture, auto-scroll or jumps. Restore independent preferred widths. Check pointer targets and accessibility bounds at the actual scale. |
| R26 · [M06](M.md#m06) [M08](M.md#m08) [M09](M.md#m09) [M14](M.md#m14) [M16](M.md#m16) | Walk keyboard-only through overflow, archive, preview and extraction. Move the Orca cursor within a range. Change theme and contrast. | Read actual role, label, value, bounds, actions and focus transitions. No silent loss of range or keyboard trap. Keep automatic preview announcements quiet. |
| R27 · [G06](G.md#g06) [N07](N.md#n07) [N08](N.md#n08) [N09](N.md#n09) | Quit with a running job, dirty document and changed decrypted editor copy. Cancel each decision once, then complete. | Stop only the intended work. Preserve every unresolved owner on Cancel. No lost editor change, double prompt, leaked credential or duplicate terminal event. |

## Compare outcomes, not pixels

1. Use the same synthetic archive bytes on all platforms. Attach the source digest, provider, interpretation and immutable record IDs. Include empty directories and repeated path labels. Reopen each created output with an independent reader where available.
2. Collect a manifest per test directory before and after the operation, without following symlinks. Record relative native path bytes, object type, size, content digest, link target, effective mode and supported time precision. Track omissions, errors and retained staged output separately. Include reads made through the file manager and through the CLI.
3. Compare expected user decisions, counts, resulting tree, selected IDs, terminal status, remaining work and side effects. Keep host-specific facts as typed observations. Explicitly approve only documented differences in names, ownership, permissions, timestamp granularity, platform metadata and native services. Never normalize away data loss, silent replacement or an unexpected file.
4. Insert deterministic barriers at after-plan, first-write, before-publication, after-verification and pending-handoff. Mutate the fixture or cancel there. Wait for the actual worker event and durable output. Avoid fixed sleeps and guessed timing. Check a second invocation for leaked state.
5. For performance, compare the pinned build and candidate on the same host, build mode, renderer and fixture. Measure first useful listing, time until input is accepted, input-to-frame latency, peak RSS, temporary disk, descriptors, tasks, time to cancellation acknowledgement and time to cleanup. Exercise 1k and 100k entries, deep trees, repeated open/close, long solid reads and large images. Separate cold and warm runs. Publish medians, p95 and the outliers. Establish a repeatable baseline before setting numerical regression gates.

## Existing automation to extend

- [CI and package jobs](../../../.github/workflows/ci.yml)
- [Linux desktop services](../../../.github/workflows/linux-desktop-services.yml)
- [Wayland workspace probe](../../../.github/workflows/probe-arcforge-wayland-workspace.yml)
- [Compositor activation](../../../.github/workflows/probe-wayland-document-activation.yml)
- [Desktop replays](../../../scripts/run_linux_desktop_replay.sh)
- [Portal and service checks](../../../scripts/check_linux_desktop_services.py)
- [No picker backend](../../../scripts/check_x11_picker_no_backend.py)
- [Drop input](../../../scripts/check_linux_native_file_drop.py)
- [Drop output](../../../scripts/check_linux_drag_out.py)
- [File clipboard](../../../scripts/check_linux_file_transfer.py)
- [Mounted archive verification](../../../scripts/verify_linux_archive_mount.py)
- [Nested archive navigation](../../../scripts/check_x11_nested_archives.py)
- [Keyboard workflow](../../../scripts/check_linux_keyboard_workflow.py)
- [Accessibility audit](../../../scripts/linux_accessibility_audit.py)
- [Input method](../../../scripts/check_linux_ime_search.py)
- [Monitor scale](../../../scripts/check_gnome_monitor_scale.py)
- [Large index](../../../scripts/check_wayland_large_index.py)
- [Large preview](../../../scripts/check_wayland_large_preview.py)
- [AppImage](../../../scripts/check_linux_appimage.sh)
- [DEB](../../../scripts/check_linux_deb_install.sh)
- [RPM](../../../scripts/check_linux_rpm_install.sh)

Retain screenshots as evidence of layout, real speech traces as evidence of announcements, and filesystem artifacts as evidence of output. [verify.py](verify.py) checks only design coverage and assets. It cannot certify application behavior.
