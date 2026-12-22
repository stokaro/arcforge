# Report for Apple: Finder and large folders on FSKit volumes

**Status: sent on December 22, 2026** through Feedback Assistant, area "Finder",
type "Application Slow/Unresponsive", without a sysdiagnose. Add the feedback
number here once it is known.
[#907](https://github.com/stokaro/arcforge/issues/907) holds the measurements.
[Another kind of volume](../decisions/finder-archive-volume.md#which-volume)
avoids the problem outside the App Store.

## Title

Finder takes minutes to show a folder of 100,000 files on any FSKit volume,
including Apple's exFAT

## Text

Finder needs time that grows with the square of the number of files when it
shows a folder on an FSKit volume. The same folder on APFS appears within
seconds.

Steps, with no third-party software:

1. Create an exFAT disk image and attach it:
   `hdiutil create -size 5g -fs ExFAT -type SPARSE -volname CONTROL control`
   and `hdiutil attach control.sparseimage`. `mount` lists it with `fskit`.
2. Create 100,000 small files in one folder on it.
3. Open that folder in Finder in list view.

Expected: the rows appear within seconds, as they do for the same files on
APFS (1.7 s on macOS 26.6.2, 6.8 s on macOS 27.3).

Actual: the window still shows "Loading…" after 15 minutes. A folder of
10,000 files takes 4.8 s (macOS 26.6.2) and 8.1 s (macOS 27.3). A read-only
FSKit module of our own, which answers from memory, takes 4 s for 10,000
files, 16 to 23 s for 30,000 and 172 to 180 s for 100,000.

The module is idle meanwhile. `coreservicesd` and Finder use the processor.
A sample of `coreservicesd` shows one serial queue in

    _XFileIDTree_GetByRelativePathWithResult_rpc
      FileIDTree_GetFileIDFromPathInternal
        FSNodeEntry_GetByRelativePath
          FSNodeEntry_FindChildByName

`FSNodeEntry_FindChildByName` walks the children that are already known, so
each file costs more than the one before it. Finder waits for the lock of
that tree in `FSNodeStorageGetAndLockCurrentUniverse`.

CarbonCore seems to use this tree because the volume does not report
`VOL_CAP_FMT_PATH_FROM_ID`. `FSVolume.SupportedCapabilities` has no property
for it, so a module cannot offer the faster path. Turning persistent
object IDs off, ignoring case or turning on the other features it lists
changed nothing.

Two smaller costs add to it:

- Finder lists a folder at least three times on every file system. For an FSKit
  volume, `getattrlistbulk` returns about 66 entries per call to Finder,
  while the kernel asks the module for 303 and drops the rest. The module
  packs 890,000 entries for a folder of 100,000.
- Closing the window does not stop the work. Finder still listed the folder
  more than five minutes after we closed it, and `diskutil unmount` failed as
  busy meanwhile. Only a forced unmount ended it.

Requests:

- Look children up by name in constant time in the file ID tree, or avoid
  the tree for FSKit volumes.
- Let a module report that it can resolve a path from an item ID.
- Stop the listing when the window closes.
