# macOS 26 ARM64 shared desktop checks

[Native job](https://github.com/stokaro/arcforge/actions/runs/52685371893/job/163049329901) · [original artifact](https://github.com/stokaro/arcforge/actions/runs/52685371893/artifacts/18213872632) · [metadata, scaling and archive hashes](observations.json)

The job built aarch64-apple-darwin at 4ebc9adb9135f0693552be96a825c6438cc35be6 from the merge of PR head 82f3870. The debug executable used the native-capture feature and retained its hash. I checked the available client image and metadata hashes for 170 entries in the capture manifest, together with the separate native frame hashes where supplied. The following PNG files are unchanged copies. The observations indicate which frames include window chrome.

The workspace fixture is workspace-demo.zip. The nested edit produced Field Notes edited.zip and Project files edited.zip. These captures exercise the shared application on macOS 26 ARM64.

![159 filtered workspace native window](159-filtered-workspace-native-window.png)

![02 image preview native window](02-image-preview-native-window.png)

![05 staged delete native window](05-staged-delete-native-window.png)

![36 extract conflicts native window](36-extract-conflicts-native-window.png)

![130 nested child staged native window](130-nested-child-staged-native-window.png)

![131 nested parent saved native window](131-nested-parent-saved-native-window.png)

## Nested archive comparison

An independent ZIP reader verified all four entries of the saved outer ZIP. The saved child matched its replacement in the parent and the other three entries were unchanged. The source and saved child matched the macOS run byte for byte. Differences from the macOS parent were confined to the modification time of the replaced member in local and central ZIP headers, including extended timestamp fields. No archive bytes were rewritten for this comparison.

## Windows and Unix archive metadata

An independent Python ZIP read verified the stored CRC32 of every decoded member in both the original and saved archives. The replacement child matched the saved child byte for byte. All three other outer entries stayed unchanged on this host.

Compared with macOS, the Windows output has identical names and decoded contents. The saved four-entry child differs only in the four ZIP creator-system bytes (0 on Windows, 3 on Unix). The input already differs in that field. In the outer archives the corresponding CRC32 values of the two embedded ZIPs differ. In the saved outer ZIP the modification time of the replaced member also varies with the time of the run. The observations list the offsets of all differences from macOS by field and every decoded file digest. No bytes were normalized.
