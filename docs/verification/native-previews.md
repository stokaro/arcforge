# Native preview verification

What has been checked of ArcForge's previews in Finder and File Explorer,
on which systems, and where the evidence is (#99). A row names a host that
ran, not a build. The [decision](../decisions/native-preview-hosts.md)
describes the design, the
[model](../native-preview-model.md) what a preview says.

## Hosts

| Host | Architecture | Systems that ran | Evidence |
| --- | --- | --- | --- |
| Quick Look in Finder | Apple silicon | macOS 15.8 and 26.7 (hosted runners); 15.7 and 26.6 with System Integrity Protection on (virtual machines) | [macOS captures](../../screenshots/native-archive-preview/macos/README.md) |
| Quick Look in Finder | Intel | macOS 15.7 (hosted Intel runner) | [macOS captures](../../screenshots/native-archive-preview/macos/README.md) |
| Quick Look in Finder | Apple silicon | macOS 12.5.1, 13.7.4 and 14.8.7 (virtual machines, System Integrity Protection off); a TAR only | [Lifecycle on macOS 12 to 14](../../screenshots/quicklook-lifecycle/README.md#macos-12-to-14-666) |
| Preview pane in File Explorer | x64 | Windows Server 2025 24H2 | [Windows captures](../../screenshots/native-archive-preview/windows/README.md) |
| Preview pane in File Explorer | ARM64 | Windows 11 Enterprise 25H2, a native ARM64 `prevhost.exe` | [Windows captures](../../screenshots/native-archive-preview/windows/README.md) |

Not run: Windows 11 x64 as sold to consumers, Windows 10, macOS 11, Intel
Macs before macOS 15, the other formats on macOS 12 to 14, and a notarized
package. Linux has no preview host of this kind.

## Formats

Both hosts list ZIP and ZIP64, 7z, RAR, TAR, compressed TAR and single
compressed files. Explorer reads a ZIP in place and copies the other
formats, up to 256 MB, into a private file first. A password-protected list
of names, a set that continues in other volumes, and a format ArcForge does
not read show a message and no rows. Previews list what the archive holds.
They do not show the contents of a file in it, and they do not mount it as
a folder.

## The shared corpus

[One corpus](../native-preview-model.md#one-corpus-for-both-hosts) of 20
archives holds both hosts to the same answers. Run
[48713259852](https://github.com/stokaro/arcforge/actions/runs/48713259852)
previewed all of them with the product at `2154c421`, and every preview
matched:

| Host | Archives that matched |
| --- | --- |
| macOS 26.7.2, Apple silicon | [20 of 20](../../screenshots/native-archive-preview/macos/aarch64-apple-darwin/corpus/report.json) |
| macOS 15.7.9, Intel | [20 of 20](../../screenshots/native-archive-preview/macos/x86_64-apple-darwin/corpus/report.json) |
| Windows Server 2025, x64 | [20 of 20](../../screenshots/native-archive-preview/windows/windows-server-2025-x64/corpus/report.json) |
| Windows 11, ARM64 | [20 of 20](../../screenshots/native-archive-preview/windows/windows-11-arm64/corpus/report.json) |

On macOS the check compares the state and the number of rows, which is what
the extension logs. On Windows it reads every name, the summary and the
message from the pane. The unit tests of both adapters compare the text of
every row.

## Criteria

| Criterion of #99 | Evidence |
| --- | --- |
| Real hosts on both architectures of each system | The table above. Each Windows report records the architecture of `prevhost.exe`, and the macOS reports the machine and the provider |
| Equivalent rows, counts and names | The corpus, in the core test, in the unit tests of both adapters and in both hosts |
| Encrypted, unsupported, damaged and oversized input stays bounded | The corpus cases `Locked Headers.rar`, `Encrypted and Unsupported.zip`, `Cut Short.zip`, `Damaged Directory.zip`, `Lying Count.zip` and `Huge Declaration.zip`; scenes 07 to 13 of the Windows captures; a TAR that changes during its copy in scenes 23 to 27 |
| Quick selection, closing, repeated previews | Windows: 82 selections in 8.6 seconds end with the last file, on both architectures. macOS: the arrow key moves through all 20 archives in one panel without waiting, and the panel ends with the last one |
| Focus, keyboard, accessibility, resizing, theme, contrast | Windows scenes 15 to 22; macOS panel, keyboard and [state frames](../../screenshots/native-archive-preview/macos/README.md#client-area-frames). On the ARM64 runner a system window holds the keyboard focus, so the keys there are posted to the list |
| Read-only, with bounded resources | Both checks compare the SHA-256 and the modification time of every archive before and after. The Windows check also reads the handles, threads, windows and drawing objects of the preview host before and after the quick selections, and finds the folder of private copies empty |
| Installation, upgrade, removal and other handlers | [Windows installer](../decisions/windows-installer.md): the 29 checks of the MSI life cycle passed on x64 and ARM64 in [48724604334](https://github.com/stokaro/arcforge/actions/runs/48724604334). They include the previews of a per-user and a per-machine installation, an upgrade while Explorer shows a preview, and a competing handler that stays. macOS: [Quick Look and the disk image](../release.md) |
| Unaltered captures of the hosts | The two evidence pages, with the fixture, the readiness rule and the source of each capture |
| Users are told only what was verified | [Release notes](../release-notes.md), [README](../../README.md) |

## Repeating the checks

CI runs both host checks on every change of the previews: Quick Look on
macOS 15 for both architectures and on macOS 26 on the main branch, File
Explorer on x64 and ARM64, and the installer's life cycle on both. They use
hosted runners, because they register the preview and change Finder,
Explorer and the installed programs:

```sh
python3 scripts/check_macos_quicklook.py --app ArcForge.app --output DIR \
  --automation --open-in-app --corpus
```

```powershell
./scripts/check_windows_preview_handler.ps1 -Dll arcforge_preview.dll -Output DIR
cargo xtask verify-msi --target x86_64-pc-windows-msvc --msi-evidence DIR
```
