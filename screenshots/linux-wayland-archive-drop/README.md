# Copy an archive entry to Nautilus over Wayland

Nautilus shows the copied `Guide café.txt` while ArcForge keeps the source
ZIP open. The original 1024 × 768 image shows both windows in a light, 1×
nested Sway 1.9 session on Ubuntu 24.04 with Nautilus 46.4.

[Completed copy](01-nautilus-copy.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49035559759/artifacts/16642801808)

The [native replay](https://github.com/stokaro/arcforge/blob/90cf9f7476a7b3c611d54020a412f184eea5059b/probe/check-arcforge-wayland-drop.sh)
used the debug ArcForge workspace with its experimental Wayland source
enabled. It created a one-entry ZIP using Python's standard library. The
runner kept the same ArcForge and Nautilus windows for all three gestures.

1. Hold the selected entry over Nautilus. Verify that no private copy folder
   or destination file exists. Release and compare the copied bytes.
2. Hold the next drag over Nautilus, move back into the compositor gap and
   release. Verify that the private copy count and destination are unchanged.
3. Repeat Copy, compare the copied bytes, and wait until Nautilus exposes
   the file in its accessibility tree before capturing the screen.

The ZIP also matched byte for byte after each gesture.

## Update after editing a dragged-out file

[Mousepad save and ArcForge's update question](02-editor-update.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49035936856/artifacts/16642333807)

The opt-in workspace at `5e8d8757` handed the same file to Mousepad under
Wayland. The observer checked the text in the editor through accessibility,
typed a replacement, and saved it with Mousepad's Save command. ArcForge
detected the resulting private file edit and showed its native GTK update
question. Choosing Update Archive staged a replacement while the ZIP on
disk stayed byte for byte unchanged.

The [Save replay](https://github.com/stokaro/arcforge/actions/runs/49036698670)
at `9659a2a9` also saved the archive. Python's ZIP reader independently
verified the edited member and the unchanged sibling.

## Recover a file edited after quitting

[Startup recovery after Mousepad saved](03-editor-recovery.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49038158751/artifacts/16644605839)

The `4404a7df` replay used Mousepad and the same light 1× nested Sway
session. The file stayed open in Mousepad across a normal ArcForge quit and
an immediate restart. After quitting again, the observer saved a new
Mousepad edit, relaunched ArcForge and waited for the native GTK recovery
question. The source ZIP still matched the original bytes. This build's
existing question also says the prior session ended unexpectedly after a
normal quit.

[Update in Archive](04-editor-update-in-archive.png) ·
[Recovered edit staged in ArcForge](05-editor-recovery-staged.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49040762344/artifacts/16645426267)

The `5762233f` replay relaunched ArcForge without an archive argument.
Choosing Update in Archive opened the original ZIP and staged the recovered
file. Before Save, the ZIP still matched the original bytes. After Save,
Python’s ZIP reader found the recovered bytes and the unchanged sibling.

[A newer editor save remains recoverable](06-newer-editor-recovery.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49041805883/artifacts/16645602053)

The `59402fb6` replay checked two restarts after publishing the recovered
edit. The first restart offered no duplicate recovery. After another real
Mousepad save, the next restart offered to recover the newer bytes. The
published ZIP still contained the first edit and the untouched sibling.

## Copy a folder to Nautilus

[Nautilus shows the copied folder](07-nautilus-folder-copy.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49042487712/artifacts/16645354955)

The `a56810ff` replay used the opt-in debug build on Ubuntu 24.04 with
Nautilus 46.4 and a light 1× nested Sway 1.9 session at 1024 × 768. The
synthetic ZIP contained `Project café`, with a text file, a nested binary
file, and an empty directory, plus a separate unselected folder. The
observer checked the exact contents in Nautilus after two Copy gestures
and found no new staging or destination output after the intervening
canceled drag. The source ZIP stayed byte for byte unchanged. Both private
staging trees survived a normal quit and the next startup.

## Copy a folder and a file together

[The selected folder and file in Nautilus](08-nautilus-mixed-copy.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49043392531/artifacts/16646377194)

The `b2b687fe` replay added a separate `Release notes.txt` to the same
synthetic ZIP. In the light 1× nested Sway session, the observer selected
that file and `Project café` together in ArcForge. Nautilus received both
items after each of two releases. The observer checked their exact bytes,
the empty subdirectory, the unchanged ZIP, and the absence of new output
from the intervening cancellation. The private file copies and staging
trees still had the expected contents after normal quit and the next startup.

## Reopen the archive after an editor save

[Update question after Close Archive](09-editor-update-after-close.png) ·
[Reopened archive with a staged replacement](10-editor-reopened-archive.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49044474794/artifacts/16645949143)

The `f4bc3ba3` replay ran in the same light 1× nested Sway session on
Ubuntu 24.04 with the opt-in Wayland build. Mousepad received the synthetic
ZIP's text file. The observer used Close Archive and left ArcForge running,
saved different bytes in Mousepad, and activated Update Archive in the
native GTK question. The same ArcForge process reopened the source ZIP and
staged the replacement while the ZIP on disk stayed unchanged. After Save,
Python’s ZIP reader found the new text and the untouched sibling.

Expiration of private staging trees, other Wayland desktops, and X11
remain in [#540](https://github.com/stokaro/arcforge/issues/540).
