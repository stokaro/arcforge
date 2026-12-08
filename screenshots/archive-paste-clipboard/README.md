# Archive Paste and the system clipboard

The Linux replay used Debian 13.8 ARM64, Openbox 3.6.1, Xvfb 21.1.16 at
96 dpi, and ArcForge's light appearance. The client measured 1280 × 800 at
1×. The original 1600 × 1000 PNGs include the Openbox frame. Rust 1.100.1
built baseline `8be6cc3bb1ac343987cd0df57efaf198d288bfa3` and candidate
`6b31a74f55309805d3a3a80e7a4fa2020a41cf8b` with
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.

| Scene | Result |
| --- | --- |
| [01 · Baseline after Edit → Paste](linux-x11-arm64/before-menu-external.png) | A different process owns the clipboard with unrelated text. The archive still stages and selects `notes (copy).txt`. The title marks an unsaved change and the status bar reports one pending copy. |
| [02 · Candidate after Edit → Paste](linux-x11-arm64/after-menu-external.png) | With the same external text, the original `notes.txt` stays selected and visible in the inspector. The status bar reports the clipboard change with no pending edits. |

With the same replacement text, Ctrl+V stages the copy in the baseline and
leaves the archive unchanged in the candidate. Edit → Paste with an empty
clipboard also staged the copy in the baseline and leaves the archive unchanged
in the candidate. Both Ctrl+V and Edit → Paste still stage a copy while the
clipboard holds the path ArcForge copied. The candidate's positive menu result
was byte-identical to scene 01. The fixture kept its original bytes in all
scenes. The command strip, column labels, row selection and inspector were
readable in both captures.

## Reproduce

Create the synthetic fixture with Python 3. Its SHA-256 is
`cc1392869deef28d9b467349142566b06f2351a76a55ce1993d912615e8785a6`.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("clipboard-demo.zip", "w") as archive:
    for path, text in [
        ("notes.txt", "ArcForge clipboard fixture\n"),
        ("target/guide.txt", "Synthetic destination\n"),
    ]:
        entry = ZipInfo(path, (2026, 12, 2, 21, 8, 12))
        entry.create_system = 3
        entry.external_attr = 0o600 << 16
        archive.writestr(entry, text)
