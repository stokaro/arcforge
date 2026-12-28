# Research: WinUI controls in the ArcForge window

This records the XAML Islands experiment completed on 2026-12-23 for
[#965](https://github.com/stokaro/arcforge/issues/965). The measurements and
captures below describe that experiment. The [Windows workspace
decision](../reference/betterzip-6.md#windows-workspace) for
[#843](https://github.com/stokaro/arcforge/issues/843) supersedes its hosting
model. WinUI owns the packaged window and its dispatcher.

Windows task dialogs have no dark style, so the question about unsaved changes
is white in dark mode. WinUI 3 has a dark dialog, and it is the present native
control set of Windows. This research answers whether WinUI controls can live
in the window that winit and eframe own.

## Answer

They can. A prototype puts three WinUI surfaces into the real ArcForge window:

- the question about unsaved changes, as a `ContentDialog`;
- the menu of an archive row, as a `MenuFlyout` at that row;
- a `CommandBar` with three commands, under the archive.

The original trial used the optional `winui` feature and
`ARCFORGE_WINUI=1`. The desktop now builds with that feature by default.
Run the islands experiment from a development folder without the bundled
runtime, with a compatible installed runtime and the trial switch enabled.

[Pictures](../../screenshots/winui/README.md) show all three in light and dark
mode on x64 and ARM64.

## Deployment comparison

WinUI is not a part of Windows. Its runtime, the Windows App SDK, has to come
from somewhere:

| | Beside the program | Installed once per computer |
| --- | --- | --- |
| Download | About 16 MB more. The x64 installer has 42 MB now | 125 MB more, from Microsoft's own installer |
| On disk | 43 MB more on x64, 50 MB on ARM64. ArcForge has 120 MB now | 126 MB on x64, 135 MB on ARM64, shared by all programs |
| Portable copy | Works | Shows the Win32 dialogs unless the computer has the runtime |
| First start on a computer | Like other starts | WinUI needed 1.7 s once, and up to 20 s right after its installation |
| Security updates | ArcForge has to ship them | Microsoft ships them |
| Windows 10 | Version 1903 or later | Needs one more library, the bootstrapper |

**Selected deployment beside the program.** It adds no installation step, it works
in the portable copy, and ArcForge always runs with the version it was tested
with. The price is a duty: when Microsoft fixes a security problem in the
runtime, ArcForge has to publish a build with the fix.

Both ways keep the Win32 dialogs as the fallback, also for Windows 10 before
version 1903.

## How the islands experiment works

One thread owns the ArcForge window, egui and all WinUI objects. winit keeps
its message loop. A surface is a `DesktopWindowXamlSource`, a child window of
the ArcForge window.

```mermaid
flowchart TD
  L[winit message loop] -->|every message first| P[ContentPreTranslateMessage]
  P -->|a key for a WinUI control| X[WinUI surface]
  P -->|all others| W[ArcForge window and egui]
  W --> H[Holder window]
  H --> X
  X -->|result, on the same thread| A[ArcForge command]
```

Five things are not in Microsoft's instructions for this case and cost the most
time:

1. **The keyboard could not leave a surface.** The runtime subclasses the
   direct parent of a surface and moves the keyboard into the surface whenever
   that parent gets it. With the ArcForge window as the parent, egui never got
   the keyboard back. An own child window, the holder, is now between them.
2. **A right click became a tap.** WinUI turns on `EnableMouseInPointer` for
   the whole process. winit takes the `WM_POINTER` messages of a mouse for a
   touch. The ArcForge window now hands them to `DefWindowProc`, which makes
   the usual mouse messages from them.
3. **Closing the window with an open menu ended in an access violation.** The
   order at the end is: the surfaces, `WindowsXamlManager.Close`, the
   dispatcher queue. A surface ends with `DesktopWindowXamlSource.Close` alone,
   which also drops its content. A surface that loses its window closes itself,
   and to set its content to nothing after that reads freed memory.
4. **The program did not end until the mouse moved.** Shift+F10 goes down in
   the ArcForge window and comes up in the menu. The window of the surface
   takes this for a request for the window menu and sends it to the ArcForge
   window, where Windows waits for a choice. The subclass of the ArcForge
   window now drops this request.
5. **The program started only with files that are never in memory
   afterwards.** The libraries that ArcForge has loaded are not all that it
   needs: WinUI also reads `Microsoft.ui.xaml.resources.common.dll`,
   `Microsoft.ui.xaml.resources.19h1.dll` and
   `en-us\Microsoft.ui.xaml.dll.mui` while it starts.

While the dialog is open, a subclass of the ArcForge window keeps the keyboard,
the mouse and the menu bar from it, as Windows does for a Win32 dialog. The
dialog is centered below the title row, and the window can still be moved,
resized and minimized.

The prototype lost the Win32 access keys. The desktop now carries the
marked letters over to the WinUI [access keys](https://learn.microsoft.com/en-us/windows/apps/develop/input/access-keys)
when the dialog opens. The template gives the default action an accent
style, so the keys belong on the live buttons. When WinUI attaches the
buttons after the opening event, the dispatcher retries only the missing
keys for up to two seconds. The Windows replay checks Alt+S for Save
and Alt+N for Don't Save on the first dialog through UI Automation,
cancels it with Escape, reopens it and uses
Alt+N on a temporary ZIP and compares its bytes with the original.

## Checked

[`research/winui/check.ps1`](../../research/winui/check.ps1) starts the program
on a hosted runner, sends real keys and clicks, and reads the UI Automation
tree. Windows Server 2025 x64 and Windows 11 ARM64 pass every step in light and
dark mode, with the runtime beside the program. Both also pass with an
installed runtime, and x64 passes with none.

| Step | Result |
| --- | --- |
| Tab and Shift+Tab | Go from the archive into the strip, through its three commands and out again, in both directions |
| Row menu | Opens at the row. The arrow keys, a submenu and Escape work, and a click outside closes it. The keyboard returns to the row |
| Question | Save has the focus. Tab goes through the three buttons only. Escape cancels |
| Behind the question | Undo, Search, Delete, F10, a click on the menu bar and the close box do nothing in ArcForge |
| Resizing | The question follows the window |
| 20 times open and close | The memory does not grow |
| Closing the window under an open menu | 30 times, at ten moments from 0 to 2 seconds after the key. Every run ends with code 0 |
| No runtime | The Win32 dialog and menu open, and the strip is absent |

Closing is the step that needed repetition. Before the last fix, 12 of 160
closings hung or crashed. After it, all 400 ended with code 0, half of them on
each architecture.

This experiment did not exercise Narrator, contrast, display scale changes,
touch, right-to-left languages or Windows 10. See the [subsequent desktop
runs](../../screenshots/p1-desktop/README.md#windows-11-arm64-high-contrast-and-two-displays)
for the WinUI application, which now owns the window. Windows 10 remains a
separate hardware check.

## Measured

Debug builds, the same program with and without the runtime. The time of a
start ends when UI Automation reports the rows of the archive, which adds up to
100 ms. "Reopened" is the median of 20.

| | x64 without WinUI | x64 with WinUI | ARM64 with WinUI |
| --- | --- | --- | --- |
| Start until the rows show, median of 30 | 494 ms | 562 ms | 967 ms |
| Start of WinUI, a part of it | | 26 ms | 31 ms |
| Menu after the key | 207 ms | 212 ms | 217 ms |
| Question, the first time | 235 ms | 157 ms | 388 ms |
| Question, reopened | 113 ms | 132 ms | 150 ms |
| Private memory after the start | 64 MB | 75 MB | 80 MB |
| Private memory after 20 questions | 67 MB | 97 MB | 97 MB |

The very first start with the runtime beside the program took 2.0 s on x64 and
2.4 s on ARM64. With a freshly installed runtime it was 3.3 s and 4.3 s, of
which WinUI needed 1.4 s and 1.7 s. One earlier run waited 20 s there.

## Bindings

`windows-rs` covers Windows itself, not the Windows App SDK. The bindings are
made with `windows-bindgen` 0.104.0 from the `.winmd` files of the SDK's NuGet
packages, version 2.7.2. [`filter.txt`](../../research/winui/bindings/filter.txt)
names the classes and methods in use. The original projection had 5,208 lines.
A job compares the committed file with a new one.

They need `windows-core`, `windows-collections` and `windows-future` 0.101.0.
The `windows` crate in ArcForge uses 0.62, so both are in the lock file. Only a
build with the feature compiles the new ones. All of them are under MIT or
Apache 2.0.

There is no XAML compiler. The controls are built in code, and one class
implements `IXamlMetadataProvider` and loads `XamlControlsResources`.

The original hand-written part had about 1,400 lines in
`crates/platform-windows/src/windows/winui`, with 27 `unsafe` blocks. They load
functions by name, handle the holder and the subclasses, and keep values of
the window thread in handlers that the bindings require to be `Send`. A new
version of the SDK means: change the number and the checksums in `fetch.ps1`
and the number in `runtime.rs`, run the job, and commit its file.

## License and support of the runtime

- The [license](https://www.nuget.org/packages/Microsoft.WindowsAppSDK/2.7.2/License)
  allows a program to carry the files that the NuGet package puts beside it. It
  asks for three things in return. The program has to add its own function. Its
  users have to agree to terms that protect Microsoft at least as much. The
  publisher answers for claims about the program. Both distributions now carry
  the proposed [terms for Windows](../../release/windows/TERMS.txt).
  Publisher review and acceptance by the recipients remain release work.
- The files must not come under a license that asks for source code or for the
  right to change them. MIT and PolyForm Strict do not.
- The package has its own notices (341 kB). Packaging checks them in the
  installation folder and [the inventory](../../THIRD_PARTY_NOTICES.md#windows-app-sdk-runtime)
  links the originals.
- The license allows data collection by Microsoft. On the [ARM64](https://github.com/stokaro/arcforge/actions/runs/52316200308/job/161798978880)
  and [x64](https://github.com/stokaro/arcforge/actions/runs/52316200308/job/161798978523)
  desktops, the packaged debug application at `27ab70ebb` had no TCP or UDP
  endpoints in 22 samples per architecture. The replay sampled the ArcForge
  process after window captures, including menu, preview and editing scenes.
  It recorded only counts. Brief connections, other processes and untested
  actions are outside that measurement. The Windows terms retain the notice.
- Version 2 came out on 2026-04-29 and is
  [serviced until 2027-04-29](https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/release-channels),
  so ArcForge would move to a new version at least once a year.
- The SDK [works on Windows 10 version
  1809](https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/support).
  Classes in the manifest of a program, which the variant beside the program
  uses, [need version
  1903](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests).
  The functions that add an installed runtime [need Windows
  11](https://learn.microsoft.com/en-us/windows/win32/api/appmodel/nf-appmodel-trycreatepackagedependency).

## Repeat it

The [workflow](../../.github/workflows/probe-winui.yml) runs by hand. It fetches
the packages from nuget.org, makes the bindings, builds both variants and runs
the check. The files are in [`research/winui`](../../research/winui).
