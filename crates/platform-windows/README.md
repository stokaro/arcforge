# Windows presentation boundary

This crate shows Windows' own task dialog for questions that need a native
answer, starting with the unsaved-changes alert (#171). The desktop app
translates the workspace's toolkit-free `NativeAlert` into an `Alert` and
back; the crate imports neither egui nor the archive core. Later Win32
presentation, such as the native context menus in #162, belongs here too.

The task dialog shows the question as the main instruction in the larger
font and the consequence below it. Buttons carry access keys (`&Save`,
`Do&n't Save`). Cancel follows them as a custom button with the `IDCANCEL`
ID, so its label is in the alert's language rather than the system's.
Enter chooses the first button, or Cancel when the choice loses changes;
Escape or the close box cancels. Save prompts have no icon; Discard and
Revert show the warning icon.

## Audited unsafe scope

All unsafe code is confined to `src/windows.rs`, compiled only on Windows.
Other modules deny unsafe code; other workspace crates continue to forbid it.

- The module makes one call, `TaskDialogIndirect`, with a `TASKDIALOGCONFIG`
  built on the stack. Every string is a NUL-terminated UTF-16 buffer and the
  button array is a `Vec`, all owned by the calling function and alive until
  the call returns. The dialog does not keep these pointers afterwards.
- No callback is registered (`pfCallback` is `None`), so Windows never calls
  back into Rust.
- The owner window is the `HWND` value of the app's raw window handle; the
  crate passes it to Windows and never dereferences it. The call blocks in the
  dialog's modal loop, so the app runs it on its own thread, as rfd does.
- A failed call returns its `HRESULT` as `Answer::Unavailable`; the workspace
  logs it and keeps the document. An unknown button ID is reported as Cancel.

The crate depends on `windows-sys` 0.61 (`Win32_Foundation`,
`Win32_UI_Controls`, `Win32_UI_WindowsAndMessaging`). The desktop
executable's Common Controls v6 manifest provides `TaskDialogIndirect`.