```

In the X11 session, start ArcForge on the fixture with a fresh
`ARCFORGE_PORTABLE_HOME` and light appearance. Select `notes.txt` in the
Outline and press Ctrl+C. Read `notes.txt` with
`xclip -out -selection clipboard`. From a separate process, run
`printf 'External clipboard text' | xclip -in -selection clipboard` and
read it back before using Edit → Paste or Ctrl+V. For an empty clipboard,
use `printf ''` in place of the replacement text. For the positive control,
use ArcForge's own clipboard contents. Start each run with the fixture
reopened. Capture the composed frame with `import -window root`.

## Plasma Wayland replay

The same source revisions and fixture ran on Debian 13.8 ARM64 with Plasma
6.3.6 and KWin Wayland 6.3.6. KWin's 1440 × 900 output at 1× ran inside
Weston 14.0.2 with Pixman. The unaltered 1600 × 1000 captures include the
outer display, Plasma panel, and KWin decorations. ArcForge opened a
1280 × 800 Wayland surface with `DISPLAY` unset and its light appearance
selected.

Use the same archive steps in the Wayland session. Read the clipboard
from a separate process with `wl-paste --no-newline --type text/plain`.
Replace its contents with
`printf 'External clipboard text' | wl-copy --type text/plain` and verify
the new payload before pasting. Wait for the selected file's verified
preview before Copy. The replay used outer desktop pointer and keyboard
input and confirmed a live Wayland surface in each application's protocol
trace.

| Scene | Result |
| --- | --- |
| [01 · Baseline after Edit → Paste](plasma-wayland-arm64/01-before-menu-external.png) | Both Edit → Paste and Ctrl+V stage a stale copy after another process supplies unrelated text. |
| [02 · Candidate after Edit → Paste](plasma-wayland-arm64/02-after-menu-external.png) | Both paths leave the original entry selected and report the changed clipboard without staging an edit. |
| [03 · Candidate after Ctrl+V](plasma-wayland-arm64/03-after-shortcut-own.png) | With its own copied path on the clipboard, ArcForge stages and selects `notes (copy).txt`. |

In separate clean sessions, Edit → Paste also staged the copy with
ArcForge's own path and left the workspace clean with an empty text
payload. Supply that payload with `printf '' | wl-copy --type text/plain`.
The original archive retained its SHA-256 in every completed scenario.
The composed frames preserve visible menu labels, all default Outline
columns, selected-row contrast, and the inspector. This replay covers
the stated clipboard scenarios at 1× in Plasma light appearance.

The workspace checks ran on macOS ARM64, including a simulated clipboard
response to the command sent by a native toolbar window. Native macOS replay
of the archive Paste scenarios remains open.

## Grouped Cut, Copy, and Paste on Windows and Wayland

These replays used the packaged main source
[`77c4f90f`](https://github.com/stokaro/arcforge/commit/77c4f90f68252c473c5475193300f390337344fa)
with a fresh profile and a synthetic `Clipboard Review.zip`. Its files were
`Amber`, `Bravo`, and `Target/Keep.txt`. The workspace opened in Outline and
used List to inspect complete paths after staging.

1. Select both root files with Shift+Down, copy them, and read the two
   names from the system clipboard. Focus Search Archive with the keyboard
   and paste. The search editor receives both names and the title stays clean.
2. Close search, reselect the files, and cut them. Replace the clipboard
   from a second process (`Set-Clipboard` or `wl-copy`). Click `Target` and
   press Ctrl+V. The workspace reports the clipboard change and stages no edit.
3. Cut both files again, click `Target`, and choose Edit → Paste. List shows
   both new paths under `Target` and neither original root path. One Undo
   restores both root files and one Redo stages the move again.
4. Undo the move. Copy the two root files, click `Target`, and use Ctrl+V.
   List shows both originals and both copies. One Undo removes the two copies,
   and one Redo restores them. The original ZIP retains its bytes throughout.

Windows UI Automation checked the exact search value. On Wayland, the
observer checked the focused Search Archive role and read the displayed
text from the composed frame. An earlier Plasma dark diagnostic missed
the search text with a narrow OCR crop. The passing Dark report uses
the visible Close search control to locate the field and verifies the
two pasted names.

| Session | Original captures | Replay reports |
| --- | --- | --- |
| Windows Server 2025 x64, Light at 96 DPI, 902 × 661 composed window | [Search](windows-x64/light-01-search-received-paste.png) · [Refusal](windows-x64/light-02-stale-paste-refused.png) · [Edit menu](windows-x64/light-03-edit-paste.png) · [Move](windows-x64/light-04-group-moved.png) · [Copy](windows-x64/light-05-group-copied.png) | [Report](windows-x64/light-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47921791976/artifacts/16104862591) |
| Windows 11 ARM64, Light at 96 DPI, 902 × 661 composed window | [Edit menu](windows-arm64/light-03-edit-paste.png) · [Move](windows-arm64/light-04-group-moved.png) · [Copy](windows-arm64/light-05-group-copied.png) | [Report](windows-arm64/light-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47921791976/artifacts/16105502219) |
| GNOME Shell 46 Wayland, ARM64 at 200%, 3000 × 1940 composed desktop | [Search](gnome-wayland-arm64/light-00-search-received-paste.png) · [Move](gnome-wayland-arm64/light-02-group-moved.png) · [Dark refusal](gnome-wayland-arm64/dark-01-stale-clipboard-refused.png) · [Dark copy](gnome-wayland-arm64/dark-03-group-copied.png) | [Light](gnome-wayland-arm64/light-replay.json) · [Dark](gnome-wayland-arm64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47920310243/artifacts/16105351108) |
| Plasma 6.6.7 Wayland, x64 at 100%, 1600 × 1000 composed desktop | [Search](plasma-wayland-x64/light-00-search-received-paste.png) · [Move](plasma-wayland-x64/light-02-group-moved.png) · [Dark refusal](plasma-wayland-x64/dark-01-stale-clipboard-refused.png) · [Dark copy](plasma-wayland-x64/dark-03-group-copied.png) | [Light](plasma-wayland-x64/light-replay.json) · [Dark](plasma-wayland-x64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47922027152/artifacts/16105886632) |
