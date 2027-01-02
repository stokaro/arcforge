# Windows presentation boundary

License: [PolyForm Strict 1.0.0](LICENSE), unlike the rest of ArcForge
([licensing](../../docs/decisions/licensing.md)).

This crate shows Windows' own task dialog for questions that need a native
answer, starting with the unsaved-changes alert (#171). The desktop app
translates the workspace's toolkit-free `NativeAlert` into an `Alert` and
back. The crate also provides Windows caption integration, the fallback menu
bar, native popup menus, and the archive password dialog. Its inputs describe
available commands and icons without importing egui or the archive core.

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
The Windows calls of the core and the command-line program are in
[`arcforge-platform-fs`](../platform-fs/README.md).

File-type icons call `SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES` on a worker.
The input is a generated suffix or directory hint. The Shell does not need an
archive member on disk. Windows Imaging Component converts and scales the owned
icon before returning a bounded RGBA bitmap. The worker releases the native icon
and COM interfaces on the same thread.
[Shell icon lookup](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow) · [Windows Imaging Component](https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nn-wincodec-iwicimagingfactory)

- On composited Windows 11 windows, a UI-thread subclass extends the top frame
  into the client so the menu headings and title can share one row. The
  48 DIP document band needs a taller control group than DWM supplies.
  On the local desktop, the workspace paints the three faces over that group.
  The subclass returns HTMINBUTTON, HTMAXBUTTON and HTCLOSE and reports the
  same screen rectangles to WM_GETTITLEBARINFOEX. It leaves the upper edge
  available for resizing. A non-client press captures the pointer until it is
  released or cancelled. Release over the same button posts WM_SYSCOMMAND.
  The normal Close route still handles unsaved changes. Non-client hover and
  the system menu remain available to Windows. Blank title space is draggable.
  In contrast themes and remote sessions, DWM draws and handles the controls.
  For a maximized DWM frame the subclass checks the individual system button
  rectangles when the initial hit test reports client or title space.
  The client menu buttons share one Win32 menu tree per opening. A
  [message filter](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw)
  runs only on the owning UI thread during caption popup tracking. It switches
  the native popup when the pointer crosses a heading or a root arrow key
  moves to the next heading. Windows handles child menus and screen edges.
  Context menus use the ordinary popup path without this filter.
  Windows 10 and windows where frame extension is unavailable use the standard
  title bar and attached Win32 menu. [Microsoft custom frame guidance](https://learn.microsoft.com/en-us/windows/win32/dwm/customframe)
- Move to Recycle Bin uses the Windows shell with Undo and a warning before
  permanent deletion. The shell can select Yes again after `WM_INITDIALOG`.
  A thread-local `WH_CALLWNDPROCRET` callback sets the default and focus to
  the negative button when the dialog is shown. Windows can use either
  `IDCANCEL` or `IDNO` for that button. The callback never approves an action.
  The guard spans only `SHFileOperationW`. If registration fails the archive
  stays put. [Unattended actions](../platform-fs/README.md) always decline.
- Both title bars let Windows open the system menu. While processing the
  Alt+Space system command, a message filter on this window's UI thread
  ends menu tracking at Escape. The editor can then receive the next key.
  The desktop host drops a printable space paired with the original shortcut
  while retaining ordinary typing, key releases and AltGr.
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
- A window that cannot start is reported by `show_report`, a task dialog
  with Close as its only button (#59). Before it shows one,
  `GetProcessWindowStation` and `GetUserObjectInformationW(UOI_FLAGS)` check
  `WSF_VISIBLE`; in an invisible window station, as for a service, nothing is
  shown and the program exits. `IsWow64Process2` with the current process's
  pseudo handle tells whether Windows runs on Arm, also for an emulated x64
  build, so the report can name the Arm graphics package.
- `SessionEnd` subclasses the desktop window on its UI thread with
  `SetWindowSubclass`, passing boxed state that outlives the subclass. On
  `WM_ENDSESSION` it posts `WM_CLOSE`; on `WM_NCDESTROY` it removes itself,
  and dropping it removes the subclass while the window lives.
  `RegisterApplicationRestart` copies its NUL-terminated argument string.
  When the app reports unsaved changes, `WM_QUERYENDSESSION` for a logoff or
  shutdown (not `ENDSESSION_CLOSEAPP`) registers a reason with
  `ShutdownBlockReasonCreate`, posts `WM_CLOSE` and returns `FALSE`; the
  next `WM_ENDSESSION` destroys the reason.
- `desktop_open.rs` uses a mutex scoped to the Windows session, desktop and
  settings profile. Its owner holds it until its message-only window has
  stopped. A later launch verifies the receiving executable, then uses a
  bounded `WM_COPYDATA` call with native UTF-16 paths. The receiver validates
  the packet and copies paths into a bounded queue on its own thread. The UI
  thread routes the request and raises the selected window only through
  Windows' foreground rules. [Message-only windows](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#message-only-windows) · [Data message lifetime](https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-copydata) · [Foreground permission](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-allowsetforegroundwindow)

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

- Extraction options use an owned `DialogBoxIndirectParamW` window with native
  combo boxes, edit controls, buttons, and check boxes. Its aligned template
  and callback state live through the modal loop on the dialog thread. The
  dialog stores a pointer to that state in `DWLP_USER`. Programmatic updates
  guard synchronous control notifications from reentering the form state.
  The workspace assigns each draft a serial and validates edits on its own
  thread. The dialog enables Continue after applying the latest revision. A
  disconnected update channel closes the form. Destination and confirmation
  actions reach the workspace after Windows closes the form and releases its
  owner. Display strings never replace the native destination path.

- Extraction conflicts use an owned dialog with a virtual `SysListView32`.
  Win32 holds selection and focus. The dialog asks the workspace's read-only
  row view for visible cell text, and native combo boxes submit choices for
  the selected item or all compatible items. The workspace applies actions to
  the current review serial and validates the revision before enabling
  Extract. Enter while a choice is pending can only proceed with that choice's
  revision. The dialog shows the full review notice in a scrollable,
  read-only edit field. [Virtual list-view controls](https://learn.microsoft.com/en-us/windows/win32/controls/list-view-controls-overview)

- Settings, Activity, Find a Command, Select by Filter and New archive show an
  `arcforge-form` `Form` in a resizable dialog with system controls. The steps
  of New archive are a list view whose rows `steps.rs` draws with the theme,
  because the system has none with two lines that is dark too. The new password
  is in two edit controls with `ES_PASSWORD`. Their text is read into memory
  that is wiped, and goes out only when both are the same.
  `FormWindow` runs each one on a thread of its own with its own message loop.
  The archive window leaves a new form in a mailbox and posts a message.
  Nothing waits for the other thread, except `close`, which returns when the
  window is gone and its owner is on again. It answers sent messages
  meanwhile, because enabling and activating the owner sends some to the
  archive window's thread.
- Both dialog procedures read their session from `DWLP_USER`, which the
  creation parameter sets. The session outlives its windows and is cleared
  with their last message. Nothing in it stays borrowed across a call that
  can send a message. `WM_NOTIFY` and `WM_GETMINMAXINFO` are the only
  messages whose pointers it follows, while the message is handled.
- A thread's windows are not destroyed with an owner on another thread, so a
  timer looks whether the owner still exists. A window that is the owner of a
  question lends its handle through `HasWindowHandle`; user32 refuses it once
  the window is gone.
- A text field can report each change instead of the finished text. The
  window's thread can then read a form that is older than the text, so each
  form has the number of edits it knows, and an older one leaves the texts
  alone. While an input method has unfinished text in a field, new controls
  for the same page wait. `ImmGetContext`, `ImmGetCompositionStringW` without
  a buffer and `ImmReleaseContext` ask for that text on the window's thread,
  which releases the context before anything else runs.
- Screen readers get the name of a field or a list from the label before it
  in the Tab order. Controls without a visible label have a hidden one.
  `form_pictures` draws the windows into files, for a look at them without a
  desktop. The layout test needs a scalable font named Segoe UI, which the
  Windows Server Core container does not have.
- These windows follow View > Appearance while they are open. The dark look
  uses the theme classes of Explorer and of the file dialogs,
  `DarkMode_Explorer`, `DarkMode_CFD` and `DarkMode_ItemsView`, which have no
  documentation; Windows Terminal and Notepad++ use them too. Documented
  messages color the rest. It is on only where the dark menus below work. A
  contrast theme keeps its own colors. `dark.rs` draws the parts for which
  the theme has no readable color: the title of a check box, the hint of an
  empty field and, in both appearances, a label that is off. The task dialogs
  stay light.
- The dialogs made from a template (Open by Path, the options, conflicts and
  progress of an extraction, and the passwords) get the same dark look in
  `dark_dialog.rs` when they open, and keep it until they close (#804).

- Extraction progress uses an owned dialog with a native progress-bar
  control and Cancel button. A workspace stage owns each dialog session.
  Cancel signals the workspace once and keeps the modal loop active until
  the stage ends. The session closes before the next extraction dialog can
  take the archive owner.
  [Windows progress bar controls](https://learn.microsoft.com/en-us/windows/win32/controls/progress-bar-controls)

- Archive passwords (#49) are asked in a modal dialog built from an in-memory
  `DLGTEMPLATE` and run by `DialogBoxIndirectParamW`. CredUI was rejected:
  `CredUIPromptForWindowsCredentialsW` and `CredUIPromptForCredentialsW` ask
  for a user name or show a Windows credential tile, and an archive password
  has no user. Safe code in `src/password_dialog.rs` builds the template and
  its layout, and is tested on every platform. The template is held in a
  `Vec<u32>`, so it starts on a 4-byte boundary, and each item is aligned to
  4 bytes. Controls use the predefined button, edit and static class atoms.
  Strings are NUL-terminated UTF-16 with any inner NUL removed. Compile-time
  assertions compare the template's style constants with windows-sys.
- The dialog has a heading and a detail (`SS_NOPREFIX`), and a label above
  each `ES_PASSWORD | ES_AUTOHSCROLL` edit with `WS_EX_CLIENTEDGE`. A label
  gets a colon and an access key that moves to its field. The second edit
  exists only for a new password. OK (`IDOK`, the default button) and Cancel
  (`IDCANCEL`) sit at the bottom right; Enter and Escape choose them, and
  the focus starts in the first edit. The font is the system message font
  that task dialogs use, read with `SystemParametersInfoForDpi` at 96 DPI
  (Segoe UI 9 pt on English Windows). "MS Shell Dlg" is not used: in a
  `DLGTEMPLATE` it resolves to Microsoft Sans Serif, and `DS_SHELLFONT`
  applies only to `DLGTEMPLATEEX`, where it gives Tahoma.
- On `WM_INITDIALOG` the dialog measures its text with `DrawTextW` in its
  own fonts, places the controls with the guideline spacing (7 DLU margins,
  14 DLU high buttons at least 50 DLU wide), fits its height, and centers on
  the owner inside the owner's monitor work area. The heading takes the
  theme's main instruction color and its size relative to body text
  (`TEXTSTYLE`, `TEXT_MAININSTRUCTION`); under High Contrast it keeps the
  system color. After `WM_DPICHANGED` the dialog measures itself again. The
  heading font is deleted after the dialog is destroyed.
- The dialog procedure reaches its session through `GWLP_USERDATA`, set from
  the `lParam` of `WM_INITDIALOG`. The session lives on the calling frame
  until `DialogBoxIndirectParamW` returns, after the dialog's last message.
  Messages before `WM_INITDIALOG` find no session and go to the dialog
  manager. With a dismissal signal, a 100 ms timer on the dialog polls it
  and ends the dialog as Cancel.
- On OK each edit is read with `GetWindowTextLengthW` and `GetWindowTextW`
  into a `Vec<u16>`, decoded into a `String` allocated large enough that it
  never reallocates, and the `Vec` is zeroed with volatile writes. On OK,
  Cancel, a dismissal, or a `WM_DESTROY` that comes first, each edit's text
  is overwritten with spaces of the same length, then emptied, and its undo
  buffer cleared. The control's memory belongs to Windows, so this is best
  effort. The caller receives the strings and moves them into zeroizing
  buffers; a reply turned into Cancel by a dismissal wipes them first.
  `PasswordReply` has no `Clone`, and its `Debug` output shows neither
  string. `Unavailable` carries only the Win32 error number: -1 from
  `DialogBoxIndirectParamW` reports `GetLastError`, and 0 an invalid owner.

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
- In Formats, the **File Explorer icons** combo box has three noninteractive
  native static controls. Load ZIP, 7z, and TAR from the executable's icon
  groups at 48 logical pixels using the dialog DPI. Replace all three
  handles before releasing the old set. In the open list, arrow keys and
  pointer movement change only the samples. Read the highlighted index
  after Windows handles a mouse move. Hover can change the index without
  a selection notification. Escape restores the committed choice. Keep the requested
  samples visible while the worker is writing. No sample represents a mixed
  or unavailable installation.
- At startup, before the event loop, `windows/contrast.rs` reads the current
  user's Accessibility TextScaleFactor with `RegGetValueW`. Only a DWORD is
  accepted. Missing and out-of-range values leave text at its default size.
  The font settings apply to a new process. Monitor changes do not compound them.
- File Explorer icon styles run on a worker. The private
  `windows/archive_icons.rs` adapter uses `RegOpenKeyExW`, `RegGetValueW`
  and `RegSetValueExW` on existing current-user ArcForge classes. Each
  owned handle closes once with `RegCloseKey`. Match the installed open
  command and both allowed icon resources before writing. Recheck the
  command and old value at each write, including rollback in reverse order.
  A concurrent writer can still race the final check. An incomplete restore
  reports an error. Reopening Settings reads the registry again. After any
  changes send one [SHChangeNotify](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shchangenotify)
  for `SHCNE_ASSOCCHANGED` with null items. No elevated or machine-wide
  writes, file association changes or cache deletion are involved.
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
  for the file from `IShellItem::BindToHandler`. Canonical temporary paths
  can use a verbatim Windows prefix. The Shell receives the ordinary drive
  or UNC spelling when both spellings resolve to the same file.
  Choose another app calls
  `SHOpenWithDialog` with `OAIF_EXEC`, and with the dialog's own "Always use
  this app" checkbox (`OAIF_ALLOW_REGISTRATION`, `OAIF_REGISTER_EXT`), as
  Explorer does; a cancelled dialog is not an error.

- Notifications (#64) are an icon in the notification area with its text
  (`Shell_NotifyIconW`). Each has a thread of its own with a message-only
  window, which takes a click and brings the archive window to the front. The
  icon goes away with a click, when ArcForge is in front again after ten
  seconds, or when it quits (`remove_notifications`): Windows drops the text
  with the icon. The texts are copied into fixed arrays, cut between
  characters. A toast needs an application identity, which a portable copy
  cannot have without a registry key or a shortcut.
  [Notifications and the notification area](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area)

- The save panel of Convert Archive (#502) is the common item Save dialog,
  `IFileSaveDialog` from the `windows` crate. Its "Save as type" list is
  the archive type: `SetFileTypes` lists each type with the pattern
  `*.<suffix>`, `SetFileTypeIndex` selects the current one, and
  `GetFileTypeIndex` reports the one chosen. `save_file` refuses an empty
  list, a selection outside it, text with a NUL, and a suffix that is
  empty, starts with a dot, or holds a wildcard, `;` or a path separator,
  before any call. The strings and the `COMDLG_FILTERSPEC` array are NUL-terminated
  buffers owned by `save_file`'s frame until the dialog closes; the dialog
  copies them. An event sink made with the `windows` crate's `implement`
  macro answers `OnTypeChange`: it reads the name with `GetFileName`, frees
  it with `CoTaskMemFree`, replaces the previous type's suffix with the
  chosen one (safe code in `src/save_name.rs`, tested on every platform),
  and sets the name and the default suffix, as Windows applications keep
  the name with the type. `OnFileOk` reads the name field the same way and
  keeps the text in an `Rc<RefCell<…>>` it shares with `save_file`; it
  always returns S_OK. When the result is that text with the default suffix
  added and the text ends in another offered type's suffix, `save_file`
  reports the text (safe code in `typed_name`), so the workspace switches to
  that type. The other events return S_OK or `E_NOTIMPL`, so the dialog
  keeps its own overwrite question (`FOS_OVERWRITEPROMPT`). The sink is
  advised before `Show` and unadvised after it. The dialog runs on
  the calling thread in a single-threaded apartment entered with
  `COINIT_DISABLE_OLE1DDE` and left by a guard (or the thread's existing
  apartment), so the app calls it off its event loop, as rfd does. A
  canceled dialog (`ERROR_CANCELLED`) is `None`; the chosen path comes from
  `GetDisplayName(SIGDN_FILESYSPATH)`, freed with `CoTaskMemFree`.

The crate depends on `windows` 0.62 (`Win32_Foundation`,
`Win32_Graphics_Imaging`, `Win32_System_Com`, `Win32_UI_Shell`,
`Win32_UI_Shell_Common` and `Win32_UI_WindowsAndMessaging`), on
`windows-core` 0.62, whose name the `implement` macro's code uses, and on
`windows-sys` 0.61 (`Wdk_System_SystemServices`,
`Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_System_Com`,
`Win32_System_LibraryLoader`, `Win32_System_Recovery`, `Win32_System_Shutdown`,
`Win32_System_StationsAndDesktops`, `Win32_System_SystemInformation`, `Win32_System_Threading`,
`Win32_UI_Accessibility`, `Win32_UI_Controls`, `Win32_UI_HiDpi`,
`Win32_UI_Input_Ime`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Shell`, and
`Win32_UI_WindowsAndMessaging`).
The desktop executable's Common Controls v6 manifest provides `TaskDialogIndirect`
and the themed edit and button controls.

### Open by Path

The native path dialog uses a DWORD-aligned `DLGTEMPLATE` with a standard
edit control. A dialog thread runs Win32's modal message loop. The app
passes the owner HWND and a native draft, and receives the edited text and
confirmation as owned Rust values. The shared workspace alone opens files.
