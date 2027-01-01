# I06 · Local archive-folder storage is unavailable

[Run 52626790526](https://github.com/stokaro/arcforge/actions/runs/52626790526) · [test and source](https://github.com/stokaro/arcforge/blob/666a20b5ffc80b59b38097b5c617a0680580bc35/scripts/check_windows_storage_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

Open as folder rejected a fresh application directory redirected by a junction on this disposable profile. The selection stayed on North.txt. The ordinary Archive → Extract all route opened a plan, then Escape returned to the selection with the same archive SHA-256. No extraction was requested. This exercises the local storage failure, not the absence of the Cloud Files component. The test only removed its own temporary junction.

[command](command.png) · [storage](storage.png) · [plan](plan.png) · [cancel](cancel.png)
