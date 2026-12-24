"""Write bundles for the tests of the core that make_fixtures.py does not write.

    python3 make_unity.py FIXTURES OUT

FIXTURES is the folder with the bundles of make_fixtures.py. UnityPy 1.25.4
writes the UnityFS bundles here. The rest it only reads. It has no Zstandard, so
it gets that from zstandard 0.26.0, which is the library of Zstandard itself.
"""
import struct
import sys
from pathlib import Path

import UnityPy
import zstandard
from UnityPy.helpers import CompressionHelper

ZSTD = 5
CompressionHelper.COMPRESSION_MAP[ZSTD] = zstandard.ZstdCompressor(level=19).compress
# Small blocks, so that the files are in more than one.
CompressionHelper.COMPRESSION_CHUNK_SIZE_MAP[ZSTD] = 2048
UnityPy.config.FALLBACK_UNITY_VERSION = "6000.0.0f1"

fixtures, out = map(Path, sys.argv[1:])


def bundle(name, version, engine, packer, aligned):
    """The stored bundle of make_fixtures.py, written again by UnityPy."""
    env = UnityPy.load(str(fixtures / "unityfs-stored.bundle"))
    (file,) = env.files.values()
    file.version, file.version_engine = version, engine
    file._uses_block_alignment = aligned
    (out / name).write_bytes(file.save(packer=packer))


# The list is at the end and the data is aligned: 0x40 and 0x80 and 0x200.
bundle("unityfs-v8.bundle", 8, "2022.3.10f1", (0x2C3, 3), True)
bundle("unityfs-v7.bundle", 7, "2020.3.48f1", (0x43, 1), True)
# Some games have version 6 with the alignment of version 7.
bundle("unityfs-v6-aligned.bundle", 6, "2019.4.20f1", (0x43, 2), True)

# Version 8 without the version of Unity, as in the archive that Unity packed
# with Zstandard. Here the list has this method too.
bundle("unityfs-zstd.bundle", 8, "0.0.0", (0x245, ZSTD), True)

# Two levels: a game could start after 100 bytes. The header gets 8 bytes more.
old = (fixtures / "old.unity3d").read_bytes()
at = old.index(b"4.7.2f1\0") + 8
total, start, first, levels, packed, size, whole = struct.unpack_from(">7I", old, at)
head = struct.pack(">9I", total + 8, start + 8, 1, 2, 100, 100, packed, size, whole + 8)
(out / "old-levels.unity3d").write_bytes(old[:at] + head + old[at + 28 :])

# The data of a build for the web has files as they are.
files = [
    ("data.unity3d", (out / "unityfs-v8.bundle").read_bytes()),
    ("RuntimeInitializeOnLoads.json", b'{"root":[]}'),
    ("Il2CppData/Metadata/global-metadata.dat", bytes(range(256))),
]
place = 20 + sum(12 + len(name) for name, _ in files)
table, data = struct.pack("<I", place), b""
for name, body in files:
    table += struct.pack("<3I", place + len(data), len(body), len(name)) + name.encode()
    data += body
(out / "web.data").write_bytes(b"UnityWebData1.0\0" + table + data)
