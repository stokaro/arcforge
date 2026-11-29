# ZIP filename workflow delivery verification

Delivery: [PR #131](https://github.com/stokaro/arcforge/pull/131), merged as [847ecc46](https://github.com/stokaro/arcforge/commit/847ecc465ad35e2b89f75bd650c964d01e97928b), for #22, #23, #25, #74 and #75. The [acceptance manifest](../filename-workflow-verification.md) maps every original #7 fixture row to a named test and an explicit provider/platform limitation.

This record describes the PR #131 implementation and its pinned capture snapshot. The results and remaining scope below are historical; they do not validate later `main` revisions.

## Verified source and gates

- PR code head: [e9b61ba](https://github.com/stokaro/arcforge/tree/e9b61badba1c9036b2064488347598c547dce09f).
- Actual clean CI checkout: [6e69982159b884d4f5245df5a0e4ab033018809a](https://github.com/stokaro/arcforge/commit/6e69982159b884d4f5245df5a0e4ab033018809a).
- Both trees: `1e96a651acef153eb28bbf723606a70181a9c0fb`.
- [CI 46199105830, attempt 1](https://github.com/stokaro/arcforge/actions/runs/46199105830).
- [CodeQL analyses](https://github.com/stokaro/arcforge/actions/runs/46199101517) for Actions, Python and Rust.

All native release targets ran `cargo xtask check --target TARGET` with Rust 1.100.1 and the committed lockfile, followed by `cargo xtask package --target TARGET` and `cargo xtask verify-package --target TARGET`. The gate includes formatting, dependency boundaries, skill metadata, license notices, Clippy, workspace tests and build. The bundle-set job checks all six target inventories, checksums and source revisions.

| Required job | Result |
| --- | --- |
| ZIP filename interoperability | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147140589) |
| Native GUI macOS 26 ARM64 | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147140750) |
| Release target manifest | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147140983) |
| Native aarch64-pc-windows-msvc | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226108) |
| Native aarch64-apple-darwin | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226114) |
| Native x86_64-pc-windows-msvc | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226122) |
| Native x86_64-unknown-linux-gnu | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226133) |
| Native x86_64-apple-darwin | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226145) |
| Native aarch64-unknown-linux-gnu | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141147226157) |
| Complete release bundle set | [Success](https://github.com/stokaro/arcforge/actions/runs/46199105830/job/141148408667) |

PR #131 subsequently committed the original JSON evidence and verification documentation and removed the temporary read-only artifact-transfer jobs. Its production application, core, CLI, native shell, capture helpers, dependencies and toolchain matched the captured source. A test-only correction removed value interpolation from the profile-privacy assertion's failure diagnostic; its denylist and privacy conditions were unchanged. [PR #132](https://github.com/stokaro/arcforge/pull/132), merged as [ab592701](https://github.com/stokaro/arcforge/commit/ab592701ba2c82adf6516c169c842df655b04db3), later published the 30 original PNGs. This documentation update reconciles their gallery and publication metadata; the immutable run above remains the source of the images.

PR #131's final head [6114e6f5](https://github.com/stokaro/arcforge/tree/6114e6f5bf8b2eaf67421c50b78ad159a2bea6f3) passed all **14 checks**: [10 CI jobs](https://github.com/stokaro/arcforge/actions/runs/46206302599), [three CodeQL analyses](https://github.com/stokaro/arcforge/actions/runs/46206298276) and the separate [aggregate CodeQL check](https://github.com/stokaro/arcforge/runs/141169787559), which reported **No new alerts** and zero annotations. These are the implementation PR's results, not CI results for the later publication or documentation updates.

## Archive and independent-reader checks

The core/CLI suites exercise transactional Apply/Cancel/Reset, mixed and header-qualified policies, unchanged IDs, local-header/source replacement, bounded/stale profiles, duplicate ordinals, exact staged-intent binding, independent legacy-comment recovery, same-visible-name conversion, raw metadata/compressed payload preservation, cancellation and exclusive publication. Existing path-validation and malformed-extra cases remain in the acceptance manifest rather than being recreated.

The `ZIP filename interoperability` job runs `python3 scripts/verify_filename_conformance.py --cli target/debug/arcforge-cli --directory NEW_DIRECTORY`. It executes **32 fresh CLI processes**, with closed stdin and 20-second per-process bounds, across CP866, Windows-1251, CP850, EFS Unicode and selective duplicate ordinals. Locale environments are `C`, `en_US.UTF-8` and `ru_RU.UTF-8`. Exact bytes, flags, comments, unselected records, compressed payloads, source hashes and actual extracted names/content are asserted.

The [original conformance artifact](https://github.com/stokaro/arcforge/actions/runs/46199105830/artifacts/15285236320) includes `report.json` with the exact Python/zlib version, argv, locale, return status and source/output hashes. Artifact ID `15285236320`, GitHub API digest `sha256:6fb6f10fe3e333a52fd9974878c1a9d675ff42cdab879452f87cc5aca86a8e1d`. Its independent reader is Python `zipfile` using recorded explicit metadata encodings for legacy inputs and the default reader for the converted UTF-8 copies, with `infolist/read/testzip/extractall`. Invalid/conflicting Unicode extras and encrypted masking are outside that reader's equivalent policy; bounded Rust fixtures cover ArcForge's diagnostics and rejection behavior. Native scene 27 additionally verifies each saved copy with the exact Python version recorded in its platform manifest.

## Native interaction evidence

The [committed gallery](../../screenshots/zip-filename-workflow/README.md) commits 30 unmodified, visually inspected PNGs from the linked CI artifacts and 70 original scene JSON files across all seven capture variants. Each committed PNG was rechecked against its recorded SHA-256, byte length and dimensions before publication. Each `capture-run.json` records source/build/binary/fixture/runtime identity; the [matrix](../../screenshots/zip-filename-workflow/verification-matrix.json) ties them to job/artifact IDs and original hashes. macOS26, Windows x64 and Linux x64 were visually inspected. The other four targets have verified capture manifests/scene metadata; no visual review is claimed for their PNGs.

Scenes 19–23 cover preview, Escape Cancel, Remember, Apply, Reset and reopen. Scene 24 previews conversion; 25 verifies staging and Undo/Redo. macOS invokes the installed native Edit-menu item and verifies its command/history transition; Windows/Linux inject application keyboard events. Scene 26 captures and cancels the actual OS Save panel. Scene 27 separately uses the ordinary Save As worker to publish the deterministic fixture destination, reopens a clean document and independently verifies output. Scene 28 shows disabled Apply for case collisions. Source archives and executable hashes remain unchanged.

This sequence does not automate typing into the native Save dialog and clicking Save, physical macOS keyboard delivery, tooltip hover, dark native appearance, every desktop portal backend or hardware-GPU behavior. The embedded review is an ArcForge workspace adaptation; overall BetterZip fidelity remains tracked separately.

## Concrete failures corrected during validation

- The non-UTF-8 filesystem regression now probes the host's actual capability. Filesystems rejecting invalid bytes must return the typed path error without changing the source, destination sentinel or staging residue; a portable Unicode round trip is always checked. APFS is not assumed to accept arbitrary bytes.
- A Windows-only unused-mutable binding was removed without suppressing the lint. Package verification's command/capability catalog now includes the new CLI operations while retaining negative checks.
- Native screenshots exposed transparent/black filename surfaces. Opaque, padded theme backgrounds were added and the existing light/dark paint regression checks background coverage and unclipped labels.
- macOS capture now invokes the installed Edit-menu action and checks the expected queued command; it does not claim that a synthetic key-equivalent succeeded. The conversion Save As scene is explicitly captured as an AppKit sheet, preserving ownership/window checks.
- Linux's embedded font did not contain the new arrow glyph. Plain transition words, corrected singular/count labels and compact evidence with complete per-candidate tooltip details address the inspected presentation defects while preserving virtual rows and full paths. The background regression's expected banner text was updated to the corrected wording; its assertions remain intact.

## Aggregate CodeQL result

Successful analysis jobs only establish that results were produced and uploaded. The separate aggregate CodeQL check reported `Cleartext logging of sensitive information` in the profile-privacy test: its panic message included the current synthetic denylist value. The diagnostic is now constant, while every denylist entry and condition remains checked. No production credential or profile contents were logged by this test, and the finding was not suppressed or dismissed. The final [aggregate `CodeQL` check](https://github.com/stokaro/arcforge/runs/141169787559) passed with **No new alerts** and zero annotations; it is included in the historical 14-check result above.

## Remaining scope at PR #131

Writing remains limited to the documented classic-ZIP, unencrypted Stored/Deflate and supported-extra-field subset. ZIP64 writing, encryption, unknown write fields, in-place save and general add/move/payload-replacement/standalone comment-edit workflows remain separate work (#32/#33 and their provider prerequisites). Shared Preserve/UTF8 primitives are tested for those future consumers; their final integrated workflows are not claimed. Existing headless whole-archive Test satisfies the CLI acceptance slice; desktop #45 remains separate. Profiles bind metadata identity, not payload authenticity. The parent filename and editing epics remain open for their remaining integrated requirements.
