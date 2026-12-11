# Windows Settings dialog

These frames show the dialog with two tabs. The present window has a list of
pages and a search field (#142). See
[Settings, Activity and Find a Command](../settings-and-activity/README.md#windows).

Windows Server 2025 x64 build 26100 (runner image `win25-vs2026`
20261129.326.1) at 96 DPI, light appearance and Mesa software OpenGL. The
frames include the system caption. The application is a debug build of
`p1/captures` at `c94bcf4e`, which shows the tab page behind the labels,
check boxes and radio buttons (#700); the earlier frames showed gray boxes
there. The application opens an isolated, generated ZIP filename-evidence
fixture. The probe checks its bytes after the replay.
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/48592890654/artifacts/16426809951)

| Scene | Frame | Observed input and result |
| --- | --- | --- |
| General | [520 × 437](01-general.png) | Ctrl+, opens the owned Settings dialog and makes the archive window inactive. Focus starts at General. |
| Toolbar | [520 × 437](02-toolbar.png) | Right Arrow switches to Toolbar. Select Open with the keyboard, move it up, then hide Files and select Text only. Settings are saved while the dialog is open. |
| Compact Toolbar | [363 × 364](03-compact-toolbar.png) | Reopen Settings and drag the resize border down to its minimum. The command list scrolls. Its selected Files row is still hidden. Restore defaults and Close remain visible, and the reset restores all nine commands and Automatic labels. |

Escape returns focus to the archive. Command availability opens its own
dialog. A filename fallback choice enables Recovery, and Review opens the
filename review for the fixture. The probe uses both keyboard and pointer
input. [Replay report](replay.json)

The managed UI Automation client reports generic panes for the Settings
controls and for the command catalog's Close button. A separate replay of
the earlier build queries the same native controls through Microsoft Active Accessibility
(MSAA). The tab control exposes General and Toolbar, the named Command order
list exposes all nine items, and the two Settings buttons expose their
check box and push-button roles. Narrator remains unverified.
[Comparison report](accessibility.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/47784376253/artifacts/16043784663) · [Windows role reference](https://learn.microsoft.com/en-us/windows/win32/winauto/object-roles)

The hosted replay builds `cargo build --locked --target x86_64-pc-windows-msvc
-p arcforge`, prepares the pinned Windows capture driver, and runs its input
script with Windows PowerShell. The workflow checks that the product sources
match `c94bcf4e` before it builds. [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/48592890654) ·
[Earlier replay workflow and source](https://github.com/stokaro/arcforge/tree/59868148a30621e9c1b570b37c93a1b56409e626)
