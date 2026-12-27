"""Write the compression of the UEFI specification, chapter "Compression
Algorithm Specification"."""

from collections import Counter
import heapq
import struct


def lengths(counts, size):
    """The lengths of Huffman codes, or the only symbol."""
    if len(counts) == 1:
        return next(iter(counts))
    heap = [(count, symbol, (symbol,)) for symbol, count in counts.items()]
    heapq.heapify(heap)
    found = [0] * size
    while len(heap) > 1:
        a, b = heapq.heappop(heap), heapq.heappop(heap)
        for symbol in a[2] + b[2]:
            found[symbol] += 1
        heapq.heappush(heap, (a[0] + b[0], min(a[1], b[1]), a[2] + b[2]))
    assert max(found) <= 16
    return found


class Bits(list):
    def put(self, value, count):
        self.extend(value >> (count - 1 - i) & 1 for i in range(count))

    def data(self):
        self.extend([0] * (-len(self) % 8))
        return bytes(int("".join(map(str, self[i:i + 8])), 2) for i in range(0, len(self), 8))


class Codes:
    def __init__(self, counts, size):
        self.lengths = lengths(counts, size)
        self.codes, code = {}, 0
        if isinstance(self.lengths, int):
            return
        for length in range(1, 17):
            code <<= 1
            for symbol, other in enumerate(self.lengths):
                if other == length:
                    self.codes[symbol] = code
                    code += 1

    def put(self, bits, symbol):
        if self.codes:
            bits.put(self.codes[symbol], self.lengths[symbol])

    def used(self):
        return max(i + 1 for i, length in enumerate(self.lengths) if length)


def put_short(bits, codes, width, gap):
    if not self_coded(codes):
        bits.put(0, width)
        bits.put(codes.lengths, width)
        return
    count, i = codes.used(), 0
    bits.put(count, width)
    while i < count:
        length = codes.lengths[i]
        bits.put(min(length, 7), 3)
        if length >= 7:
            bits.put((1 << (length - 7)) - 1, length - 7)
            bits.put(0, 1)
        i += 1
        if gap and i == 3:
            unused = 0
            while unused < 3 and i < 19 and codes.lengths[i] == 0:
                unused, i = unused + 1, i + 1
            bits.put(unused, 2)


def self_coded(codes):
    return bool(codes.codes)


def runs(found):
    """The code lengths of the symbols as symbols of their own."""
    out, i = [], 0
    while i < len(found):
        if found[i]:
            out.append((found[i] + 2, 0, 0))
            i += 1
            continue
        end = i
        while end < len(found) and not found[end]:
            end += 1
        count = min(end - i, 531)
        if count >= 20:
            out.append((2, count - 20, 9))
        elif count >= 3:
            count = min(count, 18)
            out.append((1, count - 3, 4))
        else:
            out.append((0, 0, 0))
            count = 1
        i += count
    return out


def compress(data, width):
    """`width` is 4 for EFI 1.1 and 5 for the variant of Tiano."""
    window = 1 << (13 if width == 4 else 19)
    tokens, last, at = [], {}, 0
    while at < len(data):
        key, length = data[at:at + 3], 0
        start = last.get(key)
        if len(key) == 3 and start is not None and at - start <= window:
            while length < 256 and at + length < len(data) and data[start + length] == data[at + length]:
                length += 1
        last[key] = at
        if length >= 3:
            tokens.append((253 + length, at - start - 1))
            at += length
        else:
            tokens.append((data[at], None))
            at += 1
    bits = Bits()
    for i in range(0, len(tokens), 4000):
        block = tokens[i:i + 4000]
        code = lambda distance: distance if distance < 2 else distance.bit_length()
        symbols = Codes(Counter(symbol for symbol, _ in block), 510)
        used = Counter(code(d) for _, d in block if d is not None)
        positions = Codes(used or Counter([0]), 1 << width)
        bits.put(len(block), 16)
        if self_coded(symbols):
            parts = runs(symbols.lengths[:symbols.used()])
            shorts = Codes(Counter(part[0] for part in parts), 19)
            put_short(bits, shorts, 5, True)
            bits.put(symbols.used(), 9)
            for symbol, extra, count in parts:
                shorts.put(bits, symbol)
                bits.put(extra, count)
        else:
            bits.put(0, 5)
            bits.put(0, 5)
            bits.put(0, 9)
            bits.put(symbols.lengths, 9)
        put_short(bits, positions, width, False)
        for symbol, distance in block:
            symbols.put(bits, symbol)
            if distance is not None:
                positions.put(bits, code(distance))
                if code(distance) > 1:
                    count = code(distance) - 1
                    bits.put(distance - (1 << count), count)
    # A reader may look ahead of the last code.
    packed = bits.data() + bytes(4)
    return struct.pack("<II", len(packed), len(data)) + packed
