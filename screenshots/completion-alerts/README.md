# Completion alerts

The manual test of the notification after an archive operation (#785), on
disposable desktops:

- [Windows](windows/README.md): the desktop app with the portable ZIP and the
  MSI before and after the fixes (runs 50488198367 and 50616880005) on Windows 11 Arm64 and
  Windows Server 2025 x64 runners. Steps 1 to 6 of the issue, with the
  notification, the click, the icon in the notification area, quitting from the
  taskbar and Do Not Disturb.
- [macOS](macos/README.md): `afc create --after-notify` in Terminal on macOS 14,
  15 and 26, the banner and Notification Center entry under Script Editor, and
  what macOS 15 needs before it shows any.

The Windows test found two faults, fixed on the same branch: a notification
that waited until a minimized window was shown again, and a click on it that
left the window minimized.
