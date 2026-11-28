# ZIP filename evidence verification

Issue: [#21](https://github.com/stokaro/arcforge/issues/21), under [#7](https://github.com/stokaro/arcforge/issues/7).

Initial implementation baseline: `18c2140c667fa6fc5660167be3bb33798b8b2e46`.
Current-main baseline: `392941d714065026ba0b07a53d294e240a149baa`.
Verified integrated implementation and capture fix: `8cd88916b0b14158be1ea2bbd4d7d6f14c110712`.
The earlier standalone implementation was verified at `3d699dbd8a10b758d74ae544dd48717b8ee5f0ed`; the results below cover the later integration with provider capabilities and the CLI integrity/listing commands.

## Result

The shared core retains bounded original local and central filename evidence before resolving output paths. It exposes valid representations and diagnostics, distinguishes explicit selection from fallback/raw recovery, and binds the original local metadata to the source revision. Planning and extraction check the selected local structure and source identity before creating a destination.

The CLI exposes `--entry-name ID=CANDIDATE`, requiring `--metadata-revision`. The inspector uses the same policy and generation mechanism. Selecting a representation clears an old preview, preserves entry identity and revalidates staged edits. The filename inspector puts representation choices before the technical metadata.

The integration with main retains `ProviderRegistry` and `ArchiveSession`. `EntryStream::preflight_entries` is a mandatory object-safe method with no permissive default; shared extraction calls it without depending on ZIP. Both initial ZIP opening and the verified Save Copy result expose the combined central/local metadata revision. The CLI's test, SHA-256 and CSV commands retain their existing dispatch and capability checks.

## Final local gate

Environment: Linux x86-64, Rust **1.100.1**, locked workspace dependencies. Native linker/pkg-config prerequisites were supplied through the environment. An initial attempt without the Wayland pkg-config location failed; after correcting that environment, the final command completed with exit code **0**.

```sh
cargo xtask check
```

| Checks | Result |
| --- | ---: |
| Shared core | 114 passed |
| UI, including the native-capture feature | 59 passed |
| CLI archive integration | 18 passed |
| xtask | 40 passed |
| Other desktop/CLI entry-point tests | 16 passed |
| **Total** | **247 passed; 0 failed** |

The command also passed formatting, dependency boundaries, scoped skills, license notices, Clippy with denied warnings, and workspace builds with all features. The final whitespace check passed.

The first implementation was lost when the active executor directory disappeared before publication. Source and tests were reconstructed and the standalone gate passed 237 tests. Three unnecessary fixture clones identified by Clippy in the reconstructed tests were replaced with borrowed slices before that successful gate. After merging the newer main, the gate passed 246 tests at `7b5fd262a23a67c417b94f16d3e3c684eafaccab`. The subsequent capture interaction fix and regression passed the full 247-test gate recorded above. This report relies on the restored and integrated source's results.

## Regression coverage and review

The two initial defects were observed against the baseline: a local-only Unicode Path was ignored, and conflicting declarations were rejected only after destination creation. The restored suite contains 18 provider regressions and 20 filename-policy tests covering:

- Valid local-only/central-only declarations, strict UTF-8, header-specific CRCs, unsupported versions, duplicates, conflicts and invalid candidate IDs.
- Explicit selection of a local or central declaration, separate raw recovery, and deliberate header-qualified choices when original raw names disagree.
- Unchanged entry identity and original bytes; policy remapping after deletion and removal of obsolete selection after rename.
- Traversal and portable path collisions before output, and selected operational-header/descriptor preflight.
- Source replacement and local-only tampering with unchanged central bytes, length and restored modification time.
- Metadata/read/time/cancellation boundaries, masked-header rejection, multibyte Shift JIS `0x5c`, and sparse ZIP64 beyond 4 GiB under a 1 MiB read budget.

CLI tests exercise real processes and per-entry revision binding. UI tests exercise the actual radio control, generation/preview invalidation and staged rename preservation. Capture-state tests require a visible control and stable snapshot/revision/entry identity across the conflict and selected-name scenes.

An independent review after reconstruction found no confirmed blocking correctness issue. It checked the resolver, fixed-span local revalidation, source binding, placement preflight and the preservation assertions in the restored tests.

## Capture interaction regression

The [first PR CI run](https://github.com/stokaro/arcforge/actions/runs/46166522526), with checkout `563c920150da280d61dad58ff3728e2d2c756460`, passed the native macOS captures but timed out between filename scenes 14 and 15 on both Linux and Windows architectures. Compilation, tests and package verification had passed. In the failed Windows frame, the control had moved out of view after the readiness observation.

A focused test using the real capture Session, workspace and pointer queue reproduced the error: the queued click used an earlier radio position while egui continued smoothing the wheel input. The one-shot click then missed. The fix waits for an empty input queue and a finished scroll action before another wheel event, the pointer click, or screenshot readiness. Full-control visibility checks, the ordinary radio handler and the original deadline remain in force.

The bounded regression covers the observed 1280 × 800 Linux and 1024 × 768 Windows viewports. It verifies that press and release hit the current visible control, readiness has no pending input or scrolling, and the worker resolves the local Unicode name. The regression failed before the fix and passed afterwards; an independent review found no confirmed blocking issue. This headless regression does not replace the subsequent native CI run and image inspection.

## Native acceptance

The [completed native CI run 46168077422](https://github.com/stokaro/arcforge/actions/runs/46168077422), attempt **1**, passed all **9 jobs**, including native captures and release-bundle verification. The [filename evidence gallery](../../screenshots/zip-name-evidence/README.md) contains representative macOS 26, Windows x86-64 and Linux x86-64 scene pairs; its [verification matrix](../../screenshots/zip-name-evidence/verification-matrix.json) records all seven inspected capture variants.

The artifacts were produced from clean CI checkout `d23e61408a033ad28688d7e5b435f13062d4ff62`, tree `474906ef46ecd0e4fd6be8a93c60446d52a59c02`. That tree is identical to local source commit `55acfb8defa627a80eac51d44fd21add639fbfda` and published PR source commit `33b382c2bdb6990bea56bed65af42271d3b227e4`. The gallery and this final acceptance record are a later evidence-only documentation update; that later documentation tree is not the binary's recorded source. The local **247-test** gate above remains the local verification result for the implementation and capture fix.

All **7 artifact ZIPs** were checked against their GitHub API SHA-256 digests. The verifier checked the expected run/attempt, target, clean committed source, fixture bytes, scene image/metadata hashes, stable snapshot/revision/entry identities and unchanged fixture. All **14 PNGs** were visually inspected. They show the complete, unclipped representation control, the two initially unselected alternatives, and the subsequent selected local radio with `Local name.txt` in the archive row. Scene metadata confirms `conflict` → `resolved`, `filename_selected_candidate: null` → `local-unicode:0`, and zero pending renames/deletions.

| Capture coverage | Observed evidence |
| --- | --- |
| macOS 15 x86-64 and ARM64, plus macOS 26 ARM64 | Actual native windows with system chrome, verified AppKit ownership and native-window image hashes |
| Windows x86-64 and ARM64 | Real native application client-area frames; system window chrome is not included |
| Linux x86-64 and ARM64 | Real X11 application client-area frames in Xvfb with Mesa software OpenGL; no physical-display, Wayland or window-manager claim |

The two scenes use the original 210-byte fixture. Its SHA-256 is `772318f3536db2e0e4518762dc70a38a50e29a27308652fa3bbb8bcffb00b5ed`; both scenes retain it without an archive edit. Native capture uses a debug build with the `native-capture` feature and the production Glow backend. Release-bundle verification is a separate successful CI result; these screenshots are not presented as captures of the release binary. Binary hashes are producer reports checked for consistency, rather than independent inspection of downloaded executable bytes. Pointer dispatch is supported by the pinned capture source and focused interaction regression; the scene metadata directly records visibility and the resulting selection, without a separate pointer-event receipt.

The earlier [local startup attempt](../../screenshots/zip-name-evidence/linux-startup.json) failed before opening a window because the executor had no X11 or Wayland display; its [log](../../screenshots/zip-name-evidence/linux-startup.log) remains historical evidence, with no screenshot claimed for that attempt. The successful native CI and image inspection above complete the previously outstanding native evidence for this slice. Broader encoding decision UX, persistent preferences, writer preservation and overall BetterZip visual parity remain separate work.
