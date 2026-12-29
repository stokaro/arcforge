# Reviewing imported names and output patterns

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52594136476) · [replay](https://github.com/stokaro/arcforge/blob/bb7ce449c05d0680180f7173812ac639f8f7adef/scripts/check_windows_transfer_supplement.ps1) · [earlier behaviour](../preset-transfer/README.md)

Windows Server 2025 x64 at 96 DPI, native debug executable with the Rust sources of ba839b6. The observation records desktop and binary identity. A private profile, a deterministic ZIP with Notes.txt and two JSON files are created for this process. No presets or credentials from the user are needed.

1. An unknown field in the second record leaves the first one out of the profile too. Escape from the valid review writes neither record.
2. Confirming imports Release and Review copies. The creation editor resolves a sample ZIP name on every edit. A path is rejected inline. Closing without saving discards the pattern. The extraction editor shows Keep both and inherited options.
3. On a second import, Cancel preserves the serialized presets. The next review shows Release 2 and Review copies 2. Accepting it adds the numbered entries. Save pattern commits Published-{name} to the duplicate. The archive digest is unchanged.

This is evidence for the import and filename operations. Other options in the native editor still apply immediately. A faint old button outline remains below Save pattern after a change in message height. See the later repaint check for this issue.

| Observation | Original Windows frames in order |
| --- | --- |
| [settings](settings.json) | [empty](empty.png) · [rejected-picker](rejected-picker.png) · [rejected-result](rejected-result.png) · [escape-picker](escape-picker.png) · [escape-review](escape-review.png) · [escape-result](escape-result.png) · [first-picker](first-picker.png) · [first-review](first-review.png) · [first-result](first-result.png) · [creation-general](creation-general.png) · [creation-invalid](creation-invalid.png) · [creation-preview](creation-preview.png) · [creation-back](creation-back.png) · [extracting](extracting.png) · [extraction-general](extraction-general.png) · [extraction-back](extraction-back.png) · [cancel-picker](cancel-picker.png) · [cancel-review](cancel-review.png) · [cancel-result](cancel-result.png) · [again-picker](again-picker.png) · [again-review](again-review.png) · [again-result](again-result.png) · [confirm-general](confirm-general.png) · [confirm-invalid](confirm-invalid.png) · [confirm-preview](confirm-preview.png) · [confirm-back](confirm-back.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
