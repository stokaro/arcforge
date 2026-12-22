import ctypes, struct, sys
libc = ctypes.CDLL(None, use_errno=True)
FMT = ["PERSISTENTOBJECTIDS","SYMBOLICLINKS","HARDLINKS","JOURNAL","JOURNAL_ACTIVE","NO_ROOT_TIMES","SPARSE_FILES","ZERO_RUNS","CASE_SENSITIVE","CASE_PRESERVING","FAST_STATFS","2TB_FILESIZE","OPENDENYMODES","HIDDEN_FILES","PATH_FROM_ID","NO_VOLUME_SIZES","DECMPFS","64BIT_OBJECT_IDS","DIR_HARDLINKS","DOCUMENT_ID","WRITE_GENERATION","NO_IMMUTABLE_FILES","NO_PERMISSIONS","SHARED_SPACE","VOL_GROUPS","SEALED"]
INT = ["SEARCHFS","ATTRLIST","NFSEXPORT","READDIRATTR","EXCHANGEDATA","COPYFILE","ALLOCATE","VOL_RENAME","ADVLOCK","FLOCK","EXTENDED_SECURITY","USERACCESS","MANLOCK","NAMEDSTREAMS","EXTENDED_ATTR","CLONE","SNAPSHOT","RENAME_SWAP","RENAME_EXCL","RENAME_OPENFAIL","RENAME_SECLUDE"]
class A(ctypes.Structure):
    _fields_ = [("n", ctypes.c_uint16), ("r", ctypes.c_uint16), ("common", ctypes.c_uint32), ("vol", ctypes.c_uint32), ("dir", ctypes.c_uint32), ("file", ctypes.c_uint32), ("fork", ctypes.c_uint32)]
for path in sys.argv[1:]:
    a = A(5, 0, 0, 0x80000000 | 0x00020000, 0, 0, 0)
    buf = ctypes.create_string_buffer(64)
    if libc.getattrlist(path.encode(), ctypes.byref(a), buf, 64, 0):
        print(path, "errno", ctypes.get_errno()); continue
    v = struct.unpack_from("<I8I", buf.raw)
    cap, valid = v[1:5], v[5:9]
    print(path)
    print("  fmt", " ".join(n for i, n in enumerate(FMT) if cap[0] >> i & 1))
    print("  int", " ".join(n for i, n in enumerate(INT) if cap[1] >> i & 1))
