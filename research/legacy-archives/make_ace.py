#!/usr/bin/env python3
"""Write ACE archives with every kind of block, solid, in volumes and with a
password.

    make_ace.py ACEFILE_DIRECTORY OUTPUT_DIRECTORY

ACEFILE_DIRECTORY has acefile.py at revision
11ed076ae19e8228148731cfbc05f019a395b3b9 (BSD-2-Clause). Its predictors for
sound and pictures, its order of codes and its Blowfish are used here the other
way around. The archives were read back with acefile and with ACE 2.0 itself;
tests/fixtures/ace/manifest.txt has the results.
"""
import copy
import heapq
import math
import random
import struct
import sys
import zlib
from collections import Counter
from pathlib import Path

sys.path.insert(0, sys.argv[1])
import acefile  # noqa: E402

TYPE_CODE = 283
MATCHES, DELTA, PROGRAM, SOUND, PICTURE = 0, 1, 2, 3, 7
PASSWORD = b"secret"


def crc32(data):
    return zlib.crc32(data) ^ 0xFFFFFFFF


class Bits:
    """The highest bit comes first, in words with their lowest byte first."""

    def __init__(self):
        self.text = []

    def put(self, value, count):
        if count:
            assert 0 <= value < 1 << count
            self.text.append(format(value, f"0{count}b"))

    def golomb_rice(self, value, low):
        self.put(value & (1 << low) - 1, low)
        self.text.append("1" * (value >> low) + "0")

    def bytes(self):
        text = "".join(self.text)
        text += "0" * (-len(text) % 32)
        words = (int(text[at:at + 32], 2) for at in range(0, len(text), 32))
        return b"".join(struct.pack("<L", word) for word in words)


