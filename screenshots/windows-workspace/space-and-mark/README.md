# E10 and D22 · Low free space and download marks

[Run 52622972700](https://github.com/stokaro/arcforge/actions/runs/52622972700) · [test and source](https://github.com/stokaro/arcforge/blob/58209e11d45903ff27813788c270df514dc17284/scripts/check_windows_volume_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

The script mounted [a new VHD with two FAT16 volumes](https://github.com/stokaro/arcforge/blob/58209e11d45903ff27813788c270df514dc17284/scripts/windows_volumes_fixture.py) on the disposable runner. A 62 MiB test file in the small volume left less than the five percent reserve. Extract stopped before creating an output directory. Escape dismissed the report and the observer started a new draft for the larger volume. No claim about preserving a draft follows from this step.

Field notes.zip had a Zone.Identifier with ZoneId=3. The second volume could not store that stream. The status and report both warned about the lost mark. Three outputs totaling 50 bytes matched their expected SHA-256 digests and the ZIP remained unchanged. This test did not simulate an unreadable source mark.

[small-plan](small-plan.png) · [small-result](small-result.png) · [other-plan](other-plan.png) · [other-result](other-result.png) · [after-report](after-report.png)
