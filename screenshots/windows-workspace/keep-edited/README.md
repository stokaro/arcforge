# Keeping an editor change separately

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52603135856) · [replay](https://github.com/stokaro/arcforge/blob/fad2c626047f96e895dd42b6480518439291d88a/scripts/check_windows_keep_copy.ps1) · [Notepad input checks](https://github.com/stokaro/arcforge/blob/fad2c626047f96e895dd42b6480518439291d88a/scripts/replay_windows_notepad_save.ps1)

Windows Server 2025 x64 at 96 DPI, native debug executable with the Rust sources at c82ad48. The test matched the document title and the exact generated text before typing in Notepad. Saving added the eighteen ASCII bytes of Edited separately. including the period. ArcForge saw the change and offered Update.

Windows refused an attempt to rename another ZIP over the open fixture in the [first run](https://github.com/stokaro/arcforge/actions/runs/52602163391). The second run used an in-place write of another valid ZIP with Changed.txt while Update was open. ArcForge refused to apply the edit to that archive and offered Keep. In the system dialog the observer saved to Keep my changes.txt. The replacement archive kept its SHA-256. The working copy and the separately saved file both matched the SHA-256 of all 81 expected bytes, checked again from the visible replay tag on Linux. No user file was involved.

| Observation | Original Windows frames in order |
| --- | --- |
| [keep](keep.json) | [selected](selected.png) · [update](update.png) · [keep](keep.png) · [save-as](save-as.png) · [saved](saved.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
