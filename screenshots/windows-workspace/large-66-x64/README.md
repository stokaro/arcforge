# Two Windows builds on the same large document

[Native run](https://github.com/stokaro/arcforge/actions/runs/53172578275) · [wheel observer](https://github.com/stokaro/arcforge/blob/b075f4dd32c90005234d593d018c918185932127/scripts/check_windows_workspace_large.ps1) · [100,000 rows](large.json) · [preview switch](switch/check.json) · [hashes](SHA256SUMS)

Windows Server 2025 x64 build 26100.34034, 1024 × 768, 96 DPI, light, both debug builds with native capture, Rust 1.100.1, same test Mesa driver. Original window captures include the system frame. The first build is the merge of #1202. The second is #1211. Both opened the same Large.zip with isolated settings. I regenerated the ZIP from [the fixture generator](https://github.com/stokaro/arcforge/blob/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2/scripts/windows_workspace_fixtures.py) on Linux, matched its full SHA-256 and read every member name and value.

| Build | First row ms | First change median ms | Range ms | End ms | Home ms | Peak working set MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [804a8bbb](https://github.com/stokaro/arcforge/commit/804a8bbb032043e111e38198403b0002a1df93b1) | 6,457 | 126 | 110–174 | 326 | 312 | 246.2 |
| [f70274b2](https://github.com/stokaro/arcforge/commit/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2) | 4,474 | 126 | 110–203 | 327 | 302 | 245.2 |

Each build ran ten pairs of eight wheel ticks down and up. Every pair reached Note 000010.txt and returned to Note 000000.txt. The observer compared the top two rows, away from the mouse and scrollbar. First change measures from the start of input until a sample differed by at least 20 pixels. This includes input delivery and sampling. The first-row and key readings include UI Automation. The baseline ran first and each build launched once. Cache effects and scheduling preclude a speedup claim.

Both builds selected Note 099999.txt on End and the first row on Home. Neither changed the input hash.

## Changing documents during a read

The same #1211 executable opened Survey.zip with 100,000 members. The observer checked partial paging of a stored item, disk preparation of a compressed item and a separate explicit read. Stop was available when Ctrl+O opened Itinerary.zip. After five seconds the new document showed Agenda.txt with verified contents. No old preview or Stop remained. Both archive hashes were intact.

[Preview observer](https://github.com/stokaro/arcforge/blob/b075f4dd32c90005234d593d018c918185932127/scripts/check_windows_switch_preview.ps1)

![baseline-open](baseline-open.png)

![baseline-down](baseline-down.png)

![baseline-up](baseline-up.png)

![baseline-End](baseline-End.png)

![baseline-Home](baseline-Home.png)

![candidate-open](candidate-open.png)

![candidate-down](candidate-down.png)

![candidate-up](candidate-up.png)

![candidate-End](candidate-End.png)

![candidate-Home](candidate-Home.png)

![switch/A stored.bin-inspector](switch/A%20stored.bin-inspector.png)

![switch/01-partial](switch/01-partial.png)

![switch/02-second](switch/02-second.png)

![switch/B compressed.bin-inspector](switch/B%20compressed.bin-inspector.png)

![switch/03-before-preparing](switch/03-before-preparing.png)

![switch/04-prepared](switch/04-prepared.png)

![switch/05-on-demand](switch/05-on-demand.png)

![switch/06-reading](switch/06-reading.png)

![switch/07-other](switch/07-other.png)
