# Nested save across five desktop captures

[Run 52704679199](https://github.com/stokaro/arcforge/actions/runs/52704679199) built 4ead84f on the PR merge 3613d6a. I checked the native capture manifests and compared each child and parent with the hashes they report. Each edited child was byte-identical to its new entry in its parent. The two levels each had four entries. For all five desktops the decoded names and payloads matched recursively. I also compared all 13 unique paths and payloads of workspace-demo-edited.zip. Each desktop produced the same file set and contents. The saved ZIP bytes differ across platforms. The table shows SHA-256 prefixes for the nested save. [Full SHA-256 values by path and platform](observations.json)

| System and original frames | Scenes verified | Child ZIP | Parent ZIP |
| --- | ---: | --- | --- |
| [mac](../contrast-mac/README.md) | 170 | cf1ea1d12f01 | 5a6d13d03242 |
| [linux-arm64](../contrast-linux-arm64/README.md) | 177 | cf1ea1d12f01 | bb0398334e23 |
| [linux-x64](../contrast-linux-x64/README.md) | 177 | cf1ea1d12f01 | a6064389e936 |
| [windows-arm64](../contrast-windows-arm64/README.md) | 175 | 9ce3cfe030a0 | a2ce3d80ef1f |
| [windows-x64](../contrast-windows-x64/README.md) | 175 | 9ce3cfe030a0 | 48d929377fce |
