"""Compare spelling lookups in an APFS temporary folder and a stored ZIP.

Run on macOS with TMPDIR pointing to an APFS volume and pass a built copy
of libarcforge. No volume is mounted. See crates/ffi/include/arcforge.h.
"""

from contextlib import ExitStack
from ctypes import CDLL, POINTER, byref, c_char_p, c_uint32, c_uint64, c_void_p
import os
from pathlib import Path
import sys
import tempfile
from unicodedata import normalize
from zipfile import ZipFile


WORDS = (
    "München", "Ålesund", "Ελλάδα", "ばなな", "서울", "A\u030a\u0323",
    "A\u030a\u0301", "Йошкар-Ола", "ảnh", "étude",
)
MAC_OS = ROOT = 1


def check_names(tmp, library):
    def bind(name, result, *args):
        f = getattr(library, "arcforge_" + name)
        f.restype, f.argtypes = result, args
        return f

    ptr, out = c_void_p, POINTER(c_void_p)
    new_job = bind("job_new", ptr)
    open_file = bind("archive_open", c_uint32, ptr, c_char_p, c_char_p, out)
    folder = bind("archive_folder", c_uint32, ptr, ptr, c_uint32, out)
    lookup = bind("folder_lookup", c_uint64, ptr, c_uint64, c_char_p)
    by_entry = bind("folder_for_entry", c_uint64, ptr, c_uint64)

    archive = tmp / "names.zip"
    cases = []
    with ZipFile(archive, "x") as z:
        for word in WORDS:
            n, d = (normalize(form, word) for form in ("NFC", "NFD"))
            if n == d:
                raise ValueError(f"Single spelling for {word}")
            for stored, query in ((n, d), (d, n)):
                name = str(len(cases))
                path = Path(name, stored, stored + ".txt")
                other = Path(name, query, query + ".txt")
                z.writestr(path.as_posix(), name)
                (tmp / path.parent).mkdir(parents=True)
                (tmp / path).write_text(name, encoding="utf-8")
                if not (tmp / path).samefile(tmp / other):
                    raise ValueError(f"Different disk files for {other}")
                cases.append(other)

    with ExitStack() as cleanup:
        job = new_job()
        if not job:
            raise RuntimeError("Cannot create job")
        cleanup.callback(bind("job_free", None, ptr), job)
        opened, tree = ptr(), ptr()
        if open_file(job, os.fsencode(archive), None, byref(opened)) or not opened:
            raise RuntimeError("Cannot open archive")
        cleanup.callback(bind("archive_free", None, ptr), opened)
        if folder(job, opened, MAC_OS, byref(tree)) or not tree:
            raise RuntimeError("Cannot create folder index")
        cleanup.callback(bind("folder_free", None, ptr), tree)
        for i, path in enumerate(cases):
            item = ROOT
            for part in path.parts:
                item = lookup(tree, item, part.encode())
                if not item:
                    raise ValueError(f"Missing component of {path}")
            if item != by_entry(tree, i):
                raise ValueError(f"Wrong entry for {path}")
        first = lookup(tree, ROOT, b"0")
        if lookup(tree, first, "münchen".encode()):
            raise ValueError("The case-sensitive archive folded a name")
    print(f"{len(cases)} paths agree in both directions")
    print("Host folds case:", (tmp / "0/münchen").exists())
    print("Archive folds case: False")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        check_names(Path(work), CDLL(str(Path(sys.argv[1]).resolve(strict=True))))
