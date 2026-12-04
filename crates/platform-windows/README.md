# Windows presentation boundary

This crate shows Windows' own task dialog for questions that need a native
answer, starting with the unsaved-changes alert (#171). The desktop app
translates the workspace's toolkit-free `NativeAlert` into an `Alert` and
back. The crate also provides Windows caption integration, the fallback menu
bar, and native popup menus. Its inputs describe available commands and icons
without importing egui or the archive core.

The task dialog shows the question as the main instruction in the larger
font and the consequence below it. Buttons carry access keys (`&Save`,
`Do&n't Save`). Cancel, or OK for a report, follows them as a custom
button with the `IDCANCEL` ID, so its label is in the alert's language
rather than the system's. Enter chooses the first button, or the last one
when the choice loses changes or the alert is a report; Escape or the close
box chooses the last one. The main icon follows the Windows guidelines: none
for a question such as the save prompt, the warning icon for Discard,
Revert and results that leave something unchecked, and the error icon for a
file that did not open or a test that found damaged entries (#191).

## Audited unsafe scope

All unsafe code is confined to the private `windows` module, compiled only on Windows.
Other modules deny unsafe code; other workspace crates continue to forbid it.

File-type icons call `SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES` on a worker.
The input is a generated suffix or directory hint. The Shell does not need an
archive member on disk. Windows Imaging Component converts and scales the owned
icon before returning a bounded RGBA bitmap. The worker releases the native icon
and COM interfaces on the same thread.
[Shell icon lookup](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow) · [Windows Imaging Component](https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nn-wincodec-iwicimagingfactory)

- On composited Windows 11 windows, a UI-thread subclass extends the top frame
  into the client so the menu headings and title can share one row. DWM receives
  caption hit tests first. The subclass preserves the DPI-scaled resize grip and
  reports the blank part of the row as the title bar for system window gestures.
  The client menu buttons open the same native popup adapter as context menus.
  Windows 10 and windows where frame extension is unavailable use the standard
  title bar and attached Win32 menu. [Microsoft custom frame guidance](https://learn.microsoft.com/en-us/windows/win32/dwm/customframe)
- The native menu adapter keeps menu command IDs in order on the owner thread.
  The desktop host retains the corresponding command tree until it has applied
  the queued actions. Windows destroys an attached menu with its window.
  Detached menus are released before their item bitmaps. The client command
  strip is documented in the [design reference](../../docs/reference/betterzip-6.md).
- Association workers get application glyphs through `IAssocHandler`, extract
  icon handles with the Shell, and convert the pixels with WIC before returning
  them. The menu holds premultiplied bitmaps through popup tracking.
- Explicit graphical `--help` and `--version` can attach to the calling console
  when the GUI executable inherited no valid output stream. Desktop launch and
  the graphical Windows subsystem avoid automatic console creation.

- The module makes one call, `TaskDialogIndirect`, with a `TASKDIALOGCONFIG`
  built on the stack. Every string is a NUL-terminated UTF-16 buffer and the
  button array is a `Vec`, all owned by the calling function and alive until
  the call returns. The dialog does not keep these pointers afterwards.
- An alert with a dismissal signal registers a task dialog timer callback. The
  callback borrows the signal until `TaskDialogIndirect` returns and sends
  Cancel to the dialog HWND passed by that callback on the dialog's own thread.
  The other dialogs register no callback.
  [Task dialog timer](https://learn.microsoft.com/en-us/windows/win32/controls/tdn-timer) ·
  [Task dialog button message](https://learn.microsoft.com/en-us/windows/win32/controls/tdm-click-button)
- The owner window is the `HWND` value of the app's raw window handle; the
  crate passes it to Windows and never dereferences it. The call blocks in the
  dialog's modal loop, so the app runs it on its own thread, as rfd does.
- A failed call returns its `HRESULT` as `Answer::Unavailable`; the workspace
  logs it and keeps the document. An unknown button ID is reported as Cancel.

- Popup menus follow View > Appearance (#182). Windows gives dark menus
  only to a process that asks for them, through two uxtheme exports that
  have numbers but no names: 135, `SetPreferredAppMode`, and 136,
  `FlushMenuThemes`. Explorer, Notepad, Windows Terminal and Notepad++ call
  them; winit already calls the neighboring export 132 for the dark title
  bar. Export 135 has this meaning only from Windows 10 build 18362, so the
  module reads the build with `RtlGetVersion` first and leaves menus light
  on older builds. It loads uxtheme from System32 only, resolves both
  exports by number, and calls them with plain integers; neither keeps a
  pointer. If Windows removes or renumbers the exports, `GetProcAddress`
  returns null and menus stay light. The caller passes Light or Dark only:
  uxtheme's `AllowDark` mode themes only windows that opt in through export
  133, which winit does not call, so the desktop app resolves System from
  the theme egui reports and passes the result again whenever it changes.

- Popup menus may have submenus (Open with, #163). A submenu is a second
  popup menu attached with `MF_POPUP`; `DestroyMenu` on the top menu
  destroys it too. Item IDs number every line of the menu in one walk, so
  `TrackPopupMenuEx` returns a nested item's position directly.
- Open with (#163) uses the shell's association handlers. windows-sys
  declares the functions but not the COM interfaces, so `IEnumAssocHandlers`,
  `IAssocHandler` and `IShellItem` are declared by hand in the vtable order
  of `shobjidl_core.h`, typed only up to the last method called. Each
  interface pointer is held by a guard that calls `Release` once. Strings the
  shell returns are copied and freed with `CoTaskMemFree`; strings passed in
  are NUL-terminated buffers that outlive the call. Every call runs on a
  worker thread inside a single-threaded COM apartment entered and left by
  a guard (or the thread's existing apartment). Opening re-enumerates the
  handlers and invokes the one whose name matches, with an `IDataObject`
  for the file from `IShellItem::BindToHandler`. Choose another app calls
  `SHOpenWithDialog` with `OAIF_EXEC`, and with the dialog's own "Always use
  this app" checkbox (`OAIF_ALLOW_REGISTRATION`, `OAIF_REGISTER_EXT`), as
  Explorer does; a cancelled dialog is not an error.

The crate depends on `windows-sys` 0.61 (`Wdk_System_SystemServices`,
`Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_System_Com`,
`Win32_System_LibraryLoader`, `Win32_System_SystemInformation`,
`Win32_UI_Controls`, `Win32_UI_HiDpi`, `Win32_UI_Shell`, `Win32_UI_WindowsAndMessaging`). The desktop
executable's Common Controls v6 manifest provides `TaskDialogIndirect`.

### Open by Path

The native path dialog uses a DWORD-aligned `DLGTEMPLATE` with a standard
edit control. A dialog thread runs Win32's modal message loop. The app
passes the owner HWND and a native draft, and receives the edited text and
confirmation as owned Rust values. The shared workspace alone opens files.
