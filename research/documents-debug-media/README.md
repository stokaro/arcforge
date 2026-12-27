# PDF, PDB, SWF and FLV: research harness

Evidence for [docs/research/documents-debug-media.md](../../docs/research/documents-debug-media.md)
([#111](https://github.com/stokaro/arcforge/issues/111)). It is not part of
the ArcForge workspace and no product code uses it.

```sh
cargo +1.100.1 test --release
cargo +1.100.1 run --release -- read fixtures/attachments.pdf
cargo +1.100.1 run --release -- read --password open-me fixtures/attachments-only-encryption.pdf
cargo +1.100.1 run --release -- read --out EMPTY_FOLDER fixtures/sample-cws.swf
cargo +1.100.1 run --release -- compare fixtures/sample.pdb
cargo +1.100.1 run --release -- measure --cancel-after 10 FILE
cargo +1.100.1 run --release -- candidate:lopdf FILE
```

`read` prints one line for each output: what it is, the source object, the
name, length, SHA-256 and a note. The first field is:

- `Raw`: bytes as the container stores them;
- `Unpacked`: the stored object without its container's compression;
- `Generated`: a new file built from the object, such as a PNG;
- `Note`: a fact without bytes, such as a source path or an address.

`--out` writes numbered files, so a name from the input never becomes a path.
`compare` runs the candidate crates on the same file. `candidate:` takes
`hayro`, `lopdf`, `swf`, `ms-pdb` or `pdb2` and runs that crate alone.
Everything stops after 256 MiB of output or 10,000,000 steps. These are limits
of this harness, not a proposal for the product.

`embedded_pdb.py PROGRAM OUTPUT.pdb` copies a portable PDB out of a .NET program
without running it.

Building needs a C compiler, because ms-pdb brings the C zstd library.

| Source | Reads |
| --- | --- |
| `src/pdf.rs` | PDF through the copy of hayro-syntax in stokaro/uturis |
| `src/pdb.rs` | MSF 7.00, MSF 2.00, MSFZ 0, source paths and injected sources |
| `src/portable_pdb.rs` | portable PDB |
| `src/swf_view.rs` | SWF |
| `src/flv.rs` | FLV |

## Fixtures

All were made for this study and are MIT.

| File | How it was made |
| --- | --- |
| `attachments.pdf`, `attachments-only-encryption.pdf`, `sample-*.swf` | `generate.py`. The contents are written in the script. |
| `sample.pdb` | `pdb-src/build.sh` in a `debian:trixie` container with clang-19 and lld-19 19.1.7, from the sources in `pdb-src`. The EXE and objects were never run and are not kept. |
| `sample-msf2.pdb`, `sample.pdz`, `sample-span.pdz` | `generate.py` puts the streams of `sample.pdb` into the other containers. No Microsoft tool wrote them. |
| `h264-aac.flv`, `h263-mp3.flv` | ffmpeg 9.1 from its `testsrc2` and `sine` sources, commands below |

`generate.py` needs Python 3.14 or later:

```sh
python3 -I generate.py fixtures fixtures fixtures/sample.pdb
python3 -I generate.py hostile EMPTY_FOLDER     # 91 MB, not committed
```

```sh
ffmpeg -f lavfi -i testsrc2=size=64x48:rate=5:duration=1 \
  -f lavfi -i sine=frequency=440:sample_rate=22050:duration=1 \
  -c:v libx264 -preset veryslow -bf 2 -g 5 -pix_fmt yuv420p -c:a aac -b:a 24k -ac 1 \
  -map_metadata -1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact -f flv h264-aac.flv
ffmpeg -f lavfi -i testsrc2=size=64x48:rate=5:duration=1 \
  -f lavfi -i sine=frequency=440:sample_rate=22050:duration=1 \
  -c:v flv -q:v 12 -c:a libmp3lame -b:a 24k -ac 1 \
  -map_metadata -1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact -f flv h263-mp3.flv
```

## Files that were read but are not here

They are test files of public projects. Nothing in them was run. The URL is
`https://raw.githubusercontent.com/PROJECT/COMMIT/FOLDER/FILE`.

| Project, commit and folder | File | SHA-256 |
| --- | --- | --- |
| mozilla/pdf.js (Apache-2.0) `79cabe3657648676ceaeb76d3677fd1abff73e77` `test/pdfs` | `annotation-fileattachment.pdf` | `b2f3751cd63e2402d95673f763e52fb105e6ce8e0b41406ca6d9965f5c894d43` |
| | `attachment.pdf` | `9acec9f83f1557183c83a87111b85141e657849ac2aa92864ffd63cc91572379` |
| | `encrypted-attachment.pdf` | `0f44da5152adf8cafcd7b0057d840310d78e17d033ee5414da0881b6dcd130ab` |
| chromium/pdfium (BSD-3-Clause and Apache-2.0) `a84323421e94f484faca52dd9d027934eba42ab8` `testing/resources` | `annotation_fileattachment.pdf` | `d34f64d0f745d8c497d4fa1a1990f6c89b5a3c0f02f140665e08d8bbaa6863a5` |
| | `embedded_attachments.pdf` | `a1a8de01f6201abcc3a5050fd5047336c6182305eedc3f8c10b49712296a968b` |
| | `embedded_attachments_invalid_data.pdf` | `b1ad7308d80d2908220ac3953693a73eeed969ca6ddad43638a4a678774666ec` |
| | `embedded_attachments_invalid_types.pdf` | `58c9fe30c8da2f9366e022422e735ebb8cb093a4f3e79dd337fae423cd7bb4e0` |
| | `embedded_images.pdf` | `13e3286f1fa7af8e762eaf013ef3f7ab4822776062fcec9a12c3f34aeb8982c2` |
| dotnet/symreader-converter (MIT) `8ba28197d3bbe6d119497d41cfef0a310a490081` `src/PdbTestResources/Resources` | `Documents.pdb` | `af667c09d816c1f8968d5d8db70c04732c248d9947630c0a693940ca70e404f1` |
| | `Documents.pdbx` | `f4017f6a759b444e6021f22040300ffb414a26978f92a1f75c32be50c1822dc9` |
| | `EmbeddedSource.pdb` | `8afca576cf8c0e7f9301a699587605953ff0ec0d80becb09ac62b85cc82ec0f0` |
| | `EmbeddedSource.pdbx` | `882d1840fba6a98cbc5fd353238e7eb7f68ef2a734cede54108a5d43a8d935d9` |
| | `SourceLink.pdb` | `4991191232050a018f1463ce3079f53627dc0296b54b9faa91fc90fe0db73aaf` |
| | `SourceLink.pdbx` | `b8981f1ee7708c4fadda5aee9461d2534a86c9df8481650a9f851c24733c9b5b` |
| jbevain/cecil (MIT) `f07b281813008364b504e8455d7102fe50d9d4e4` `Test/Resources/assemblies` | `EmbeddedCompressedPdbTarget.exe` | `9dfaf2c9726078d6deef49c7b9f91c6c72c691403434983518007696dbf03ea6` |
| | `EmbeddedPdbChecksumLib.dll` | `6bed06288cab97ddf49aee290e3bb323122cad4e113208d2d454422ac5b91dbf` |
| | `EmbeddedPdbDeterministic.dll` | `ab02d24fd2c302902b907b03e42b2eb48bdd3b06849ed4b5e2d9faba921c1aae` |
| | `DocumentsTestTarget.pdb` | `ce9227ca52f85af20b4dd8773b73e471ac1e5e08879247f3a5c36f1e3a7b8573` |
| | `embedcs.pdb` | `dc45dffc7989dbc23643e995b88f99d613df45faef6469bb0e692f0dad3ec44b` |
| | `EmptyPdb.pdb` | `7ccc666ead51170b73458af8b1f2098598334135e1cbac7107903abde9c8b9bd` |
| | `libpdb.pdb` | `a015ce5282901153df202f769d5f025a4e32859dcafdcc4154f76f7ca03794d1` |
| | `PdbTarget.pdb` | `df29f00fc130140c566ebc046ab348b72169eec4ad342558de7761556638e260` |
| getsentry/symbolic (MIT) `db6b45110d72119a6464fc196d6d30787cc62fda` `symbolic-testutils/fixtures/windows`, the sample in `ppdb-sourcelink-sample` beside it | `crash_with_srcsrv.pdb` | `72041d6001ebcc238ed1c6f2c4d211a51176b8f45dfb4a993c3df94923bb179f` |
| | `portable.pdb` | `2beefbf57e66b063dadb8e035320c4f33de3f843bbc224a35ed0d69ac2e764b9` |
| | `ppdb-sourcelink-sample.pdb` | `8e7fed416689a4dc39fe4a1f23fa387255afa1f2ff05df153b551e15cb9f1b29` |
| | `Sentry.Samples.Console.Basic.pdb` | `1cbe1fa0803c4b1aea6e260741c9388cddfa43d36ad9bd5258998c55f4345931` |
| ruffle-rs/ruffle (MIT OR Apache-2.0) `ceb76a107eef27e11922efdc745edb903af91c09` `swf/tests/swfs` | `Avm2Dummy.swf` | `414fdecd9969d703b73448d968c6bc374daa7239db04dbf31ede41a6f0561f72` |
| | `DefineBinaryData.swf` | `f6ccea63147388b22061d3f9d2f3aefab93af094c66ab134b8bb6cf9ec32cbce` |
| | `DefineBits-JpegTables-MX.swf` | `eee1ab7a8ae340d7767f50e7edd667df328795e5f3b5c2ee4dbe8e1bd67333e0` |
| | `DefineBitsJpeg2-MX.swf` | `23513aa6fe61d6030c78205e286d44adb9728d36334920fa0135ce9295442a9e` |
| | `DefineBitsJpeg3.swf` | `0291e05e6b7e258c20e92bbd196c93bbd36edb24c5ee89f7d5ece0e8fdaae294` |
| | `DefineBitsLossless.swf` | `d045f6d6acfd1f43fff70a17d98861efe30df46720690ef7836c403c7e8932c4` |
| | `DefineBitsLossless2.swf` | `68d19b90d869d86efa02a94a32c420201a25befdf62631610e4862cfd104c436` |
| | `DefineFont4.swf` | `c3391e8cfdd16e80023271591f510b4bdf8c7de33a64ca2b18990e45cba2e51b` |
| | `DefineSound.swf` | `a383effc22c6a6c09a8c92904f3ef80fc02cd90e8e6e89383a4f9ba4c7a5106a` |
| | `DefineVideoStream.swf` | `6c585249bdda72f019f262af71a414e92714cbc28f6f9a9e6ea7c0a9f0f61c2d` |
| | `DoAction-CS6.swf` | `d2ae8f727248ba16008f8720d24a74849c9ce59189a1788f4002783d03b0b14c` |
| | `ImportAssets2-CS6.swf` | `c1e601fa15e88a7bf7177876a615ea3d1b63bfdf41c94ff0d4825791731b6925` |
| | `SoundStreamHead2.swf` | `56f3e2e24ed0a4e1500e25ba880dd99b86fbf8874017e79f92ad67ca0ac2fe0c` |
| | `SymbolClass.swf` | `98b38424062b3773e9698c776b31c2a592f7d2d6b94661c888bf1241703d36a4` |
| | `dummy-alpha.png` | `1f5a7d8bc344af8026c814ae7d58d0e849ffdddd9d18c7c9d7c7248c202eebe5` |
| | `dummy.flv` | `89c8ab9ec87b5c7e3f18dab5afc7ffb09222916b1eec2c2f56f74e88efd0adcb` |
| | `dummy.png` | `a33e8ca409fbccaa05cb9b3b77b3596cfce82a75dbf0cfe1777eef06813a40ec` |
| | `embed-data.txt` | `8b820bace08836ebb716812d6f481ce4fb4b7babd651bd3d0487c7658c5da29b` |
| | `lzma-length-too-large.swf` | `db24b0db5185594b0b9da3ed301d3640ae8efa963f7cdd1e3f52066481059b14` |
| | `lzma-malformed-length.swf` | `08bab711b6172583ff9303f080c96076d2f439679e98c400ff4828e8fbaf575c` |
| | `lzma.swf` | `cdfe37d0e4d082a8fff288c525088ef60f950ccb969d6cc2fb423cb5ba6395ef` |
| | `test-sound.wav` | `63a7eb9cdaabf1d54c750649d0ab069f7d4c4c8fb281f703a4f76bc0adf71349` |
| | `uncompressed.swf` | `c1ec22c3b1d265e24e7d03e1801c7076f6ed5d7d49791811eb058888a9912780` |
| | `zlib.swf` | `70a1c760649250ea3659bd2464780bf165797dbc97cafb7ca4705b21a4be149f` |
