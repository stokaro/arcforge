# Interrupted ZIP saves and extractions

The test oracle is the file tree a second process can open. It includes the old
archive, any new archive, the recovery offer and the files left by extraction.
An error from the last system call alone cannot determine what reached disk.

## Save and Save As

The [save matrix](../../crates/core/src/archive/provider_tests/interrupted_saves.rs)
injects an interruption at each applicable checkpoint. The
[restart test](../../crates/core/src/archive/provider_tests/interrupted_saves/restart.rs)
also kills a live in-place writer at the first three checkpoints below. The writer
announces the checkpoint on a pipe and waits. The parent terminates it without
unwinding, waits for exit and runs a separate copy of the test executable to scan
the journal.

| Checkpoint | Expected result on the next start | Evidence |
| --- | --- | --- |
| Written, before the journal records verification | Original bytes. The unconfirmed stage is cleared without an offer. | Real process termination and injected interruption |
| Verified, before publication | Original bytes and one recoverable ZIP. Recovery to an empty folder leaves the original in place. | Real process termination and injected interruption |
| Placed, immediately after replacement | The edited archive is already at the target. The scanner clears the record without a second offer. | Real process termination and injected interruption |
| Finished, during cleanup | The published ZIP remains. | Injected interruption |
| Placeholder, only for a new name when exclusive publication needs a reservation | Recovery handles the reservation without overwriting an unrelated file. | Injected interruption in the Save As and creation matrix |

The fresh reader uses the ZIP library directly. It compares all regular members
with the inputs and checks that only the original contains `input/noise.bin`.
The parent checks the target before and after the reader runs, then scans again
and compares the target and recovered bytes. The second scan must find neither
a problem nor another offer. Separate child-process tests stop a Save As writer
during review and after publication.

[Replacement tests](../../crates/core/src/archive/provider_tests/replacement.rs)
cover the following decisions.

| Fault | Check |
| --- | --- |
| Cancellation before commit | `cancellation_before_commit_leaves_the_source_unchanged` |
| Permission denied on replacement | `a_failed_replacement_keeps_both_the_original_and_the_verified_output` |
| Insufficient space on ZIP64 replacement | `zip64_in_place_failure_preserves_the_source_then_the_same_edit_can_commit` |
| Rename succeeded but acknowledgment timed out | `a_lost_rename_reply_reports_the_committed_replacement` |
| New link succeeded but acknowledgment was lost | `save_copy_reports_success_when_the_link_exists_after_a_lost_reply` |

The lost-reply tests perform the actual placement, then inject the error. In
particular, the in-place test requires a successful report, the reopened
revision and the edited contents. For an unavailable destination,
`a_save_whose_folder_is_missing_at_startup_is_kept_until_it_returns` removes
the folder from view and brings it back. Recovery must wait for the folder.

## Extraction

The [extraction restart test](../../crates/core/src/archive/extraction_tests/interrupted.rs)
kills the writer after `01.txt` and part of `02.bin` have been written.
The parent compares the exact prefix up to the announced byte count, requires
`03.txt` to be absent and checks the source bytes. Ordinary retry refuses the
existing directory. Only an explicit retry into that directory with replacement
selected writes all three files. The final directory listing must contain only
those files.

On macOS and Linux the chosen directory contains a literal newline between
`work` and `notes`. Windows uses a space. The portable entry-name policy
continues to reject newlines inside an archive on every platform.
[Placement tests](../../crates/core/src/archive/extraction_tests/placement.rs)
inject a full disk in a new directory, during a merge and during a replacement.
The last case must keep the previous file and remove the partial replacement.
[Flush failure](../../crates/core/src/archive/extraction_tests.rs) counts as a
failed entry even when all its bytes have been handed to the destination.

## Scope and reproduction

All three desktop targets run the child processes on their local file system
with disposable archives and journals. Storage errors, dropped replies and
missing file-system capabilities are test injections. These tests make no
claim about an actual network disconnect, sudden loss of power or physical
media exhaustion. The [CLI signal tests](../../apps/arcforge-cli/tests/archive/contract.rs)
also exercise cooperative termination on Unix. The
[CLI extraction tests](../../apps/arcforge-cli/tests/archive/extract_into.rs)
check the retained-file report.

ZIP rewriting, publication and extraction run in process. There is no helper
to kill during the commit. The Linux [file chooser](../../crates/platform-linux/src/file_chooser.rs)
tests an unavailable portal and fallback helper before an operation starts.
A failed [memory prompt](../../crates/ui-egui/src/tests/extraction_sheet/memory.rs)
while extraction waits ends the job as a failure without recording a user
cancellation. Neither path authorizes a write.

Run from the repository root with the pinned toolchain.

```sh
cargo test --locked --all-features -p arcforge-core --lib -- \
  interrupted_saves:: interrupted_extraction_preserves a_lost_rename_reply \
  a_failed_replacement_keeps_both zip64_in_place_failure \
  cancellation_before_commit save_copy_reports_success \
  unsafe_paths_are_rejected a_file_whose_flush_fails storage_full_
cargo test --locked --all-features -p arcforge-cli --test archive -- \
  a_stopped_create_or_save a_failed_extraction_reports
cargo test --locked --all-features -p arcforge-ui-egui --lib -- \
  unavailable_memory_alert a_canceled_save_of_a_large_archive a_failed_save_from_the_alert
```
