# arcforge-quantum

A decoder of Quantum, compression method 2 of Microsoft cabinets. It has no
dependencies and no unsafe code, and it is MIT-licensed like the ArcForge
core. ArcForge's CAB reader (`crates/core/src/archive/cab`) uses it for
Quantum folders in standalone cabinets, cabinet sets and Windows Installer
packages.

The crate decodes frames only. The caller parses the cabinet, checks block
checksums, joins a block split between two cabinets and applies its own
limits. It gives `Decoder::decode_frame` each block's data and declared
size, in folder order, and starts a new decoder (or calls `reset`) for each
folder. The decoder holds the window (2^10 to 2^21 bytes, at most 2 MiB)
and a few kilobytes of models, and allocates nothing else. A frame that refers
before the folder start or past its own end, ends before the bits it needs,
or declares more than 32 KiB returns an `Error`. The error stops the folder
until a reset. No input makes the decoder panic.

## Where the format comes from

The decoder was written for ArcForge from two public descriptions:

- Matthew T. Russotto, [Quantum Compression](http://www.russotto.net/quantumcomp.html):
  the adaptive models, the arithmetic coder, the seven selectors and the
  position and length slots.
- Microsoft, [[MS-CAB]: Cabinet File Format](https://download.microsoft.com/download/4/D/A/4DA14F27-B4EF-4170-A6E6-5B1EF85B1BAA/%5BMS-CAB%5D.pdf):
  the folder's method field, which gives the window, and the data blocks.

No other decoder's source was read: not libmspack, 7-Zip or the ports
derived from them (LGPL), and not exav. The description leaves some details
open. These were settled by black-box tests: the test encoder wrote
cabinets that differ in one detail, and the result shows which form
cabextract 1.11 and 7-Zip 25.01 accept.

- Bits are read from each byte's high bit down. The coder starts with
  `low = 0`, `high = 0xffff` and the first 16 bits as its code. A match's
  extra bits are read directly from the stream.
- A reorder halves each frequency rounding up, then sorts with an exchange
  sort: each place is swapped with every later, more frequent entry. Both
  tools reject rounding down and a selection sort.
- Each data block holds one frame, 32 KiB of output, or less at the end of
  a folder. The coder starts again with each block. The window and the
  models carry over through the folder, and no match crosses a frame. A
  frame holds every bit the decoder reads, including its 16-bit
  lookahead, plus two bits, padded to a whole byte. 7-Zip rejects frames
  padded any other way.

## Evidence

- `src/`: unit tests of the slot tables, the model updates, halving and
  reordering.
- `tests/roundtrip.rs`: frames from the test encoder in
  `tests/support/encoder.rs`, in every window size, and the refusals.
  Agreement with an encoder written alongside the decoder proves nothing
  by itself. It only exercises paths that the reference corpus below
  checks against other decoders.
- `tests/damaged.rs`: flipped bits, cut frames, wrong sizes and noise.
- [`tests/fixtures/cab-quantum-corpus.txt`](../../tests/fixtures/cab-quantum-corpus.txt):
  eight cabinets from `examples/quantum_cabinets.rs`, with the files that
  cabextract, 7-Zip and Windows `expand.exe` extract from them. The core's
  CAB tests read them. [docs/cab.md](../../docs/cab.md#quantum-decoder)
  lists what they cover and how to regenerate them.
- `fuzz/`: a cargo-fuzz target that decodes a folder of arbitrary frames
  in any window and checks the output size and that nothing decodes after
  an error. Run it from this folder with a nightly toolchain:

      cargo +nightly fuzz run decode_frames
