# ZIP filename workflow verification

This manifest maps the original acceptance rows of [#7](https://github.com/stokaro/arcforge/issues/7) to executable checks. The integrated delivery covers [#22](https://github.com/stokaro/arcforge/issues/22), [#23](https://github.com/stokaro/arcforge/issues/23), [#25](https://github.com/stokaro/arcforge/issues/25), [#74](https://github.com/stokaro/arcforge/issues/74) and [#75](https://github.com/stokaro/arcforge/issues/75). Existing decoder/header tests remain the authority for their original cases; the new tests exercise the connections between decisions, persistence, edits and placement.

## Fixture manifest

Rust fixtures are constructed from independent byte-level headers in isolated temporary directories. No production ZIP writer generates the expected input. The Python suite uses Python's ZIP writer and equal-length raw-header substitutions; its output parser and reader are independent of the Rust provider.

| Original #7 row | Executable evidence | Assertions and limitation |
| --- | --- | --- |
| ASCII; EFS Cyrillic/CJK/emoji; composed/decomposed names | `names::tests::strict_decoding_does_not_split_multibyte_names_switch_bom_or_normalize`; `filename_decision_tests::group_preview_is_transactional_and_normal_fallback_preserves_declared_unicode`; Python conformance | Exact Unicode, provenance, unchanged declared Unicode in a mixed group, actual extracted paths/content. Comparison normalization never changes stored names. |
| Local-only/central-only Unicode Path | `names::tests::local_only_unicode_is_validated_against_local_bytes_and_resolved`; `provider_tests::local_name_evidence::local_only_unicode_is_resolved_before_planning_and_placement` | Source bytes, header-qualified candidates, CRC/version/UTF-8, output path. |
| Bad CRC/version/truncation/invalid/repeated/conflicting fields | `names::tests::unicode_fields_require_supported_version_crc_bounds_and_strict_utf8`; `repeated_unicode_fields_keep_offsets_and_distinguish_agreement_from_conflict`; `candidate_overflow_blocks_automatic_resolution_and_retains_requested_late_candidate`; `filename_decision_tests::conflicting_header_declarations_require_a_header_qualified_choice` | No replacement characters, silent fallback, hidden ordinal loss or unbounded candidate list. Python is not an oracle for these variants. |
| CP437/866/1251/850 and ambiguous valid UTF-8 | `names::tests::single_byte_codecs_match_independent_vectors_for_every_byte`; `ambiguous_valid_utf8_is_provisional_until_an_explicit_choice`; `filename_decision_tests::explicit_cp437_accepts_the_current_name_without_rewriting_it`; Python conformance | Full byte mappings, explicit acceptance, raw bytes, codec/state/provenance, fresh-process CLI results. |
| Mixed legacy entries and declared Unicode | `filename_decision_tests::heterogeneous_policy_preview_uses_one_scope_and_preserves_original_policy`; `utf8_tests::mixed_cp866_windows1251_cp850_and_declared_unicode_round_trip_with_explicit_comments`; UI controller tests | Per-ID scope and fallback precedence, unchanged Unicode, stable identities, independent comment codecs. |
| Incorrect EFS/conflicting declarations and recovery | `names::tests::declarations_survive_fallback_but_explicit_recovery_uses_original_bytes`; `filename_decision_tests::invalid_declaration_requires_a_valid_concrete_recovery`; `utf8_tests::invalid_efs_comment_requires_recovery_and_strict_decoding_never_replaces_bytes` | Filename and comment recovery are separate decisions; no generic Continue bypass. |
| Local/central mismatch; masked encrypted headers | `names::tests::raw_header_mismatch_survives_fallback_and_recovery_until_header_qualified_selection`; `undefined_language_extension_and_oversized_public_inputs_remain_bounded`; provider capability tests | Explicit candidate choice; bit-13 masked headers and encryption remain unsupported. Listing an encrypted directory is not payload support. |
| Multibyte 0x5c; unsafe/NUL/duplicate/case/normalization paths | `provider_tests::multibyte_filename_is_decoded_before_extraction_path_validation`; `filename_decision_tests::preview_validates_decoded_paths_before_any_placement`; `preview_rejects_case_normalization_file_and_directory_collisions_including_outside_scope`; extraction regressions | Decode first, preserve ordinals, reject unsafe placement and collisions with unselected records before output. |
| Open/choose/close; remember/reopen; replaced source | `filename_profiles::tests::reading_is_opt_in_and_reopen_copy_rename_restore_the_same_explicit_policy`; `same_path_replacement_reordered_duplicates_and_local_only_changes_are_stale`; CLI `explicit_profile_restores_in_new_process_and_never_becomes_ambient_history`; native scenes 19–23 | Source hash unchanged; copy/rename uses metadata identity; same path alone never restores choices; fresh process and local-header checks. |
| Replace one payload or delete another legacy record | `provider::representation::tests`; `utf8_tests::raw_copy_keeps_untouched_conflicting_names_invalid_extras_and_comments_without_a_decision`; existing raw rewrite fixtures | Shared Preserve/UTF8 serialization primitives and real delete/rename/conversion writer preserve original headers/comments/payloads. General payload replacement (#33) and move/add/comment-edit UI (#32) are not implemented; their final integrated path remains pending. |
| Rename/UTF-8 conversion; legacy comments; stale Unicode extras | `utf8_tests::unicode_comments_are_resolved_independently_and_changed_unicode_fields_are_removed`; `invalid_or_conflicting_unicode_comment_metadata_requires_explicit_raw_recovery`; `converted_copy_uses_the_shared_cancel_source_change_and_exclusive_commit_boundary`; Python conformance | Both name/flag headers, comments, CRC-bound extras, compressed payloads, EOCD bytes; explicit codec/recovery; cancellation/source-change/destination-race preservation. |
| Duplicate names, staged edits, interpretation change | `filename_decision_tests::reset_keeps_staged_names_deletions_and_ids_and_requires_a_new_placement_decision`; `utf8_tests::policy_reset_keeps_explicit_conversions_and_renames_bound_to_the_same_entry`; Python selective-duplicate scenario; UI Undo/Redo tests | IDs survive; staged representation intent survives Automatic reset; unrelated unresolved records remain raw-preserved; stale prepared decisions cannot replace newer edits. |
| Headless list/test/extract, with/without choice | CLI `filename_workflows` suite; existing integrity tests; Python conformance | Whole-archive **Test** checks payload CRC by ID even for unresolved names; extraction with `--names stop` emits IDs/options/revision with closed stdin and creates no output on preflight failure, and ordinary extraction checks both payloads, the raw Unix name where supported and the reported CP437 interpretation otherwise. A DOS ZIP exercises the reporting path on all platforms. Uses the existing headless #45 slice; desktop Test remains separate work. |

## Bounded verification commands

Fast iteration, with the pinned Rust toolchain and lockfile:

```sh
cargo test --locked -p arcforge-core filename_decision_tests
cargo test --locked -p arcforge-core filename_profiles
cargo test --locked -p arcforge-core utf8
cargo test --locked -p arcforge-cli --test filename_workflows
cargo test --locked -p arcforge-ui-egui --lib
```

Before publishing executable changes, run `cargo xtask check`. Its normal core/CLI/UI suites include these regressions on all six supported native targets. The full job timeout is 45 minutes on most runners and 60 minutes on Intel macOS to accommodate cold builds and cache upload. Individual operations retain the core's read, output, and time limits.

The independent suite is headless:

```sh
cargo build --locked -p arcforge-cli
python3 scripts/verify_filename_conformance.py \
  --cli target/debug/afc \
  --directory target/filename-conformance
```

The directory must be new. Each subprocess has closed stdin, explicit options, a 20-second limit and captured output. The suite runs 38 fresh CLI processes across CP866, Windows-1251, CP850, EFS Unicode and selective duplicate ordinals. It exercises locale environments `C`, `en_US.UTF-8` and `ru_RU.UTF-8`; explicit policy must give the same Unicode regardless of installed locale support. It compares compressed payload bytes and raw unaffected records, verifies comments/flags with an independent header parser, then calls Python `ZipFile.infolist/read/testzip/extractall` and checks actual output paths/content. It records the exact Python/zlib versions, platform, source commit, working-tree status, argv, locale, return codes and source/output SHA-256 in `report.json`.

CI's **ZIP filename interoperability** job runs this suite in a 10-minute job and retains the report and small generated archives for 14 days. Python's lack of an equivalent policy for invalid/conflicting Unicode extras or encrypted masking is an explicit limitation, not a successful compatibility result. Large/sparse/bomb-limit cases remain bounded Rust fixtures, without committed huge binaries.

## Native interaction evidence

The existing native driver retains scenes 01–18 and adds scenes 19–28, generated by `scripts/generate_filename_workflow_fixture.py`:

| Scene | Actual interaction and checked state |
| --- | --- |
| 19 filename group preview | Mixed legacy/declared Unicode selection; complete before/after paths; selected IDs and untouched source. |
| 20 cancelled | Escape cancels preview; policy, selection and clean state remain. |
| 21 remembered | Pointer enables Remember; Command/Ctrl+Enter applies group choice, preserving declared Unicode and the outside entry. |
| 22 reset | Reset followed by Command/Ctrl+Enter restores Automatic for browsing without rewriting bytes. |
| 23 restored | Reopen consumes the output-local remembered store; verified policy and IDs return. Core/CLI separately cover a new process. |
| 24 conversion preview | Before/after names and entry-comment/flag/Unicode-extra effects. |
| 25 conversion staged | Confirmation dirties the document; native Edit-menu Undo/Redo on macOS and Ctrl+Z/Shift+Ctrl+Z on Windows/Linux restore the checked states. The input path is recorded. |
| 26 conversion Save As | Actual system Save dialog; native window pixels and ownership metadata are required on macOS, Windows and Linux. |
| 27 conversion saved | Shared Save As publishes a new copy; source unchanged, clean new document, independent Python verification of converted/untouched entries. |
| 28 collision | Case-colliding paths are visible; Apply is disabled. |

Run `cargo xtask gui-capture --directory NEW_DIRECTORY` in a real native session. Linux CI supplies Xvfb, Openbox and the GTK XDG FileChooser portal. The application has a 180-second deadline, the external driver 210 seconds and each scene acknowledgement 45 seconds. Seven capture jobs cover six OS/architecture targets plus macOS 26 ARM64. Missing native panel images fail the relevant capture. Renderer client-area images are labelled separately from OS window captures; see [capture provenance](native-captures.md).

The [native screenshot gallery and capture record](../screenshots/zip-filename-workflow/README.md) and [delivery verification record](verification/zip-filename-workflow.md) contain the inspected PR #131 images, exact source/CI links, independent-reader evidence and explicit coverage limits. Those images are bound to CI run `46199105830` and capture source `6e69982159b884d4f5245df5a0e4ab033018809a`; they do not validate later application revisions. Build success and the controller tests do not establish native appearance. The review surface is an ArcForge adaptation in the existing workspace; overall BetterZip 6 visual parity, native extensions, payload replacement and unsupported ZIP variants remain separate work.
