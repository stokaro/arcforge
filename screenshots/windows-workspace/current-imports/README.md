# Full Windows ZIP dependencies

The [package run](https://github.com/stokaro/arcforge/actions/runs/52685371893) used merge `4ebc9adb9135f0693552be96a825c6438cc35be6` from PR head `82f3870`. The two JSON reports list every shipped EXE and DLL, the image machine, the SHA-256 digests, direct and delay imports and the matching executable hashes from [windows and keyboard input with Narrator](https://github.com/stokaro/arcforge/actions/runs/52695649548) and [hidden selections](https://github.com/stokaro/arcforge/actions/runs/52695663262). A hash match identifies a build independently of the outcome of an individual scenario.

| Target and imports | Full release ZIP | EXE and DLL files | Distinct imported DLLs | Cargo lines | Matching identity reports |
| --- | --- | ---: | ---: | ---: | ---: |
| [x86_64-pc-windows-msvc](x86_64-pc-windows-msvc.json) | [Artifact 18218200602](https://github.com/stokaro/arcforge/actions/runs/52685371893/artifacts/18218200602) | 4 | 23 | 686 | 6 |
| [aarch64-pc-windows-msvc](aarch64-pc-windows-msvc.json) | [Artifact 18217260489](https://github.com/stokaro/arcforge/actions/runs/52685371893/artifacts/18217260489) | 5 | 23 | 679 | 6 |

Neither dependency tree nor the import tables contained WinUI, XAML or Windows App SDK. The only matching filename was `docs/research/winui-hosting.md`, the earlier design study. The ARM64 ZIP also includes the x64 self-extractor. Both applications delay-load `cldapi.dll`. The Mesa capture driver was added separately on the test host.

To repeat, use the outer artifact ZIP, check the inner product ZIP against its .sha256 file, verify all entries with Python's zipfile and read BUILD-INFO.json. Use pefile 2024.8.26 to read IMAGE_DIRECTORY_ENTRY_IMPORT and IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT on each .exe and .dll. Count distinct DLL names without regard to case. Compare the arcforge.exe digest to application_sha256 in each replay. Static imports cannot enumerate all possible runtime LoadLibrary calls.

On Debian x64 with Rust 1.100.1, run `cargo tree --locked --offline -p arcforge --target <target> --edges normal --prefix none --color never` on 82f3870. Replace the absolute checkout path with `<checkout>` before hashing. The 149 macOS and 132 Windows menu routes also passed `python3 scripts/check_windows_workspace_inventory.py`.
