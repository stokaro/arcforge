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

| Scene | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Settings at Extracting, with Ask chosen (170) | [PNG](aarch64-apple-darwin/01-setting.png) | [PNG](x86_64-pc-windows-msvc/01-setting.png) | [PNG](x86_64-unknown-linux-gnu/01-setting.png) |
| The question of the extraction (171) | [PNG](aarch64-apple-darwin/02-question.png) | [PNG](x86_64-pc-windows-msvc/02-question.png) | [PNG](x86_64-unknown-linux-gnu/02-question.png) |

![The question on macOS](aarch64-apple-darwin/02-question.png)

![The question on Windows](x86_64-pc-windows-msvc/02-question.png)

![The question on Linux](x86_64-unknown-linux-gnu/02-question.png)

## Source and capture

The [native capture suite](../../docs/native-captures.md) made all images on
the runners of CI, in the light appearance at 100%. macOS and Linux are from
the [run](https://github.com/stokaro/arcforge/actions/runs/51951801855) of
commit `961748662`, Windows is from the
[run](https://github.com/stokaro/arcforge/actions/runs/51969131380) of commit
`26497d818`. The dialog and the Settings page did not change between them.

The dialogs are the AppKit alert, the Win32 task dialog and the GTK dialog.
The default button is the default of the system. Windows and Linux cannot store
macOS metadata, so they do not offer Apply to Files.
