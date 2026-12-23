# Decision: disc images with tracks

Status: decided in [#106](https://github.com/stokaro/arcforge/issues/106),
17 December 2026. Contract: [disc images with
tracks](../disk-images.md#disc-images-with-tracks-106). Variants that are
not read stay pending in [#6](https://github.com/stokaro/arcforge/issues/6).

A CUE sheet, a Nero NRG image, an Alcohol MDS descriptor and its files and an
UltraISO ISZ image all store a disc as tracks of sectors. A track may hold
2048-byte data sectors, raw 2352-byte sectors with headers and error
correction, Mode 2 Form 2 sectors of 2324 user bytes, or audio, and some
images add 96 subchannel bytes after each sector. File systems on the disc
count sectors from the start of the disc, not from the start of a file.
This record says how ArcForge maps the stored bytes to the files it shows.

## Decisions

1. **One file per track.** A data track is a file of its 2048-byte user
   sectors, named `Track NN.iso`, which opens as its ISO 9660 or UDF file
   system. A track of Mode 2 Form 2 sectors (Video CD, CD-i) is a file of
   its 2324-byte sectors, `Track NN.dat`. An audio track is a WAV file, or
   an AIFF file when its samples are big-endian, as a CUE sheet's MOTOROLA
   file stores them; the header is generated, the samples are the stored
   bytes. A sheet's WAVE and AIFF files hold the same samples after a header
   ([#977](https://github.com/stokaro/arcforge/issues/977)). Headers, error
   correction and subchannel bytes are not part of any file. An ISZ image holds one track, `Image.iso`. The alternative,
   one image of the whole disc, cannot hold audio and data sectors of
   different sizes in one sector space, and a user who opens a game or
   music disc expects its tracks.
2. **The stored layout, not the extension, decides.** A raw track's first
   sector sets its form; every sector read is then checked for its sync
   pattern, its address and mode, the two copies of a Mode 2 subheader and
   its EDC. A Form 2 sector may leave its EDC zero, as ECMA-130 allows. A
   Form 2 sector inside a Form 1 track fails the read with an Unsupported
   error instead of returning wrong bytes.
3. **Read the directory from the selected track and files from the disc.**
   ISO 9660 extents use absolute disc addresses. A later session can
   refer to an earlier file without storing it again. A Video CD can
   point to an MPEG stream on a separate Mode 2 Form 2 track. ArcForge
   keeps a range for each data track and reads it on demand. Only XA
   records marked Form 2 can address the 2324-byte payloads. Audio,
   pregaps and omitted tracks leave gaps. An incomplete file is skipped
   with a warning. A broken directory or an incomplete multi-extent file
   stops the listing. Opening an individual track as bytes still returns
   that track alone. UDF keeps its track-relative reader.
4. **Where the disc starts.** NRG and MDS images record each track's
   sector. A CUE sheet records offsets in its files, so ArcForge counts the
   disc from the first track's index 1, which the Red Book places at
   sector 0, and adds each PREGAP, POSTGAP and stored pregap. libmirage, the
   reader the fixtures are checked against, counts from the first stored
   frame instead: for a sheet whose first index 1 is at 00:01:00 of its
   file, libmirage puts track 1 at sector 75 and ArcForge at sector 0. A
   file system on such a disc counts from the Red Book position, so
   ArcForge keeps it. The generated fixtures start with index 1 at 00:00:00,
   where both agree.
5. **Sidecars are resolved, not trusted.** A CUE sheet and an MDS
   descriptor name the files that hold the sectors. ArcForge resolves each
   name beside the selected file under the open's sidecar policy (no
   folders, links or device names) and reads them as one source with it,
   so a change to any of them ends the document. An ISZ image can use a segment
   table to locate its neighboring parts. The index checks their headers
   before mapping the payload spans so a decoder sees only chunk data.
   A single ISZ file and an NRG image need no neighbors.
6. **No sound is left out.** The pregap between two audio tracks belongs to
   the end of the earlier one. A CD player changes tracks at index 1, and
   cuetools and shntool split a file there. Until #977 ArcForge left the
   pregap out of every file, so a concert lost the applause between two
   songs. When each track is a file of its own, the pregap can be in either
   file, so a track can take its samples from two of them. A pregap after a
   data track stays out, because a player does not play it, and so does the
   lead-in of a later session. Sound before the first track becomes
   `Track 00`. Only two seconds of silence or less is left out there: every CD
   has it, and Nero images store it.
7. **A sheet's text stays bytes.** Older programs write a sheet in the
   encoding of the Windows they ran on, and nothing in it says which. Only
   the name of a file has to be right, so ArcForge tries 16 encodings and
   takes the reading that one file beside the sheet has.
8. **No ISO writing.** BetterZip's homepage lists ISO among the formats
   BetterZip creates ("BetterZip creates archives in ZIP, DMG, TAR, TGZ,
   TBZ, TXZ, TZ, Zstandard, Brotli, 7-Zip, XAR, ISO", [macitbetter.com](https://macitbetter.com/)),
   while its [supported formats page](https://macitbetter.com/library/betterzip/docs/supported-formats/)
   names ISO only among the formats it can "open and extract" (both read
   17 December 2026). #1 asked to resolve that as a reference question.
   Since the direction update of 29 November 2026, BetterZip is a source of
   ideas, not a requirement, so the disagreement creates no obligation.
   ArcForge offers no ISO, CUE, NRG, MDS or ISZ creation. A writer, with
   bootable images and the choice of file systems, needs its own decision
   and issue.

## Variants that stay pending

Each is refused with a message that names it, and stays pending in #6:

- MDS version 2 descriptors (DAEMON Tools MDX), which are encrypted.
- Encrypted ISZ images.
- CUE sheets that name MP3 files, and files of FLAC or other compressed
  sound. Their tracks cannot be cut out without decoding, and a new file
  would not hold the stored bytes. Sound files with another sample rate or
  sample size are refused too, because the times in a sheet count CD frames.
- Files of a disc that lie outside the opened track (decision 3).

## Evidence

[check_sound.py](../../research/optical-fixtures/check_sound.py) compares the
tracks of WAVE and AIFF files with cuetools 1.4.1 and shntool 3.0.10, which
return the same samples for each track, and with libMirage, which starts every
track at the same sample and disc sector. Python's wave module and FFmpeg
write the files.

Run `python3 -B research/optical-fixtures/check_sets.py -v DiscSets` from the
repository root with the dependencies of `wrappers.py`. On Debian 13,
libMirage 3.2.10-1 read exactly 176,400 bytes of known PCM from 75 CD+G
frames with nonzero subchannels. This corrects the earlier observation
about 2,352-byte spacing. The Rust test checks both the PCM and each
96-byte trailer against the same patterns. The frame layout applies
only to explicit `CDG` tracks in CUE sheets.

The same check reads a 256-sector DVD split after sector 92 and a CD
with two 75-sector audio tracks in separate files. libMirage recovered
all 524,288 bytes of the DVD and both distinct tracks starting at disc
sectors 0 and 75. ArcForge uses the MDS footer order, checks identities
before joining the files, and rejects an incomplete split sector.

The [ISZ format description](https://www.ezbsystems.com/isz/iszspec.txt)
defines the segment table, continuation headers and chunk boundaries.
For split ISZ use [libMirage at 3b3bb8c](https://github.com/cdemu/cdemu/tree/3b3bb8ca01f48233cc04902a0fafe60308f3961e/libmirage)
with GObject introspection, the ISZ filter and ISO reader enabled.
The Debian 13 build of 3.2.10 rejects the second segment as a starting
file. With the newer library and its typelib on the search path, run
`python3 -B research/optical-fixtures/check_sets.py -v SegmentedImages`.
It recovered the same 401,408 bytes with all three naming conventions.
For both zlib and bzip2 it recovered the original 921,600 bytes with
a cut between chunks and a cut 71 bytes before the end of a chunk.
These tools run only during independent verification.

[wrappers.py](../../research/optical-fixtures/wrappers.py) writes every
fixture around the ISO 9660 images of the [optical
fixtures](../disk-images.md#reproduce-the-optical-checks), with sectors
encoded as ECMA-130 describes. ArcForge's reader shares no code with it.
libmirage 3.2.10 reads each image back: its track bytes and disc sectors
must match, and its own sector check passes on every raw sector. bchunk,
nrg2iso, mdf2iso and libcdio's cd-read convert the simplest images, and
isoinfo reads the second session's file system at its disc sector.

[The disc view check](../../research/optical-fixtures/check_disc_view.py)
compares four files from the second session with `isoinfo -T`, including
files from the first session. It also builds a Video CD with FFmpeg and
VCDImager. It compares all the bytes of the MPEG file with the sectors
reported by `vcd-info`, then checks the unpadded stream against `vcdxrip`
and the original clip.
