# Linux ARM64 X11 shared desktop checks

[Native job](https://github.com/stokaro/arcforge/actions/runs/52704679199/job/163112768779) · [original artifact](https://github.com/stokaro/arcforge/actions/runs/52704679199/artifacts/18225580644) · [metadata, scaling and archive hashes](observations.json)

The job built aarch64-unknown-linux-gnu at 3613d6a930760816b51a7aeee807e97d817f7536 from the merge of PR head 4ead84f. The debug executable used the native-capture feature and retained its hash. I checked the available client image and metadata hashes for 177 entries in the capture manifest, together with the separate native frame hashes where supplied. The following PNG files are unchanged copies. The observations indicate which frames include window chrome.

The workspace fixture is workspace-demo.zip. The nested edit produced Field Notes edited.zip and Project files edited.zip. These captures exercise the shared application on Linux ARM64 X11.

![159 filtered workspace native window](159-filtered-workspace-native-window.png)

![02 image preview](02-image-preview.png)

![05 staged delete](05-staged-delete.png)

![36 extract conflicts](36-extract-conflicts.png)

![130 nested child staged](130-nested-child-staged.png)

![131 nested parent saved](131-nested-parent-saved.png)
