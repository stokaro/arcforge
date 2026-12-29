# I09 · System menu input before the fix

[Run 52630735259](https://github.com/stokaro/arcforge/actions/runs/52630735259) · [test and source](https://github.com/stokaro/arcforge/blob/a11c6c2a1f88ecb4fab3e485c88bb1c50d94babb/scripts/check_windows_frame_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2022 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

This is an intentional record of the failure on Windows Server 2022 build 20348.6019. The original filter was North. Alt+Space opened the system menu and also inserted a trailing space. Escape dismissed the popup. Typing .txt without clicking the editor then produced North txt. The period never reached the field. The system menu driver had no injected application keyboard events beyond the normal SendInput commands. This is the standard caption on a server build, not a Windows 10 client capture.

[standard](standard.png) · [search](search.png) · [menu](menu.png) · [return](return.png) · [settled](settled.png) · [typed](typed.png)
