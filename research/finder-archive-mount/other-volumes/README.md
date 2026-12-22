# Other volumes for an archive in Finder

Raw scripts behind [#950](https://github.com/stokaro/arcforge/issues/950). They
ran only in disposable macOS virtual machines. They create accounts, turn on
file sharing with guest access and drive Finder, so never run them on a Mac
that you use. `finder_compare.py` and `wait-text` come from `../fskit-probe`.

| Script | Question |
| --- | --- |
| `1-nfs-smb.sh` | NFS and SMB on the loopback address, capabilities, Finder times |
| `2-images-smb.sh` | HFS+ and APFS images, HFS+ over HTTP with `hdiutil`, SMB again |
| `3-hdiutil-http.sh` | What `hdiutil` reads, private mount point, slow answers |
| `4-diskutil-http.sh` | The same with `diskutil image attach`, Finder times, who sees the address, eject |
| `5-slow-smb.sh` | Slow answers over SMB. An earlier version also tried `100`, `102`, `103`, early headers, header lines and chunk extensions as signs of life over HTTP |
| `7-peers-errors-sandbox.sh` | Which process connects, a second account, error answers, the App Sandbox |
| `8-versions.sh` | macOS 12 to 27, and a sandboxed application that asks DiskImageMounter |
| `9-macos13.sh` | The options of macOS 13 |

`slow_server3.py` is the last version of the server. The sandboxed programs in
`sandbox` are signed ad hoc with `codesign -f -s - --entitlements e.plist`.
