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

## Native acceptance still pending

The [native startup record](../../screenshots/zip-name-evidence/README.md) documents a real attempt to start the compiled capture binary. It failed before opening a window because this executor had no X11 or Wayland display. No screenshot is claimed. macOS and Windows native execution was unavailable locally.

The capture implementation adds scenes `14-filename-conflict` and `15-filename-selected`, uses the original 210-byte fixture, and checks actual control visibility, pointer-driven selection, stable identities and unchanged fixture hashes. The fixture SHA-256 is `772318f3536db2e0e4518762dc70a38a50e29a27308652fa3bbb8bcffb00b5ed`.

Native CI and visual inspection remain pending at the time of this local verification record. The issue and parent acceptance checkboxes remain open until the outstanding acceptance evidence is complete.
