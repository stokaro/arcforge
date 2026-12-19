# Linux x86_64 machine

| Item | Value |
| --- | --- |
| Model | Apple MacBook Air, 2020 (MacBookAir9,1), running Linux |
| CPU | Intel Core i7-1060NG7, 4 cores, 8 threads, 1.2 GHz base, 3.8 GHz maximum |
| Memory | 16 GB (15,279 MiB visible to Linux) |
| Disk | Internal NVMe SSD, APPLE SSD AP1024N, 1 TB; root file system ext4 |
| OS | Ubuntu 26.04.1 LTS, kernel 7.3.8-1-t2-resolute |
| Rust | 1.100.1 through rustup |
| Power | On AC power, battery at 98 % and not charging |
| CPU settings | Governor `powersave`, energy preference `balance_performance`, power profile `balanced` |

The machine runs k3s with Prometheus, Grafana, Alertmanager, Vector and
VictoriaLogs at all times. With only those running, the one-minute load
average is 1 to 2. Every measuring command held the machine's shared
benchmark lock, so no other measurement ran at the same time, and the
one-minute load average stayed at 2.1 or lower during the runs.

A systemd timer writes host metrics for the node exporter every five
minutes, at 2 min 40 s, 7 min 40 s, 12 min 40 s and so on past each hour.
Each job takes about 16 s and 3.4 to 4.3 s of CPU time. One of them
overlapped the third run of the first attempt; none overlapped the
baseline runs or the disk-use extraction.

Cooling is weak. The package temperature was 66 to 68 °C at the start of
each `bench-package` run of the baseline and reached 100 °C during each run,
and the CPU throttled. In the three runs of the baseline the package
throttle counter rose by 1,757, 1,849 and 1,735, against about 100 in each
idle minute between them. The mean CPU clock over a run was 2.4 to 2.6 GHz.

`bench-package` unpacks the package into the temporary folder and works
there. `TMPDIR` pointed to a folder on the ext4 root file system, the same
file system as `/tmp` on this machine.
