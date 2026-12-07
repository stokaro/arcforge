"""Generate and verify the fixture for a native UTF-8 conversion."""

import sys
from pathlib import Path
from struct import unpack_from
from struct import pack
from zipfile import ZipFile, ZipInfo
from zlib import crc32
ENTRY = 'Café.txt'
OTHER = 'Outside-élan.txt'

def create_fixture(path):
    stamp = (2026, 1, 15, 10, 30, 0)
    entry = ZipInfo('Legacy.txt', stamp)
    path_extra = pack('<BI', 1, crc32(b'Legacy.txt')) + ENTRY.encode()
    entry.extra = pack('<HH', 28789, len(path_extra)) + path_extra
    with ZipFile(path, 'x') as archive:
        archive.writestr(entry, b'legacy filename fixture\n')
        archive.writestr(ZipInfo(OTHER, stamp), b'already UTF-8\n')

def local_record(path, entry):
    data = path.read_bytes()[entry.header_offset:]
    flags = unpack_from("<H", data, 6)[0]
    name_size, extra_size = unpack_from("<HH", data, 26)
    payload = 30 + name_size + extra_size
    return (flags, data[30:30 + name_size], data[30 + name_size:payload],
            data[payload:payload + entry.compress_size])


def verify_copy(original, destination):
    with ZipFile(original) as before, ZipFile(destination) as after:
        assert after.testzip() is None
        assert after.namelist() == [ENTRY, OTHER]
        old = before.infolist()[0]
        converted = after.getinfo(ENTRY)
        assert not old.flag_bits & 0x800 and converted.flag_bits & 0x800
        flags, name, extra, payload = local_record(destination, converted)
        assert flags & 0x800 and name == ENTRY.encode() and not extra and not converted.extra
        old_flags, old_name, old_extra, old_payload = local_record(original, old)
        assert not old_flags & 0x800 and old_name == b"Legacy.txt" and old_extra
        assert payload == old_payload
        assert after.read(ENTRY) == before.read(old)
        untouched_before, untouched_after = before.getinfo(OTHER), after.getinfo(OTHER)
        assert local_record(original, untouched_before) == local_record(destination, untouched_after)
        assert (untouched_before.flag_bits, untouched_before.extra, untouched_before.comment) == (
            untouched_after.flag_bits, untouched_after.extra, untouched_after.comment)
        assert after.comment == before.comment
    print("Verified the converted local and central UTF-8 records and both original payloads.")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        create_fixture(Path(sys.argv[1]))
    else:
        verify_copy(Path(sys.argv[1]), Path(sys.argv[2]))
