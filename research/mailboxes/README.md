# Mailbox research prototype

Read-only prototype and fixtures for
[docs/research/mailboxes.md](../../docs/research/mailboxes.md) (#110): Outlook
PST and OST, and The Bat! TBB. It is its own Cargo workspace and nothing here
is built into ArcForge. It opens files read-only and writes only the output
file it is given.

## Run

```sh
cargo +1.100.1 test
cargo +1.100.1 run --release -- list fixtures/unicode-cyclic.pst
```

| Command | Result |
| --- | --- |
| `info FILE` | layout, encoding, counts, number of reads and bytes read |
| `list FILE` | entry ID, path, size and SHA-256 of every part |
| `extract FILE ID OUT` | one entry, by the ID `list` prints |
| `eml FILE NID OUT` | a message rebuilt as EML; prints what was lost |
| `check FILE` | reads every block and checks its CRC, ID and signature |
| `cancel FILE MS` | hashes everything, cancels after MS milliseconds, prints the delay |
| `tbb FILE` | the messages of a TBB base |
| `tbi INDEX BASE` | compares a TBI index with its base |
| `candidate outlook-pst FILE` | the same walk with a candidate crate; also `outlook-pst-ost` |

`list` prints warnings for damaged or missing parts and goes on.

## Fixtures

`generate.py` (Python 3, standard library only) wrote every file in
`fixtures`. The content is synthetic: invented text, counted bytes and
`example.com` addresses. The files have the license of this repository (MIT).
No Microsoft or Ritlabs software was used to make them.

```sh
python3 generate.py fixtures                    # the committed files
python3 generate.py all OUT                     # 4 layouts x 3 encodings
python3 generate.py large OUT.pst 100000 1000000
python3 generate.py tests ../../tests/fixtures/outlook  # what ArcForge's tests read
python3 generate.py thebat ../../tests/fixtures/thebat  # the same for The Bat!; thebat.pl writes its manifest
```

| File | Layout |
| --- | --- |
| `ansi-permute.pst` | PST, ANSI (version 15), permute encoding |
| `unicode-cyclic.pst` | PST, Unicode (version 23), cyclic encoding, password `password` |
| `unicode-none.ost` | OST, Unicode (version 23), no encoding |
| `4k-none.ost` | OST, 4 KiB pages (version 36), some blocks zlib-compressed |
| `messages.tbb` | The Bat! base: a read, a deleted, a multipart and an empty message |
| `outlook.tsv`, `tbb.tsv` | path, size and SHA-256 of each part, from the generator |

The stores are for readers only. They have no allocation maps, and the header
says so. Outlook was not tried on them and may want to repair them.

`tables.txt` holds the substitution tables of [MS-PST] 5.1.

## Independent readers

libpff, libpst and the Perl module ran as separate programs in a container;
no code was taken from them.

```sh
docker run --rm -v "$PWD:/w:ro" debian:trixie bash -c '
  apt-get update -qq && apt-get install -y -qq pff-tools python3-pypff pst-utils >/dev/null
  python3 -I /w/independent.py /w/fixtures/*.pst /w/fixtures/*.ost
  pffexport -f all -m items -t /tmp/out /w/fixtures/unicode-cyclic.pst
  find /tmp/out.export -type f -exec sha256sum {} +'
```

`parse_eml.py` reads the output of `eml` with Python's `email` package. With
`--record` it lists what that package finds in the files of `afc export
message`, for `tests/fixtures/outlook/eml.txt`. ArcForge's tests compare the
hashes of the files with that list. The signed messages in `export.pst` have a
real signature:

```sh
# Without hostile.pst, whose damaged messages have no files.
python3 -I parse_eml.py --record afc ../../tests/fixtures/outlook/[!h]*.?st > ../../tests/fixtures/outlook/eml.txt
afc export message ../../tests/fixtures/outlook/export.pst --directory OUT
openssl cms -verify -noverify -in "OUT/Inbox/Secured/0001 Signed.eml"
```

Two scripts hold ArcForge's own reader to libpff. They need the same container:

```sh
python3 record.py ../../tests/fixtures/outlook   # writes manifest.txt there
pffexport -q -f all -m items -t OUT STORE
afc extract -o FILES STORE
python3 -I libpff.py OUT.export "Top of Outlook data file" FILES
```

`record.py` writes the paths, sizes and hashes that the tests expect from what
`pffexport` extracted. `libpff.py` compares a store that is not in the
repository, such as the samples in the research page. It lists what differs and
what only one of the two readers has.
