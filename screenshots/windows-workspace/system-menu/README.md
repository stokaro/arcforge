# I09 · Keep the search filter across Alt+Space and Escape

[Run 52633377651](https://github.com/stokaro/arcforge/actions/runs/52633377651) · [test and source](https://github.com/stokaro/arcforge/blob/1619a92ae540613f976b86589229e600bb345866/scripts/check_windows_frame_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2022 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

The desktop is Windows Server 2022 build 20348.6019. It exercises ArcForge's standard system caption and attached menu on builds below 22000. Windows 10 client verification remains open. Ctrl+F reached client-area Search. After typing North, Alt+Space exposed Move, Size, Minimize, Maximize and Close. A single Escape restored the focused field with North unchanged. Typing .txt without a click produced North.txt and one matching entry. The original archive SHA-256 stayed unchanged. Compare the [original failed run](../system-menu-before/README.md).

[standard](standard.png) · [search](search.png) · [menu](menu.png) · [return](return.png) · [settled](settled.png) · [typed](typed.png)
