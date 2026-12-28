# F · Create an archive

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [E · Follow operations and recover output](E.md) · [G · Edit, save and recover](G.md)

Design renders · 13 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [F01. New archive in one step](#f01-new-archive-in-one-step)
- [F02. Password confirmation](#f02-password-confirmation)
- [F03. Files and exclusions](#f03-files-and-exclusions)
- [F04. Purpose and format](#f04-purpose-and-format)
- [F05. Compression and ZIP limits](#f05-compression-and-zip-limits)
- [F06. Protect file contents](#f06-protect-file-contents)
- [F07. Split ZIP into volumes](#f07-split-zip-into-volumes)
- [F08. Review and save](#f08-review-and-save)
- [F09. Name the reusable preset](#f09-name-the-reusable-preset)
- [F10. Short form with advanced choices](#f10-short-form-with-advanced-choices)
- [F11. A name is already in use](#f11-a-name-is-already-in-use)
- [F12. Verify the new set](#f12-verify-the-new-set)
- [F13. Opening stopped after publication](#f13-opening-stopped-after-publication)

## F01. New archive in one step

Open New archive with four TIFF files from Projects. Focus starts on the name, with the stem selected.

![ArcForge Windows · F01 · New archive in one step](F01.png)

Create works immediately with these defaults. Review files or More options opens [F03](F.md#f03-files-and-exclusions). Enable the password switch for [F02](F.md#f02-password-confirmation). Escape closes without changing the open archive.

## F02. Password confirmation

Enable Use a password and enter two different values.

![ArcForge Windows · F02 · Password confirmation](F02.png)

Create stays unavailable. Preserve both fields, explain the mismatch beside the confirmation field and focus it. Correct it or switch off protection before continuing.

## F03. Files and exclusions

Choose Review files in [F01](F.md#f01-new-archive-in-one-step). A full window opens with all six destinations available in the left pane.

![ArcForge Windows · F03 · Files and exclusions](F03.png)

Delete removes the chosen input from the plan only. Left out shows every exclusion and reason. Next opens [F04](F.md#f04-purpose-and-format). Ctrl+Enter creates from any valid page. Escape closes the draft.

## F04. Purpose and format

Next from Files opens Purpose. The selected purpose supplies the format and the initial compression settings.

![ArcForge Windows · F04 · Purpose and format](F04.png)

Switching purpose updates the name suffix everywhere. Keep incompatible choices dormant and explain what will be omitted. Next opens [F05](F.md#f05-compression-and-zip-limits). Presets can be overridden for this run.

## F05. Compression and ZIP limits

Open Compression with ZIP selected. Expand Advanced.

![ArcForge Windows · F05 · Compression and ZIP limits](F05.png)

The slider snaps to supported levels. Methods and advanced options follow the format. Changing the format keeps common choices. Next opens [F06](F.md#f06-protect-file-contents).

## F06. Protect file contents

Select A password for the files in the Protection page and enter matching values.

![ArcForge Windows · F06 · Protect file contents](F06.png)

ZIP exposes member names. If names must be hidden, change to a supported format and review it first. Remembering a password is a separate opt-in. Next opens [F07](F.md#f07-split-zip-into-volumes).

## F07. Split ZIP into volumes

Choose Several parts, set 25 MiB and select native ZIP parts.

![ArcForge Windows · F07 · Split ZIP into volumes](F07.png)

The suffixes reflect the chosen format. Check every future part name before publishing. Switching to One file removes the split from the plan. Next opens [F08](F.md#f08-review-and-save).

## F08. Review and save

Review the destination and consequences in Save. Advanced choices are still editable.

![ArcForge Windows · F08 · Review and save](F08.png)

Enter creates the archive. Save as preset opens [F09](F.md#f09-name-the-reusable-preset) without starting work. Fewer options returns to [F10](F.md#f10-short-form-with-advanced-choices) with the draft intact. Source actions remain off unless chosen.

## F09. Name the reusable preset

Choose Save as preset from [F08](F.md#f08-review-and-save).

![ArcForge Windows · F09 · Name the reusable preset](F09.png)

Save preset stores settings and returns to the current draft. No password value or list of input files is stored. Cancel returns to [F08](F.md#f08-review-and-save) without creating a preset.

## F10. Short form with advanced choices

Return from Save with Fewer options. The name, destination, four files, split layout and masked password are preserved.

![ArcForge Windows · F10 · Short form with advanced choices](F10.png)

Create validates the full plan, including hidden settings. If a name is taken, open [F11](F.md#f11-a-name-is-already-in-use). More options restores the last active page without resetting the draft.

## F11. A name is already in use

The requested ZIP name already exists. ArcForge checks for a free name for the entire volume set.

![ArcForge Windows · F11 · A name is already in use](F11.png)

Use free name accepts the new stem for every part. Cancel returns to the draft with the name selected. Never replace another archive automatically.

## F12. Verify the new set

Use free name in [F11](F.md#f11-a-name-is-already-in-use). The creation window closes. The original document stays open while ArcForge writes and verifies the staged volumes.

![ArcForge Windows · F12 · Verify the new set](F12.png)

Stop before publication discards the temporary set. Once verified, publish the parts together and open the new archive. Opening can be cancelled separately.

## F13. Opening stopped after publication

Cancel only the opening of the archive after both parts have been published.

![ArcForge Windows · F13 · Opening stopped after publication](F13.png)

Show in Explorer reveals the completed set. Close returns to the original document. The Activity entry distinguishes successful creation from cancelled opening.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [E · Follow operations and recover output](E.md) · [G · Edit, save and recover](G.md) · [Icon credits](NOTICES.md)
