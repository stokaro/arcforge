# C18 · Opening a decrypted copy in another application

[Run [object Object]](https://github.com/stokaro/arcforge/actions/runs/[object Object]) · [replay and source](https://github.com/stokaro/arcforge/blob/ea71cb44949d5faf8832cd1657ec9237a26aff78/scripts/check_windows_external_consent.ps1) · [observations](observations.json) · [checksums](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. The standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption. The 58-byte Guide.txt in Delivery.zip contains generated fixture text. The observer checked the ZIP encryption bit and the native password field style before typing a one-use test password. No filled password field was captured.

A native dialog focused Cancel. Escape kept Guide.txt selected and left no matching file in the application’s temporary directory. Enter brought the question back. After clicking Open the observer saw Notepad with the matching title, exactly one working copy whose SHA-256 matched the input text, and the original ZIP unchanged. No Notepad image was used. The unit tests additionally check rejection of a stale answer, no adopted copy on cancellation and the internal archive option.

[encrypted-entry](encrypted-entry.png) · [unlock](unlock.png) · [verified-entry](verified-entry.png) · [consent](consent.png) · [declined](declined.png) · [retry](retry.png)