def code_widths(counts, size, longest):
    """The widths of Huffman codes, none longer than `longest`."""
    counts = [counts.get(symbol, 0) for symbol in range(size)]
    if sum(count > 0 for count in counts) < 2:
        return [int(count > 0) for count in counts]
    while True:
        heap = [(count, symbol, (symbol,)) for symbol, count in enumerate(counts) if count]
        heapq.heapify(heap)
        widths = [0] * size
        while len(heap) > 1:
            first, second = heapq.heappop(heap), heapq.heappop(heap)
            for symbol in first[2] + second[2]:
                widths[symbol] += 1
            heapq.heappush(heap, (first[0] + second[0], first[1], first[2] + second[2]))
        if max(widths) <= longest:
            return widths
        counts = [(count + 1) // 2 for count in counts]


class Code:
    def __init__(self, counts, size, longest):
        self.widths = code_widths(counts, size, longest)
        self.longest = longest
        tree = acefile.Huffman._make_tree(list(self.widths), longest)
        self.shown = tree.widths
        self.codes = {}
        for at, symbol in enumerate(tree.codes):
            self.codes.setdefault(symbol, at)

    def put(self, bits, symbol):
        width = self.shown[symbol]
        bits.put(self.codes[symbol] >> self.longest - width, width)

    def write(self, bits):
        """The table of widths: differences, with runs of equal widths."""
        used = [width for width in self.widths if width]
        low = min(used, default=1) - 1
        widths = [width and width - low for width in self.widths]
        top = max(widths) + 1
        symbols = []
        before = 0
        for width in widths:
            symbols.append((width - before) % top)
            before = width
        runs = []
        at = 0
        while at < len(symbols):
            end = at
            while end < len(symbols) and symbols[end] == 0 and end - at < 19:
                end += 1
            if end - at >= 4:
                runs.append((top, end - at - 4))
                at = end
            else:
                runs.append((symbols[at], None))
                at += 1
        code = Code(Counter(symbol for symbol, _ in runs), top + 1, 7)
        bits.put(len(widths) - 1, 9)
        bits.put(low, 4)
        bits.put(top, 4)
        for width in code.shown:
            bits.put(width, 3)
        for symbol, more in runs:
            code.put(bits, symbol)
            if more is not None:
                bits.put(more, 4)


def write_symbols(bits, symbols, sizes, longest):
    """Blocks of (tree, symbol, bits before the length, length, ...). A block
    ends where the kind of the data changes, as those of ACE do."""
    for first in range(0, len(symbols), 32767):
        block = symbols[first:first + 32767]
        counts = [Counter() for _ in sizes]
        for tree, symbol, _, length in block:
            counts[tree][symbol] += 1
            if length is not None:
                counts[1][length] += 1
        codes = [Code(count, size, longest) for count, size in zip(counts, sizes)]
        for code in codes:
            code.write(bits)
        bits.put(len(block), 15)
        for tree, symbol, extra, length in block:
            codes[tree].put(bits, symbol)
            for value, count in extra:
                bits.put(value, count)
            if length is not None:
                codes[1].put(bits, length)


class Matcher:
    """Finds what repeats. `data` has the files before in a solid archive."""

    def __init__(self, data):
        self.data = bytearray(data)
        self.places = {}
        self.old = [0] * 4
        for at in range(len(data) - 2):
            self.places.setdefault(bytes(data[at:at + 3]), []).append(at)

    def add(self, count):
        end = len(self.data)
        for at in range(max(0, end - count - 2), end - 2):
            self.places.setdefault(bytes(self.data[at:at + 3]), []).append(at)

    def symbols(self, plain):
        """`plain` is what comes out, and what later matches repeat."""
        start = len(self.data)
        self.data += plain
        data, at, result = self.data, start, []
        while at < len(data):
            best = (0, 0)
            for place in self.places.get(bytes(data[at:at + 3]), [])[-20:]:
                length = 0
                while length < 258 and at + length < len(data) and data[place + length] == data[at + length]:
                    length += 1
                best = max(best, (length, place - at))
            length, distance = best[0], -best[1] - 1
            least = 2 if distance <= 255 else 3 if distance <= 8191 else 4
            if length < max(3, least):
                result.append((0, data[at], [], None))
                length = 1
            elif distance in self.old:
                which = 3 - max(i for i, old in enumerate(self.old) if old == distance)
                self.old.append(self.old.pop(3 - which))
                least = 3 if which > 1 else 2
                length = min(length, 254 + least)
                result.append((0, 256 + which, [], length - least))
            else:
                width = distance.bit_length()
                extra = [(distance - (1 << width - 1), width - 1)] if width > 1 else []
                self.old = self.old[1:] + [distance]
                length = min(length, 254 + least)
                result.append((0, 260 + width, extra, length - least))
            for near in range(at, min(at + length, len(data) - 2)):
                self.places.setdefault(bytes(data[near:near + 3]), []).append(near)
            at += length
        return result


def mode_bits(kind, *values):
    return [(kind, 8), *values]


def calls(plain, start, wide):
    """What ACE does to the calls of a program before it packs them."""
    data = bytearray(plain)
    at = 0
    while at + 4 < len(data):
        if data[at] not in (0xE8, 0xE9):
            at += 1
            continue
        size = 4 if wide and data[at] == 0xE8 else 2
        target = int.from_bytes(data[at + 1:at + 1 + size], "little") + start + at
        data[at + 1:at + 1 + size] = (target % (1 << 8 * size)).to_bytes(size, "little")
        at += 1 + size
    return bytes(data)


def differences(plain, distance, last):
    planes = b"".join(plain[plane::distance] for plane in range(distance))
    packed = bytearray()
    for byte in planes:
        packed.append(byte - last & 255)
        last = byte
    return bytes(packed), last


class Chosen:
    """Stands in for the reader of symbols, and gives the one chosen."""

    def read_symbol(self, _, model):
        self.model = model
        return self.symbol


def sound_symbols(plain, kind):
    trees = Chosen()
    count = acefile.Sound.NUMCHANNELS[kind]
    channels = [acefile.Sound.Channel(trees, index) for index in range(count)]
    order = acefile.Sound.USECHANNELS[kind]
    result = []
    running = [0] * count
    for at, byte in enumerate(plain):
        index = order[at % 4]
        channel = channels[index]
        guess = channel.rar_predict()
        value = byte - guess & 255
        value = (255 - value) * 2 + 1 if value > 127 else value * 2
        if running[index]:
            assert value == 0
            channel.get(None)
            running[index] -= 1
        else:
            zeros = 0
            if channel._Channel__get_state == 0 and value == 0:
                # How many samples of this channel are as it expects.
                ahead = copy.deepcopy(channel)
                for near in range(at, len(plain)):
                    if order[near % 4] != index:
                        continue
                    if zeros == 32 or ahead.rar_predict() != plain[near]:
                        break
                    ahead.rar_adjust(acefile.c_schar(plain[near]))
                    zeros += 1
            state = channel._Channel__get_state
            trees.symbol = zeros - 1 if zeros else value if state else 32 + value
            assert channel.get(None) + guess & 255 == byte
            result.append((trees.model, trees.symbol, [], None))
            running[index] = max(0, zeros - 1)
        channel.rar_adjust(acefile.c_schar(byte))
    return result, 3 * count, trees, channels, order


class Error:
    """Stands in for the reader of bits, and gives the error chosen."""

    def __init__(self, bits):
        self.bits = bits

    def read_golomb_rice(self, low, signed):
        assert signed
        value = self.error
        self.bits.golomb_rice(-2 * value - 1 if value < 0 else 2 * value, low)
        return value


def write_picture(bits, plain, width, planes):
    """`plain` has whole rows."""
    bits.golomb_rice(width, 12)
    bits.golomb_rice(planes, 2)
    models = [acefile.Pic.ErrModel(), acefile.Pic.ErrModel()]
    above = [0] * (width + planes)
    error = Error(bits)
    for first in range(0, len(plain), width):
        bits.put(1, 1)
        wanted = plain[first:first + width]
        row = [0] * (width + planes)
        for plane in range(planes):
            kind = plane and (first // width + plane) % 3
            if plane:
                bits.put(kind, 2)
            decoder = acefile.Pic.PixelDecoder._producers[kind]()
            decoder.update_pixel_d(above[plane], above[plane - 1])
            for at in range(plane, width, planes):
                decoder.shift_pixels()
                decoder.update_pixel_d(above[at + planes], above[at + planes - 1])
                context = models[plane > 0].contexts[decoder.get_context()]
                beside = [0, row[at - 1], row[at - 1] * 11 >> 4][kind]
                pixel = wanted[at] - beside + (128 if kind else 0) & 255
                guess = decoder._predict(context.predictor_number)
                error.error = acefile.c_schar(pixel - guess & 255)
                decoder.update_pixel_x(error, context)
                row[at] = decoder.produce(row[at - 1])
        assert bytes(row[:width]) == wanted
        above = row


def pack(blocks, before=b""):
    """`blocks` are (kind, bytes, ...). Give what they mean and the packed
    data."""
    bits = Bits()
    matcher = Matcher(before)
    plain = b""
    symbols = []
    last = 0

    def mode(sizes, longest, tree, *values):
        """End a block with a change to the next kind."""
        symbols.append((tree, 288 if longest == 10 else TYPE_CODE, values, None))
        write_symbols(bits, symbols, sizes, longest)
        symbols.clear()

    main = ([284, 255], 11, 0)
    state = main
    for index, (kind, data, *more) in enumerate(blocks):
        if kind == DELTA:
            packed, last = differences(data, more[0], last)
            assert len(data) % more[0] == 0
            mode(*state, (DELTA, 8), (more[0], 8), (len(data), 17))
            symbols += matcher.symbols(packed)
            state = main
        elif kind == PROGRAM:
            mode(*state, (PROGRAM, 8), (int(more[0]), 8))
            symbols += matcher.symbols(calls(data, len(plain), more[0]))
            state = main
        elif SOUND <= kind < PICTURE:
            mode(*state, (kind, 8))
            found, trees, chosen, channels, order = sound_symbols(data, kind - SOUND)
            symbols += found
            # The type code comes from the tree of the channel that is next.
            channel = channels[order[len(data) % 4]]
            chosen.symbol = 32
            if index + 1 < len(blocks):
                channel.get(None)
            state = ([289] * trees, 10, getattr(chosen, "model", 0))
            matcher.data += data
            matcher.add(len(data))
        elif kind == PICTURE:
            mode(*state, (PICTURE, 8))
            write_picture(bits, data, *more)
            if index + 1 < len(blocks):
                bits.put(0, 1)
                bits.put(blocks[index + 1][0], 8)
                assert blocks[index + 1][0] == MATCHES
            matcher.data += data
            matcher.add(len(data))
            state = None
        else:
            if index and state is not None:
                mode(*state, (MATCHES, 8))
            symbols += matcher.symbols(data)
            state = main
        plain += data
    if symbols:
        write_symbols(bits, symbols, *state[:2])
    return plain, bits.bytes()


def header(body):
    return struct.pack("<HH", crc32(body) & 0xFFFF, len(body)) + body


# 3 February 2001, 04:05:06, as the other fixtures have it.
TIME = ((2001 - 1980) << 9 | 2 << 5 | 3) << 16 | 4 << 11 | 5 << 5 | 3


def packed_comment(text):
    """A comment has one tree and no blocks."""
    symbols = list(text)
    code = Code(Counter(symbols), 284, 11)
    bits = Bits()
    bits.put(len(text), 15)
    code.write(bits)
    for symbol in symbols:
        code.put(bits, symbol)
    packed = bits.bytes()
    return struct.pack("<H", len(packed)) + packed


def main_header(flags=0, volume=0, comment=b"", version=20):
    body = struct.pack("<BH", 0, flags | 0x100 | (2 if comment else 0)) + b"**ACE**"
    body += struct.pack("<BBBBL", version, version, 0, volume, TIME) + bytes(8) + b"\0"
    return header(body + (packed_comment(comment) if comment else b""))


def member(name, plain, method, packed, flags=0, attributes=0x20, comment=b"", crc=None):
    crc = crc32(plain) if crc is None else crc
    body = struct.pack("<BHLL", 1, flags | 1 | (2 if comment else 0), len(packed), len(plain))
    body += struct.pack("<LLLBBHH", TIME, attributes, crc, method, 3, 12, 0x4554)
    body += struct.pack("<H", len(name)) + name
    return header(body + (packed_comment(comment) if comment else b"")) + packed


def encrypt(data):
    data += bytes(-len(data) % 8)
    engine = acefile.AceBlowfish(PASSWORD)
    out = []
    before = (0, 0)
    for left, right in struct.iter_unpack("<LL", data):
        before = engine._bf_encrypt_block(left ^ before[0], right ^ before[1])
        out.append(struct.pack("<LL", *before))
    return b"".join(out)


def words(seed, count):
    pick = random.Random(seed)
    known = ["".join(pick.choice("abcdefghijklmnopqrstuvwxyz") for _ in range(pick.randrange(2, 9)))
             for _ in range(120)]
    text = ""
    while len(text) < count:
        text += pick.choice(known) + pick.choice([" ", " ", " ", ", ", ".\r\n"])
    return text[:count].encode()


def program(seed, count):
    pick = random.Random(seed)
    out = bytearray()
    while len(out) < count:
        out += pick.choice([b"\x55\x8b\xec", b"\x83\xc4", b"\x90", b"\x8b\x46\x04", bytes([pick.randrange(256)])])
        if pick.random() < 0.3:
            target = pick.choice([64, 900, 1500]) - len(out) - 5
            if pick.random() < 0.7:
                out += b"\xe8" + struct.pack("<l", target)
            else:
                out += b"\xe9" + struct.pack("<h", target)
    return bytes(out[:count])


def table(count):
    return b"".join(struct.pack("<HHL", 7 * at & 0xFFFF, 1000 - at & 0xFFFF, 3 * at * at) for at in range(count))


def wave(count, step, size, seed):
    pick = random.Random(seed)
    out = b""
    for at in range(count):
        level = math.sin(at * step) * (1 if at % 700 > 90 else 0) * 0.7
        if size == 1:
            out += bytes([int(128 + 127 * level)])
        else:
            out += struct.pack("<h", int(32000 * level) + (pick.randrange(9) if level else 0))
    return out


def picture(width, height, planes, seed):
    pick = random.Random(seed)
    out = bytearray()
    for row in range(height):
        for at in range(width):
            plane = at % planes
            out.append((at // planes * (2 + plane) + row * 3 + pick.randrange(4)) & 255 if row % 9 else 40 * plane)
    return bytes(out)


def files():
    """(name, method, plain, packed)"""
    text = words(1, 6000)
    code = program(2, 4000)
    result = [
        (b"TEXT\\ACE1.TXT", 1, *pack([(MATCHES, text)])),
        (b"TEXT\\ACE2.TXT", 2, *pack([(MATCHES, words(3, 5000))])),
        # The second block starts inside an instruction.
        (b"CODE\\WIDE.BIN", 2, *pack([(MATCHES, code[:500]), (PROGRAM, code[500:], True)])),
        (b"CODE\\NARROW.BIN", 2, *pack([(PROGRAM, code[:1504], False), (MATCHES, words(4, 300)),
                                        (PROGRAM, code[1504:], False)])),
        (b"TABLE.BIN", 2, *pack([(DELTA, table(400), 8), (MATCHES, text[:200]), (DELTA, table(90), 4)])),
        (b"SOUND\\MONO8.RAW", 2, *pack([(3, wave(3000, 0.05, 1, 5)), (MATCHES, text[:700]),
                                        (3, wave(800, 0.02, 1, 6))])),
        (b"SOUND\\STEREO8.RAW", 2, *pack([(4, wave(3000, 0.09, 1, 7))])),
        (b"SOUND\\LOW.RAW", 2, *pack([(5, wave(1600, 0.03, 2, 8))])),
        (b"SOUND\\HIGH.RAW", 2, *pack([(MATCHES, b"\0"), (6, wave(1600, 0.03, 2, 9))])),
        (b"GRAY.RAW", 2, *pack([(PICTURE, picture(64, 48, 1, 10), 64, 1), (MATCHES, text[:500])])),
        (b"COLOR.RAW", 2, *pack([(PICTURE, picture(99, 40, 3, 11), 99, 3)])),
        (b"STORED.BIN", 0, text[:1000], text[:1000]),
        (b"EMPTY.TXT", 0, b"", b""),
    ]
    return result


def blocks():
    out = main_header(comment=b"Made by make_ace.py\r\n")
    for folder in (b"TEXT", b"CODE", b"SOUND"):
        out += member(folder, b"", 0, b"", attributes=0x10)
    for name, method, plain, packed in files():
        out += member(name, plain, method, packed, comment=b"One block" if name == b"TABLE.BIN" else b"")
    return {"BLOCKS.ACE": out}


def solid():
    before = b""
    out = main_header(0x8000)
    text = words(1, 6000)
    parts = [(b"FIRST.TXT", 1, [(MATCHES, text)]),
             (b"SECOND.RAW", 2, [(3, wave(1500, 0.05, 1, 5))]),
             (b"FOLDER", None, None),
             (b"THIRD.TXT", 2, [(MATCHES, text[2000:] + words(12, 800))]),
             (b"FOURTH.RAW", 2, [(MATCHES, wave(1500, 0.05, 1, 5) + text[:1500])])]
    for name, method, data in parts:
        if data is None:
            out += member(name, b"", 0, b"", attributes=0x10)
            continue
        plain, packed = pack(data, before)
        before += plain
        out += member(name, plain, method, packed, 0x8000)
    return {"SOLID.ACE": out}


def locked():
    out = main_header()
    text = words(20, 3000)
    for name, method, plain, packed in [(b"LOCKED.TXT", 2, *pack([(MATCHES, text)])),
                                        (b"STORED.TXT", 0, text[:1001], text[:1001])]:
        out += member(name, plain, method, encrypt(packed), 0x4000)
    out += member(b"OPEN.TXT", text[:700], 0, text[:700])
    return {"LOCKED.ACE": out}


def volumes(name, password):
    """A set of three, with a small file at both ends of a large one. Each part
    of a file has the CRC of the file up to its end."""
    small, last = words(30, 400), words(31, 300)
    large, packed = pack([(MATCHES, words(32, 9000))])
    flags = 0
    if password:
        packed, flags = encrypt(packed), 0x4000
    sizes = [1501, 2800]
    out = {}
    names = [f"{name}.ACE", f"{name}.C00", f"{name}.C01"]
    ends = [sizes[0], sum(sizes), len(packed)]
    start = 0
    for number, end in enumerate(ends):
        data = main_header(0x800, number)
        if number == 0:
            data += member(b"SMALL.TXT", small, 0, small)
        part = flags | (0x1000 if number else 0) | (0x2000 if number < 2 else 0)
        # ACE itself writes the CRC of what was read so far. Only that of the
        # last part is compared.
        crc = crc32(large) if number == 2 else crc32(large[:end])
        data += member(b"LARGE.TXT", large, 2, packed[start:end], part, crc=crc)
        if number == 2:
            data += member(b"LAST.TXT", last, 0, last)
        out[names[number]] = data
        start = end
    return out


def main():
    output = Path(sys.argv[2])
    for archives in (blocks(), solid(), locked(), volumes("PARTS", False), volumes("SAFE", True)):
        for name, data in archives.items():
            (output / name.lower()).write_bytes(data)


if __name__ == "__main__":
    main()
