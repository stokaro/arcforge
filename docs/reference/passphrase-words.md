# Passphrase suggestions

New Archive's password prompt for a RAR archive has a Suggest button
([#49](https://github.com/stokaro/arcforge/issues/49)). It fills both
fields with a passphrase that `arcforge_core::archive::passphrase` makes.

## Policy

A suggestion is six words drawn uniformly and independently from the EFF
large word list, joined by hyphens, for example `cradle-unworthy-sizably-
outer-pebble-spouse` (an illustration, not a suggestion ArcForge made).
The four words of the list that contain a hyphen are left out, so a
suggestion splits back into its words in exactly one way. That leaves
7,772 words, about 12.92 bits each and 77.5 bits for six.

Each word index comes from the operating system's random source through
`getrandom`, as a 32-bit value. Values in the incomplete last run of the
2^32 values are drawn again, so every word is equally likely. A failed
random source makes no suggestion: the button reports it and the fields stay
as they were.

A suggestion is a secret like a typed password. It has no `Display`,
`Serialize` or `Clone`, its `Debug` output is redacted, and its buffer is
zeroed when dropped. It is never logged, saved in settings or a preset,
passed on a command line, or added to job history. The Linux GTK helper,
which draws the dialog in its own process, gets the suggestions ArcForge
made on standard input, each ended by a NUL byte, reads them without Rust's
standard input buffer and zeroes them when the dialog ends.

## Why this list

The EFF large list was made for passphrases: its 7,776 words are common,
distinct, and chosen to be easy to type and spell. Six words are about as
strong as a random 12-character password from the 95 printable ASCII
characters (79 bits) and easier to type into another program's prompt,
which matters for an archive that someone else may open with RAR or 7-Zip.

## Source and check

| Item | Value |
| --- | --- |
| File | `crates/core/src/archive/passphrase/eff_large_wordlist.txt` |
| Source | <https://www.eff.org/files/2016/07/18/eff_large_wordlist.txt> |
| Published | 2016-07-19, with Joseph Bonneau's article [EFF's New Wordlists for Random Passphrases](https://www.eff.org/deeplinks/2016/07/new-wordlists-random-passphrases) |
| Lines | 7,776, each five dice digits, a tab and a word |
| SHA-256 | `addd35536511597a02fa0a9ff1e5284677b8883b83e986e43f15a3db996b903e` |
| License | EFF's Creative Commons Attribution license; see [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md#eff-large-word-list) |

`.gitattributes` keeps the file byte for byte, tabs included. The test
`the_list_is_the_eff_large_list_without_hyphenated_words` checks the line
count, the words left out, the first and last word and that no word repeats.
