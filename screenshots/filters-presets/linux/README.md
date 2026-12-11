# Select by Filter and presets on Linux

Saved filters (#51, #47), presets (#48) and the actions afterward (#64) in the
real application, with keys only, in light and dark.

Ubuntu 24.04 ARM64 in a container, KWin Wayland with Breeze, a virtual screen of
1440 × 900 points at 1×. ArcForge is a debug build of `226e4d46` with the
capture feature. The pictures show the whole screen, so the title bars are
KWin's. The filter and Settings windows are drawn by ArcForge, because no
toolkit of the system belongs to them; the questions and reports are the native
alerts of Plasma.

The archive has 15 entries: notes, four JPEG and four RAW photos, a `.DS_Store`
and an empty folder. `Plan.txt` is in the destination already, so the extraction
skips it and the archive must stay where it is.

| Scene | Pictures |
| --- | --- |
| Select by Filter in the Edit menu | [light](light/01-edit-menu.png), [dark](dark/01-edit-menu.png) |
| A new filter. Its one rule has no value yet | [light](light/02-filter-new.png), [dark](dark/02-filter-new.png) |
| A rule, with the list made while its value was typed | [light](light/03-filter-rule.png), [dark](dark/03-filter-rule.png) |
| A saved filter with a rule that leaves entries out | [light](light/04-filter-saved.png), [dark](dark/04-filter-saved.png) |
| A filter that takes nothing | [light](light/05-filter-takes-nothing.png), [dark](dark/05-filter-takes-nothing.png) |
| What the filter took is selected in the archive | [light](light/06-filter-selected.png), [dark](dark/06-filter-selected.png) |
| Extract with Preset in the File menu | [light](light/07-extract-with-preset.png), [dark](dark/07-extract-with-preset.png) |
| The Extract window names the preset and what follows | [light](light/08-extraction.png), [dark](dark/08-extraction.png) |
| The question about the permissions of the files | [light](light/09-extraction-metadata.png), [dark](dark/09-extraction-metadata.png) |
| The report of the extraction | [light](light/10-extraction-complete.png), [dark](dark/10-extraction-complete.png) |
| The archive stays, because one file was skipped | [light](light/11-archive-stays.png), [dark](dark/11-archive-stays.png) |
| The archive window after both alerts | [light](light/12-after-the-alerts.png), [dark](dark/12-after-the-alerts.png) |
| New Archive with Preset in the File menu | [light](light/13-new-archive-with-preset.png), [dark](dark/13-new-archive-with-preset.png) |
| The question what to add | [light](light/14-choose-items.png), [dark](dark/14-choose-items.png) |
| The file panel with a file chosen | [light](light/15-items-chosen.png), [dark](dark/15-items-chosen.png) |
| The review of the new archive | [light](light/16-creation-review.png), [dark](dark/16-creation-review.png) |
| The new archive, with the notification shown | [light](light/17-archive-made.png), [dark](dark/17-archive-made.png) |
| Settings > Filters | [light](light/18-settings-filters.png), [dark](dark/18-settings-filters.png) |
| Settings > Presets | [light](light/18-settings-presets.png), [dark](dark/18-settings-presets.png) |
| Activity, with the operations and the actions after them | [light](light/19-activity.png), [dark](dark/19-activity.png) |

`replay.json` of [light](light/replay.json) and [dark](dark/replay.json) has the
window with the focus and the controls AT-SPI names in each scene, and no
finding. It lists scenes 03 and 05 as unsettled, because the caret blinks there.

[`capture_linux_filters_presets.py`](../../../scripts/capture_linux_filters_presets.py)
makes the pictures, through `scripts/run_linux_desktop_replay.sh`.

Not checked here: GNOME, X11, fractional scales, and the sound of the
notification.
