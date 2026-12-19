# Archive as a folder: FUSE probe (#881)

A read-only FUSE file system over `arcforge-core`, written for the study in
`research/linux-archive-folder/README.md` on the `p2/batch-5-linux` branch,
which also has the measurements and screenshots.
It lives only on this probe branch. Nothing here is part of a release, and the
workspace boundary checker does not know the crate.

```sh
cargo build --locked --release -p arcforge-mount-probe
arcforge-mount-probe ARCHIVE MOUNTPOINT        # stays in the foreground
fusermount3 -u MOUNTPOINT                      # or SIGINT, SIGTERM, SIGHUP
ARCFORGE_PROBE_TRACE=1 arcforge-mount-probe …  # log who lists and opens what
```

It needs Linux, `/dev/fuse` and the setuid `fusermount3` of the fuse3
package. The `fuser` crate (0.21.0, MIT) mounts through that helper without
linking libfuse.

## What it does

- Opens the archive once with `open_archive` and the user-started limits, and
  builds a tree of inodes from the listing. The mount appears when the tree is
  ready.
- Shows resolved names as they are, other names with undecodable bytes spelled
  `\xNN`. A path with a `.` or `..` component, or a component over 255 bytes,
  is left out. Empty components (a leading `/`) are dropped. A taken name gets
  ` (2)`, ` (3)` and so on.
- Shows a symbolic link only when the kernel, resolving it through the other
  links of the tree, stays inside the mount. `..` at the root and absolute
  targets leave the link out. Hard links and stored copies read their source.
  Special files are left out.
- Opens a stored ZIP member as a direct range of the archive. Any other member
  is decoded and checked by the core into a private file in its session folder
  (`/tmp/arcforge-UID/session-*/work-N/preview`), shared by every handle on the
  member. The last 8 closed copies stay; the rest are removed, and all are
  removed at unmount.
- Mounts `ro,nosuid,nodev,noexec,noatime`, type `fuse.arcforge`, with the
  kernel's permission checks. Writes get `EROFS`, an encrypted member `EACCES`,
  a changed archive `ESTALE`.
- Answers a FUSE interrupt (the reader was killed or canceled) by canceling the
  decode of that open.

## Limits

RAR members are refused (`ENOTSUP`): the core's checked private copy does not
take the RAR provider yet. Each private copy starts a stream over the whole
archive, so opening one member of a ZIP with 100,000 entries takes about
0.5 s before any decoding. There is no password prompt, no watch on the archive
file, no incremental decode (a program that reads 4 KiB of a large compressed
member waits for all of it), no cache of a solid block, and the listing holds
the whole core snapshot (about 164 MiB for 100,000 entries).
