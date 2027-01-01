# J15, J16 and J19 — preset transfer and inherited settings

[Windows job](https://github.com/stokaro/arcforge/actions/runs/52589905413/job/162728408245) · [input script and documents](https://github.com/stokaro/arcforge/blob/420c7bb2b0a2c05e0d8c988bdb6df2df1d95ed0b/scripts/check_windows_transfer_supplement.ps1)

Windows Server 2025 Datacenter 24H2 build 26100.34034 x64, 1920 × 1080. Light, 96 DPI, 0.4.0-dev debug with native-capture at 420c7bb. Rust sources and lockfile match 8b49ade. Start with a new portable profile, Field notes.zip containing Notes.txt and two transfer files created inside the job.

1. Rejected.json had a valid creation preset followed by an extraction preset with an invalid format field. The error named the second preset Later and the field. The first preset did not reach the profile.
2. Studio presets.json supplied the ZIP creation preset Release with Release-{name} and the extraction preset Review copies with Keep both for file collisions. Both appeared in the profile. The two native editors showed the explicit choices alongside Not set for inherited fields.
3. Reimporting the same file preserved the original presets and added Release 2 and Review copies 2. Two copies of the output pattern were present. The ZIP digest stayed unchanged.

The file picker accepted the transfer directly. There was no separate review dialog with a cancel action after parsing. The name pattern was shown in the editor without a live output example. These are observations of the current application, not confirmation of every transition in the three designs.

| Observation | Original Windows frames in order |
| --- | --- |
| [settings](settings.json) | [empty](empty.png) · [rejected-picker](rejected-picker.png) · [rejected-result](rejected-result.png) · [first-picker](first-picker.png) · [first-result](first-result.png) · [creation-general](creation-general.png) · [creation-back](creation-back.png) · [extracting](extracting.png) · [extraction-general](extraction-general.png) · [extraction-back](extraction-back.png) · [again-picker](again-picker.png) · [again-result](again-result.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
