# Inspector and extraction checks for #1200

[Run 52569281873](https://github.com/stokaro/arcforge/actions/runs/52569281873) · [Driver and fixtures](https://github.com/stokaro/arcforge/blob/46e54914f40247e9ce33af4a97fe94f7bd47774b/scripts/check_windows_inspector_supplement.ps1) · [PR #1202](https://github.com/stokaro/arcforge/pull/1202)

Windows Server 2025 Datacenter x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, light, 1242 × 861 except for the narrow window at 902 × 861. Standard debug desktop build with native capture support at 46e5491. All Rust application sources, crates, Cargo manifests and lockfile agree with the PR at 967a9e8. The observer and its workflow live separately. These original desktop captures include the native frame. The JSON files record executable and input hashes. Use the Windows list text workflow at the linked revision with live_workspace and keyboard_only enabled.

- C03. Two images use the same leaf name. North contains Alpine lake and South contains Blue hour. The driver created both entries using decoded bytes from Field notes and calculated each reference using Python hashlib. It selected each row, verified the preview and opened Info. After Compute, it replaced the clipboard with a sentinel, invoked Copy SHA-256 and compared all 64 characters. Both digests matched their own source, differed from each other and left focus on Copy SHA-256. A first observation incorrectly assumed that Info stayed active across the folder change. This run reads the actual tab state.
- C06. Overview.pdf displays the page with “Field notes - September”. Hex keeps the same 598-byte member selected. This one-page fixture cannot establish page-to-page navigation.
- D12 and part of I13. A short note.txt is 16 bytes. At the application's actual minimum width the preview shows one direct output path in a directory with Japanese text. The list includes Arabic, Japanese and a decomposed accent. Cancel retained the selected note. This case does not cover every long member or bidirectional text layout.
- D14. With Large.zip open, the observer saw the review after 302 ms. Extract was disabled while paths were checked. It saw the ready plan after 3,614 ms with 100,000 files, 477.4 KiB, the first sample and the enabled command. These are elapsed times from invoking Extract all, including UI automation overhead. Both plans were cancelled. Every case checked the input hash and compared the recursive set of paths under the fixture directory before and after the operation.

| Observation | Original Windows frames in order |
| --- | --- |
| [hash](hash.json) | [hash-open](hash-open.png) · [North-info](North-info.png) · [checksum-menu](checksum-menu.png) · [North-copy](North-copy.png) · [South-info](South-info.png) · [South-copy](South-copy.png) |
| [large](large.json) | [large-open](large-open.png) · [large-checking](large-checking.png) · [large-plan](large-plan.png) · [large-return](large-return.png) |
| [narrow](narrow.json) | [narrow-open](narrow-open.png) · [narrow-plan](narrow-plan.png) · [narrow-return](narrow-return.png) |
| [pdf](pdf.json) | [pdf-open](pdf-open.png) · [pdf-preview](pdf-preview.png) · [pdf-hex](pdf-hex.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
