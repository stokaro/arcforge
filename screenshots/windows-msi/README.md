# Windows installer

The MSI from [#59](https://github.com/stokaro/arcforge/issues/59) on both
Windows architectures: Windows Installer's progress window, the installed
product, the startup failure dialog, the installed application started
from its shortcut and through its registered open command, the system's
Open with dialog, and an installation folder with non-ASCII characters.
The [decision record](../../docs/decisions/windows-installer.md) explains
the package; [release.md](../../docs/release.md#installer-lifecycle-evidence)
lists the lifecycle checks.

| Scene | Windows 11 ARM64, build 26200 | Windows Server 2025 x64, build 26100 |
| --- | --- | --- |
| The MSI at the full UI level a double click uses: Windows Installer's progress window, per user | [PNG](windows-11-arm64/01-installer-progress.png) | [PNG](windows-server-2025-x64/01-installer-progress.png) |
| Programs and Features lists ArcForge with its icon and publisher | [PNG](windows-11-arm64/02-programs-and-features.png) | [PNG](windows-server-2025-x64/02-programs-and-features.png) |
| The installed ArcForge without OpenGL 2.0: the startup failure dialog | [PNG](windows-11-arm64/03-startup-failure-dialog.png) | [PNG](windows-server-2025-x64/03-startup-failure-dialog.png) |
| First launch from the Start menu shortcut, with no console | [PNG](windows-11-arm64/04-first-launch.png) | [PNG](windows-server-2025-x64/04-first-launch.png) |
| `Архив sample.zip` opened through the registered open command | [PNG](windows-11-arm64/05-open-archive.png) | [PNG](windows-server-2025-x64/05-open-archive.png) |
| The system's Open with dialog for the archive after installation | [PNG](windows-11-arm64/06-open-with-dialog.png) | [PNG](windows-server-2025-x64/06-open-with-dialog.png) |
| ArcForge installed in `Arc Forge Тест 测试`, the same archive open | [PNG](windows-11-arm64/07-non-ascii-install-path.png) | [PNG](windows-server-2025-x64/07-non-ascii-install-path.png) |
| The 23 lifecycle checks of that run, with the installed inventory | [JSON](windows-11-arm64/msi-lifecycle.json) | [JSON](windows-server-2025-x64/msi-lifecycle.json) |

![ArcForge under Suggested apps in the Open with dialog on Windows 11 ARM64](windows-11-arm64/06-open-with-dialog.png)

![The startup failure dialog on Windows Server 2025 x64](windows-server-2025-x64/03-startup-failure-dialog.png)

## How the images were made

[Run 48503675642](https://github.com/stokaro/arcforge/actions/runs/48503675642)
of a probe workflow on the GitHub-hosted `windows-11-arm` and `windows-2025`
runners: Windows 11 Enterprise 10.0.26200.9974 on ARM64 and Windows Server
2025 Datacenter 10.0.26100.33828 on x64, both native, with a 1024 × 768
display, the light appearance and the runner's display scale. The product
source is `05339945` on `feat/windows-msi-59`; the probe commit `aaa8a6b6`
adds only the workflow. The next commit, `e9e2e8aa`, only drops the Open
with check's fallback for a dialog whose list UI Automation cannot read;
in this run both dialogs' lists were read, so the run took the path that
remains. Each job ran:

```sh
cargo xtask package --target <target>
cargo xtask verify-package --target <target>
cargo xtask verify-msi --target <target> --msi-evidence <dir> --opengl <Mesa opengl32.dll>
```

The packages were `arcforge-0.1.0-dev-x86_64-pc-windows-msvc.msi`, SHA-256
`92c606646d1fd447d26637db0dd22a91f80eb4bfbacb1480a7ab49596910c205`, and
`arcforge-0.1.0-dev-aarch64-pc-windows-msvc.msi`, SHA-256
`fb2a91b7962495e778a77023afc49ff54fef71887f756142eb8caadf6cf5c76c`. Each
installs 108 files. Besides the captured scenes, the run upgraded an older
version installed with `ADD_CLI_TO_PATH=1` and a non-ASCII `INSTALLFOLDER`
per user and per machine, and kept both choices; kept a portable copy's
`Applications\arcforge.exe` open command through installation and
uninstallation; and restored every key it had changed, ending with every
type opening as before the run.
[check_windows_msi.ps1](../../scripts/check_windows_msi.ps1) took the
images in the order of its checks. Its fixture is a text file
`Заметки notes.txt` in `Documents\ArcForge MSI Проверка 测试`; the installed
`arcforge-cli` packs it into `Архив sample.zip`.

The captures keep that source. The pull request's own CI then ran the same
lifecycle check on both runners after its native GUI steps:
[run 48516037408](https://github.com/stokaro/arcforge/actions/runs/48516037408)
passed all 23 checks at `42cda9b5`, the branch merged with `main`. Its
`msi-lifecycle-<target>` artifacts hold the same scenes. The checks added
after that commit run in the pull request's later CI runs.

Neither runner provides OpenGL 2.0, so the first start of the installed
application shows the startup failure dialog (03). For 04, 05, 07 and the
upgrade check, the script copies the pinned Mesa 26.3.1 llvmpipe
`opengl32.dll` that CI already uses for captures next to `arcforge.exe`.
It is not part of the package: the script compares the installed files
with the bundle without it and removes it before uninstalling.

Images 01 to 05 and 07 are PrintWindow (`PW_RENDERFULLCONTENT`) captures
of one window with its native frame, so they work while another window has
the focus. 01 is taken once the installer window shows its progress bar.
ArcForge opens larger than the runners' display, so the script moves its
window to the work area and shrinks it to 1024 × 720 before capturing. The
Open with dialog (06) belongs to `OpenWith.exe` and is not among the
windows EnumWindows reports; the script finds it with FindWindowEx and
copies the screen under its frame, 448 × 624. UI Automation reads its list
through the XAML island child window (`InputSiteWindowClass`), and the
check requires ArcForge in it.

## Review against the quality bar

**Installer progress (01).** This is Windows Installer's own window at the
full UI level, which the package uses instead of WixUI; it is what a
double click shows. The caption is the product name, the text is in the
system font and crisp, and Cancel is the only choice. On ARM64 the
progress line reads "Gathering required information...". The generic
package icon and the classic progress bar are dated, but they are the
system's own and say only what is true.

**Programs and Features (02).** ArcForge appears with its own icon,
publisher Stokaro and the installation date among the runner's software.
The window is 800 pixels wide, so the Size and Version columns are off the
right edge.

**Startup failure (03).** A native task dialog with the error icon, the
product name as the caption, "ArcForge could not start" as the main
instruction and what to do as the content. On ARM64 the text names the
OpenCL, OpenGL, and Vulkan Compatibility Pack; on x64 it names the graphics
driver and 3D acceleration in virtual machines. See details holds the
error itself. Close ends ArcForge with exit code 1, and no console window
appears.

**First launch and opening an archive (04, 05, 07).** The window has its
integrated caption with the native caption buttons, the menu headings and
the toolbar; labels and icons are legible at the shrunken size. The
Cyrillic archive name appears in the caption and the path bar, the single
row is complete, and the Inspector shows Archive info with exact byte
counts. The 106% ratio for a 31-byte file is real: the stored entry is
larger than its contents. The empty workspace in 04 is the ordinary first
run, with no installer-specific screen.

**Open with (06).** The system dialog keeps File Explorer as the default
app, the runner's own choice for `.zip`, and lists ArcForge with its icon
under Suggested apps, marked New, as UI Automation also read it ("ArcForge,
new"). Nothing in the dialog was chosen; the check closed it.

**Gaps.** The windows were captured shrunk to the display, at one scale
and in the light appearance only. A consumer Windows 11 x64 machine was
not available; Windows Server 2025 stands in for x64. The packages are
unsigned until [#61](https://github.com/stokaro/arcforge/issues/61), so
SmartScreen's prompt for a downloaded MSI is not shown here.

## WixUI

WixUI is the dialog set WiX offers: Windows Installer's internal dialogs
with a banner and a background bitmap. They have a fixed size in dialog
units, their bitmaps are fixed-size images that blur when Windows scales
them, and the layout is the wizard of Windows 2000. Next to Windows 11's
own dialogs they look dated, and the folder check in the common WixUI sets
needs WiX's custom action DLL, which would put MS-RL binaries into the
package. Windows Installer's own window in 01 is plain, but it is native
and asks nothing: the defaults are per user, no PATH entry, no change to
any default program.

The better first run is a small native bootstrapper: one task dialog that
offers Install for me (default) or Install for everyone (with the
administrator shield), and the PATH option, then runs this MSI with the
matching properties and shows Windows Installer's progress. It needs its
own signing and review, so it is left for after #61 and is not part of
this change.

## macOS and Linux

Nothing changes on macOS or Linux. The startup failure dialog, the
session-end handling and the static C runtime are Windows-only; on macOS
and Linux a startup failure is still reported on stderr as before. The
six-target bundles keep their contents and checks.

## Lifecycle replay after PR #846

[Main run 49383728138](https://github.com/stokaro/arcforge/actions/runs/49383728138)
tested merge commit `194b69f10`. Both Windows architectures passed all 30
lifecycle checks. The checks cover standard-user installation without
elevation, failed install and upgrade rollback, per-user and per-machine
upgrade, Explorer preview on and off, default-handler preservation, and
restoration of machine state. The earlier capture gallery keeps its
original source.

| System | Recorded checks | Full report | Release evidence |
| --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100.33828 | [30 passed](after-846/x64.json) | [Lifecycle report](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16817146105) | [Release record](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16817760219) |
| Windows 11 ARM64, build 26200.9974 | [30 passed](after-846/arm64.json) | [Lifecycle report](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16817506610) | [Release record](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16817186877) |
