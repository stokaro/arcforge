"""Print the size, the SHA-256 and the name of each file in a Unity bundle, as
UnityPy 1.25.4 unpacks them.

    python3 list_unity.py BUNDLE [FOLDER]

UnityPy reads the objects in a file and writes them again, so this takes the
bytes before it does that. With FOLDER, the files are written there.
"""
import hashlib
import sys
from pathlib import Path

import UnityPy
from UnityPy.files.BundleFile import BundleFile
from UnityPy.files.WebFile import WebFile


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
