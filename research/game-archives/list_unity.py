"""Print the size, the SHA-256 and the name of each file in a Unity bundle, as
UnityPy 1.25.4 unpacks them.

    python3 list_unity.py BUNDLE [FOLDER]

UnityPy reads the objects in a file and writes them again, so this takes the
bytes before it does that. With FOLDER, the files are written there. UnityPy has
no Zstandard, so it gets that from zstandard 0.26.0, which is the library of
Zstandard itself.
"""
import hashlib
import sys
from pathlib import Path

import UnityPy
import zstandard
from UnityPy.files.BundleFile import BundleFile
from UnityPy.files.WebFile import WebFile
from UnityPy.helpers import CompressionHelper

CompressionHelper.DECOMPRESSION_MAP[5] = lambda data, size: zstandard.ZstdDecompressor().decompress(
    data, max_output_size=size
)
# For a bundle that does not have the version of Unity.
UnityPy.config.FALLBACK_UNITY_VERSION = "6000.0.0f1"


def show(self, reader, files):
    for number, file in enumerate(files):
        reader.Position = file.offset
        data = bytes(reader.read_bytes(file.size))
        print(len(data), hashlib.sha256(data).hexdigest(), file.path)
        if len(sys.argv) > 2:
            (Path(sys.argv[2]) / str(number)).write_bytes(data)
    self.files = {}


BundleFile.read_files = WebFile.read_files = show
UnityPy.load(sys.argv[1])
