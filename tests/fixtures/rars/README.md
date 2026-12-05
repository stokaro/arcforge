# rars fixtures used by ArcForge's tests

ArcForge's RAR tests read these archives. They are copied unchanged from the
rars test fixtures, `crates/rars/tests/fixtures`, at the commit of the
[`arcforge` branch of stokaro/rars](https://github.com/stokaro/rars/tree/arcforge)
that ArcForge's `Cargo.toml` pins (see
[docs/reference/rars.md](../../../docs/reference/rars.md)). The directory
layout is the same, so a path here names the same file there, where its
`LICENSES.md` and README files describe how each was made.

The encrypted archives use the password `password`, except
`rar15_40/encrypted/rar4_mixed_visible_names_password.rar`, whose password is
`known-pass`.

## Licenses

The files not listed below were made for rars from synthetic payloads and
are released under rars's Apache-2.0 license; the full text is in
[`COPYING`](COPYING).

These are third-party fixtures that rars copied unmodified from other
projects' test suites:

| File | Upstream | License |
| --- | --- | --- |
| `rar50/wild/hardlink.rar` | [libarchive](https://github.com/libarchive/libarchive) `libarchive/test/test_read_format_rar5_hardlink.rar.uu`, uudecoded | BSD-2-Clause |
| `rar50/wild/symlink.rar` | libarchive `libarchive/test/test_read_format_rar5_symlink.rar.uu`, uudecoded | BSD-2-Clause |
| `rar50/wild/libarchive_multiple_files_solid.rar` | libarchive `libarchive/test/test_read_format_rar5_multiple_files_solid.rar.uu`, uudecoded | BSD-2-Clause |
| `rar15_40/encrypted/per_file_rar4_libarchive_mixed.rar` | libarchive `libarchive/test/test_read_format_rar4_encrypted.rar.uu`, uudecoded | BSD-2-Clause |
| `rar15_40/rar202/comment_nopsw.rar` | [rarfile](https://github.com/markokr/rarfile) `test/files/rar202-comment-nopsw.rar` | ISC |
| `rar15_40/rar202/comment_psw.rar` | rarfile `test/files/rar202-comment-psw.rar` | ISC |
| `rar50/wild/rarfile_hlink.rar` | rarfile `test/files/rar5-hlink.rar` | ISC |

### libarchive (BSD-2-Clause)

```text
Copyright (c) 2003-2018 <author(s)>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer
   in this position and unchanged.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR(S) ``AS IS'' AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL THE AUTHOR(S) BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### rarfile (ISC)

```text
Copyright (c) 2005-2026 Marko Kreen <markokr@gmail.com>

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```
