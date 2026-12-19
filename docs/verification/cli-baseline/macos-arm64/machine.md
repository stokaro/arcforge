# macOS arm64 machine

| Item | Value |
| --- | --- |
| Model | Apple MacBook Pro (Mac17,8) |
| CPU | Apple M5 Pro, 18 cores: 6 super and 12 performance |
| Memory | 48 GB |
| Disk | Internal SSD, APPLE SSD AP1024Z, 1 TB; APFS Data volume, 87 % used, about 117 GiB free |
| OS | macOS 27.2.1 (26B131), Darwin 27.2.0 |
| Rust | 1.100.1 through rustup, installed in a private folder for the measurement and removed afterward |
| Power | On AC power, battery at 80 % and not charging; no thermal or performance warning recorded by `pmset -g therm` |

The machine is shared and also runs test virtual machines. The
measurements ran only while no Tart virtual machine was running. Other
programs ran during every run: `fseventsd` used about one full core the
whole time, a Go language server used 7 to 132 % of a core, and OrbStack
17 to 52 %. During the baseline runs the one-minute load average was 1.7 to
3.5 on 18 cores.

Spotlight indexing is on for the Data volume. For the baseline and for the
disk-use check, the temporary folder of `bench-package` and the disk-use
folder had names ending in `.noindex`, which Spotlight skips. The first
attempt used a temporary folder that Spotlight could index; see the README.
