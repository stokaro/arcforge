# Ask about macOS metadata

The setting **macOS metadata in archives** has the choice **Ask**. An
extraction then asks what to do with the `._` files that a Mac added to the
archive (#1108). See [Ask](../../docs/apple-double.md#ask).

## Reproduce the scenes

1. Open Settings > Extracting and choose **Ask** for macOS metadata in
   archives.
2. Compress a folder with Finder, or use the
   [ZIP that `ditto` made](../../docs/apple-double.md#fixtures). Open the ZIP,
   choose **Extract All…**, a folder and **Extract**. The question comes when
   the `._` files are read, before anything is written.

The scenes use `Notes from Finder.zip`, which the harness makes of that
`ditto` ZIP. It has five `._` files with macOS metadata, and a sixth that
describes nothing and is not counted.

| Scene | Image | What it shows |
| --- | --- | --- |
| 170 | `01-setting.png` | The Settings window at Extracting, with Ask chosen |
| 171 | `02-question.png` | The question of the extraction, with the default of the system as the default button |

## Source and capture

The images are pending. CI records both scenes with the label
`ci-screenshots`, as the [capture procedure](../../docs/native-captures.md)
describes, and no system counts as checked before its images are here.

The dialogs are the AppKit alert, the Win32 task dialog and the GTK dialog.
Windows and Linux cannot store macOS metadata, so they do not offer Apply to
Files.
