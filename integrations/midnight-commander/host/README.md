# Midnight Commander compatibility source

The [compatibility patch](extfs-4.8.33.patch) builds a separate Midnight
Commander executable for ArcForge's read-only archive views. It applies to
the [upstream 4.8.33 release](https://ftp.osuosl.org/pub/midnightcommander/mc-4.8.33.tar.xz)
at commit [`e7e21869da5a2651ebccce5274e47fb3e607eba6`](https://github.com/MidnightCommander/mc/tree/e7e21869da5a2651ebccce5274e47fb3e607eba6).
The SHA-256 of that release archive is
`cae149d42f844e5185d8c81d7db3913a8fa214c65f852200a9d896b468af164c`.

| Upstream path | Change |
|---|---|
| `lib/util.h`, `lib/utilunix.c` | Make the pipe child's wait status available while preserving the original pipe-close interface. |
| `src/vfs/extfs/extfs.c` | Propagate helper failures for listing, copyout, and mutation callbacks, preserve the original panel on refused edits, and revalidate the ArcForge view before serving cached member bytes. |

The upstream code retains its Free Software Foundation copyright notices.
The patch is supplied under GPL-3.0-or-later with the complete upstream
[license text](COPYING). The build uses the upstream sources and installed
system development libraries. ArcForge runs the resulting program as a
separate process.

Use the [build and qualification procedure](../../../docs/reference/midnight-commander-f2.md#build-a-compatible-host)
before installing the optional descriptor association. The compatibility
requirements are recorded in [ArcForge #28](https://github.com/stokaro/arcforge/issues/28),
[#293](https://github.com/stokaro/arcforge/issues/293), and
[#295](https://github.com/stokaro/arcforge/issues/295).
