#!/usr/bin/env python3
"""Copy the portable PDB out of a .NET program without running it.

    python3 -I embedded_pdb.py PROGRAM OUTPUT.pdb

Reads the PE debug directory and unpacks its entry of type 17.
"""

import hashlib
import struct
import sys
import zlib
from pathlib import Path

data = Path(sys.argv[1]).read_bytes()
pe = struct.unpack_from("<I", data, 60)[0]
if data[pe : pe + 4] != b"PE\0\0":
    sys.exit("not a PE file")
sections, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
directories = pe + 24 + (96 if struct.unpack_from("<H", data, pe + 24)[0] == 0x10B else 112)
address, size = struct.unpack_from("<II", data, directories + 6 * 8)
table = None
for index in range(sections):
    _, start, length, offset = struct.unpack_from("<IIII", data, pe + 24 + optional + 40 * index + 8)
    if start <= address < start + length:
        table = address - start + offset
if table is None:
    sys.exit("no debug directory")
for index in range(size // 28):
    kind, length, _, offset = struct.unpack_from("<IIII", data, table + 28 * index + 12)
    if kind != 17:
        continue
    if data[offset : offset + 4] != b"MPDB":
        sys.exit("bad signature")
    want = struct.unpack_from("<I", data, offset + 4)[0]
    unpack = zlib.decompressobj(-15)
    pdb = unpack.decompress(data[offset + 8 : offset + length], want + 1)
    if len(pdb) != want or not unpack.eof:
        sys.exit("bad length")
    Path(sys.argv[2]).write_bytes(pdb)
    print(want, hashlib.sha256(pdb).hexdigest())
    break
else:
    sys.exit("no embedded portable PDB")
