# macOS 26 ARM64 shared desktop checks

[Native job](https://github.com/stokaro/arcforge/actions/runs/52661288921/job/162970154397) · [original artifact](https://github.com/stokaro/arcforge/actions/runs/52661288921/artifacts/18204526254) · [metadata, scaling and archive hashes](observations.json)

The job built aarch64-apple-darwin at 90f62442369e64cbeffb13988e20b72bb3f6ac96 from the merge of PR head 04bcda0. The debug executable used the native-capture feature and retained its hash. I checked the available client image and metadata hashes for 170 entries in the capture manifest, together with the separate native frame hashes where supplied. The following PNG files are unchanged copies. The observations indicate which frames include window chrome.

The workspace fixture is workspace-demo.zip. The nested edit produced Field Notes edited.zip and Project files edited.zip. These captures exercise the shared application on macOS 26 ARM64 and leave Windows-specific interactions to the Windows runs.

![159 filtered workspace native window](159-filtered-workspace-native-window.png)

![02 image preview native window](02-image-preview-native-window.png)

![05 staged delete native window](05-staged-delete-native-window.png)

![36 extract conflicts native window](36-extract-conflicts-native-window.png)

![130 nested child staged native window](130-nested-child-staged-native-window.png)

![131 nested parent saved native window](131-nested-parent-saved-native-window.png)

## Nested archive comparison

An independent ZIP reader verified all four entries of the saved outer ZIP. The saved child matched its replacement in the parent and the other three entries were unchanged. The source and saved child matched the macOS run byte for byte. Differences from the macOS parent were confined to the modification time of the replaced member in local and central ZIP headers, including extended timestamp fields. No archive bytes were rewritten for this comparison.
