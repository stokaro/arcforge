# Windows application after #1209

[Windows 11 ARM64](../portable-62-arm64/README.md) · [Server 2025 x64](../portable-62-x64/README.md) · [Control applications](README.md) · [Original pre-merge measurements](../final-apps/geometry.md) · [Results and frame hashes](comparison.json)

[Current ZIPs](https://github.com/stokaro/arcforge/actions/runs/53157034820) are from [67db53cc](https://github.com/stokaro/arcforge/commit/67db53ccd70f1db9bd506770bfcb91be0f817d85). The comparison uses the [earlier application ZIPs](https://github.com/stokaro/arcforge/actions/runs/53139458259) with the same archive input. A [separate run after the diagnostic changes](https://github.com/stokaro/arcforge/actions/runs/53149536284) also matched inside the outer two pixels on all sides. These counts compare actual releases, separately from the design comparisons. Count each differing RGBA tuple in the whole PNG, then count the differences in the interior to locate them. No image was resampled or cropped.

| Desktop | Frame | All differences from 6d9ca27d | Inside the outer two pixels | All differences from the mockup |
| --- | --- | ---: | ---: | ---: |
| arm64 | [B01](../portable-62-arm64/B01.png) | 9,812 | 0 | 747,264 |
| arm64 | [B02](../portable-62-arm64/B02.png) | 5,199 | 0 | 424,089 |
| arm64 | [H01](../portable-62-arm64/H01.png) | 5,199 | 0 | 778,823 |
| arm64 | [C05](../portable-62-arm64/C05.png) | 5,199 | 0 | 532,755 |
| arm64 | [D03](../portable-62-arm64/D03.png) | 6,725 | 0 | 767,652 |
| x64 | [B01](../portable-62-x64/B01.png) | 0 | 0 | 747,263 |
| x64 | [B02](../portable-62-x64/B02.png) | 0 | 0 | 424,088 |
| x64 | [H01](../portable-62-x64/H01.png) | 0 | 0 | 778,822 |
| x64 | [C05](../portable-62-x64/C05.png) | 0 | 0 | 532,755 |
| x64 | [D03](../portable-62-x64/D03.png) | 0 | 0 | 767,651 |

The archive frame on Windows 11 differs only along the outer edges from the previous release captures. This finding concerns the merge of the VoiceOver label with the rounded Windows image. The B02 reference still differs from the capture at 424,089 points on ARM64. Its caption symbol centres are 15 physical pixels below those of the native controls at 150%.

The separate [first document and keyboard run](https://github.com/stokaro/arcforge/actions/runs/53157049807/attempts/1) completed all 19 document steps and 25 keyboard steps on each system. The application digests matched the comparison ZIPs. On ARM64 the first Narrator attempt returned an empty Speech recap after one conflict decision. The [original frame](first-partial.png) shows what the user could see at that point. The image is no evidence for what was heard.

The arrays in comparison.json are ordered by the application builds at 6d9ca27d, 3e544523 and 67db53cc for the PNG hashes. The difference arrays compare each of the last two to the first.
