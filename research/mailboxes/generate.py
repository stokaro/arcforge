#!/usr/bin/env python3
"""Write synthetic PST, OST and TBB mailboxes with known content.

    python3 generate.py fixtures                     the committed fixtures
    python3 generate.py all OUT                      every layout and encoding
    python3 generate.py large OUT.pst MESSAGES SIZE  one store with many
                                                     messages and one
                                                     attachment of SIZE bytes
    python3 generate.py tests OUT                    the fixtures of ArcForge
                                                     itself, tests/fixtures/
                                                     outlook
    python3 generate.py thebat OUT                   the message base in
                                                     tests/fixtures/thebat

PST structures follow [MS-PST]; section numbers are in the comments. The
4 KiB-page OST layout is not in [MS-PST]; it follows the facts listed in
docs/research/mailboxes.md. The output is for readers: the allocation maps,
the density list and the search structures are not written, and the header
says so (fAMapValid = 0).
"""

import base64
import hashlib
import json
import pathlib
import struct
import sys
import zlib

HERE = pathlib.Path(__file__).resolve().parent
TABLES = bytes.fromhex((HERE / "tables.txt").read_text().replace("\n", ""))
R, S, I = TABLES[:256], TABLES[256:512], TABLES[512:]
TIME = 133_500_000_000_000_000  # 2024-01-17, as FILETIME
CRYPT = {"none": 0, "permute": 1, "cyclic": 2}


def crc(data):
    """5.3: CRC-32 with no initial or final inversion."""
    return zlib.crc32(data, 0xFFFFFFFF) ^ 0xFFFFFFFF


def sig(ib, bid):
    """5.5"""
    ib = (ib ^ bid) & 0xFFFFFFFF
    return (ib >> 16 ^ ib) & 0xFFFF


def cyclic(data, key):
    """5.2"""
    w = (key ^ key >> 16) & 0xFFFF
    out = bytearray(len(data))
    for i, b in enumerate(data):
        low, high = w & 0xFF, w >> 8
        b = S[(R[(b + low) & 0xFF] + high) & 0xFF]
        out[i] = (I[(b - high) & 0xFF] - low) & 0xFF
        w = (w + 1) & 0xFFFF
    return bytes(out)


def noise(label, size):
    """Bytes that do not compress, the same on every run."""
    return hashlib.shake_256(label.encode()).digest(size)


# ---------------------------------------------------------------- NDB layer


class Layout:
    def __init__(self, name, version, client, client_version):
        self.name = name
        self.version, self.client, self.client_version = version, client, client_version
        self.ansi = version < 23
        self.big = version == 36
        self.id = "I" if self.ansi else "Q"
        self.id_size = 4 if self.ansi else 8
        self.page = 4096 if self.big else 512
        self.entries = 4056 if self.big else 496 if self.ansi else 488
        self.trailer = 24 if self.big else 12 if self.ansi else 16
        self.align = 512 if self.big else 64
        # The most data one block holds, trailer excluded (2.2.2.8).
        self.max_data = 65512 if self.big else 8192 - self.trailer


LAYOUTS = {
    "pst-ansi": Layout("pst-ansi", 15, b"SM", 19),
    "pst-unicode": Layout("pst-unicode", 23, b"SM", 19),
    "ost-unicode": Layout("ost-unicode", 23, b"SO", 12),
    "ost-4k": Layout("ost-4k", 36, b"SO", 12),
}


class Writer:
    def __init__(self, f, layout, crypt):
        self.f, self.l, self.crypt = f, layout, crypt
        self.blocks, self.nodes = [], []
        self.next_bid, self.next_page = 4, 4
        self.f.write(bytes(0x4400))
        self.at = 0x4400

    def put(self, data):
        self.f.write(data)
        self.at += len(data)

    def pad(self, n):
        self.put(bytes(-self.at % n))

    def block(self, data, internal=False):
        """2.2.2.8: data, padding and a trailer that ends on the alignment."""
        l = self.l
        assert 0 < len(data) <= l.max_data
        bid = self.next_bid | (2 if internal else 0)
        self.next_bid += 4
        if not internal and self.crypt == 1:
            data = data.translate(R)
        elif not internal and self.crypt == 2:
            data = cyclic(data, bid & 0xFFFFFFFF)
        stored = data
        if l.big and len(data) >= 64:
            packed = zlib.compress(data, 9)
            stored = packed if len(packed) < len(data) else data
        self.pad(l.align)
        ib, size = self.at, len(stored)
        self.put(stored + bytes(-(size + l.trailer) % l.align))
        if l.ansi:
            self.put(struct.pack("<HHII", size, sig(ib, bid), bid, crc(stored)))
        else:
            self.put(struct.pack("<HHIQ", size, sig(ib, bid), crc(stored), bid))
            if l.big:
                self.put(struct.pack("<HHI", 2, len(data), 0))
        self.blocks.append((bid, ib, size, len(data)))
        return bid

    def tree(self, chunks):
        """2.2.2.8.3.2: a data block, an XBLOCK or an XXBLOCK."""
        level, entries = 0, []
        for chunk in chunks:
            entries.append((self.block(chunk), len(chunk)))
        per_block = (self.l.max_data - 8) // self.l.id_size
        while len(entries) > 1:
            level += 1
            assert level < 3, "more data than an XXBLOCK holds"
            parents = []
            for i in range(0, len(entries), per_block):
                part = entries[i : i + per_block]
                total = sum(size for _, size in part)
                body = struct.pack("<BBHI", 1, level, len(part), total)
                body += b"".join(struct.pack("<" + self.l.id, bid) for bid, _ in part)
                parents.append((self.block(body, True), total))
            entries = parents
        return entries[0][0] if entries else 0

    def subnodes(self, subs):
        """2.2.2.8.3.3: one SLBLOCK. subs is {nid: (data bid, subnode bid)}."""
        if not subs:
            return 0
        i, head = self.l.id, struct.pack("<BBH", 2, 0, len(subs))
        if not self.l.ansi:
            head += bytes(4)
        rows = (struct.pack("<3" + i, nid, *subs[nid]) for nid in sorted(subs))
        return self.block(head + b"".join(rows), True)

    def node(self, nid, data, sub=0, parent=0):
        self.nodes.append((nid, data, sub, parent))

    def btree(self, rows, kind):
        """2.2.2.7.7: pages of rows, then pages of (key, page id, offset)."""
        l, level = self.l, 0
        while True:
            size = len(rows[0][1])
            per_page, parents = l.entries // size, []
            for i in range(0, len(rows), per_page):
                part = rows[i : i + per_page]
                self.pad(l.page)
                ib, bid = self.at, self.next_page
                self.next_page += 4
                body = b"".join(row for _, row in part).ljust(l.entries, b"\0")
                if l.big:
                    body += struct.pack("<HHBB10x", len(part), per_page, size, level)
                else:
                    body += struct.pack("<BBBB", len(part), per_page, size, level)
                    body += b"" if l.ansi else bytes(4)
                head = struct.pack("<BBH", kind, kind, sig(ib, bid))
                if l.ansi:
                    self.put(body + head + struct.pack("<II", bid, crc(body)))
                else:
                    self.put(body + head + struct.pack("<IQ", crc(body), bid))
                    self.put(struct.pack("<Q", 1) if l.big else b"")
                key = part[0][0]
                parents.append((key, struct.pack("<3" + l.id, key, bid, ib)))
            if len(parents) == 1:
                return struct.unpack_from("<2" + l.id, parents[0][1], l.id_size)
            rows, level = parents, level + 1

    def finish(self):
        l, i = self.l, self.l.id
        rows = []
        for bid, ib, size, full in sorted(self.blocks):
            row = struct.pack("<2" + i, bid, ib)
            if l.big:
                row += struct.pack("<HHHH", size, full, 2, 0)
            else:
                row += struct.pack("<HH", size, 2) + (b"" if l.ansi else bytes(4))
            rows.append((bid, row))
        bbt = self.btree(rows, 0x80)
        rows = []
        for nid, data, sub, parent in sorted(self.nodes):
            row = struct.pack("<3" + i + "I", nid, data, sub, parent)
            rows.append((nid, row + (b"" if l.ansi else bytes(4))))
        nbt = self.btree(rows, 0x81)

        # 2.2.2.5 ROOT and 2.2.2.6 HEADER
        root = struct.pack("<I4" + i, 0, self.at, 0, 0, 0)
        root += struct.pack("<4" + i, *nbt, *bbt) + bytes(4)
        nids = struct.pack("<32I", *[0x10000] * 32)
        head = l.client + struct.pack("<HHBB8x", l.version, l.client_version, 1, 1)
        if l.ansi:
            head += struct.pack("<III", self.next_bid, self.next_page, 1) + nids + root
            head += b"\xff" * 256 + bytes([0x80, self.crypt]) + bytes(2 + 12 + 36)
            head = b"!BDN" + struct.pack("<I", crc(head[:471])) + head
            assert len(head) == 512
        else:
            head += struct.pack("<QQI", 0, self.next_page, 1) + nids + bytes(8) + root
            head += bytes(4) + b"\xff" * 256 + bytes([0x80, self.crypt, 0, 0])
            head += struct.pack("<Q", self.next_bid)
            head = b"!BDN" + struct.pack("<I", crc(head[:471])) + head
            head += struct.pack("<I", crc(head[8:524])) + bytes(36)
            assert len(head) == 564
        self.f.seek(0)
        self.f.write(head)


# ---------------------------------------------------------------- LTP layer

BOOL, INT, TIME_T, STR8, STR, BIN, OBJ = 0x0B, 0x03, 0x40, 0x1E, 0x1F, 0x102, 0x0D
MAX_HEAP_ITEM = 3580


class Heap:
    """2.3.1: the heap-on-node, one page per data block."""

    def __init__(self, writer, client):
        self.w, self.client, self.pages = writer, client, [[]]
        self.used = 12

    def add(self, data):
        if not data:
            return 0
        need = len(data) + 2
        page = self.pages[-1]
        # 2.3.1.1: 11 bits for the item and 16 for the page. The 4 KiB layout
        # is not in [MS-PST]; libpff documents 14 and 13 bits for it.
        bits = 14 if self.w.l.big else 11
        if self.used + need + 8 > self.w.l.max_data or len(page) == (1 << bits) - 1:
            self.pages.append([])
            page, self.used = self.pages[-1], 66
        page.append(data)
        self.used += need
        return len(page) << 5 | (len(self.pages) - 1) << 5 + bits

    def blocks(self, root):
        for n, page in enumerate(self.pages):
            head = 12 if n == 0 else 66 if n % 128 == 8 else 2
            offsets, at = [], head
            for item in page:
                offsets.append(at)
                at += len(item)
            offsets.append(at)
            body = b"".join(page) + bytes(at % 2)
            at += at % 2
            if n == 0:
                start = struct.pack("<HBBI4x", at, 0xEC, self.client, root)
            else:
                start = struct.pack("<H", at).ljust(head, b"\0")
            table = struct.pack(f"<HH{len(offsets)}H", len(page), 0, *offsets)
            yield start + body + table

    def tree(self, key_size, rows):
        """2.3.2: a BTree-on-heap. rows are packed (key, value) records."""
        value_size = len(rows[0]) - key_size if rows else 0
        level, size = 0, key_size + value_size
        while rows:
            per = MAX_HEAP_ITEM // size
            parts = [rows[i : i + per] for i in range(0, len(rows), per)]
            hids = [(p[0][:key_size], self.add(b"".join(p))) for p in parts]
            if len(hids) == 1:
                break
            rows = [key + struct.pack("<I", hid) for key, hid in hids]
            level, size = level + 1, key_size + 4
        root = hids[0][1] if rows else 0
        return struct.pack("<BBBBI", 0xB5, key_size, value_size, level, root)


class Node:
    """A heap with its subnodes: large values go to a subnode (2.3.3.2)."""

    def __init__(self, writer, client):
        self.w, self.heap, self.subs = writer, Heap(writer, client), {}
        self.next = 0x41

    def large(self, chunks):
        nid = self.next << 5 | 0x1F
        self.next += 1
        self.subs[nid] = (self.w.tree(chunks), 0)
        return nid

    def value(self, data):
        if len(data) <= MAX_HEAP_ITEM:
            return self.heap.add(data)
        size = self.w.l.max_data
        return self.large(data[i : i + size] for i in range(0, len(data), size))

    def finish(self, root):
        return self.w.tree(self.heap.blocks(root)), self.w.subnodes(self.subs)


def encode(writer, kind, value):
    if kind == STR:
        return (STR8, value.encode("cp1251")) if writer.l.ansi else (STR, value.encode("utf-16-le"))
    if kind == TIME_T:
        return kind, struct.pack("<Q", value)
    return kind, value


def properties(node, props):
    """2.3.3: a property context. props is {id: (type, value)}."""
    # The BTree header is the first allocation, as Outlook writes it.
    node.heap.pages[0].append(bytes(8))
    node.heap.used += 10
    rows = []
    for pid in sorted(props):
        kind, value = props[pid]
        if kind == INT:
            packed = struct.pack("<i", value)
        elif kind == BOOL:
            packed = struct.pack("<I", value)
        elif kind == "node":  # an attachment's data, already written as chunks
            kind, packed = BIN, struct.pack("<I", node.large(value))
        elif kind == OBJ:  # 2.3.3.5: an HID of (nid, size)
            packed = struct.pack("<I", node.heap.add(struct.pack("<II", *value)))
        else:
            kind, data = encode(node.w, kind, value)
            packed = struct.pack("<I", node.value(data))
        rows.append(struct.pack("<HH", pid, kind) + packed)
    node.heap.pages[0][0] = node.heap.tree(2, rows)
    return node.finish(0x20)


def table(writer, columns, rows):
    """2.3.4: a table context. columns is [(id, type)], rows is [(row id, {id: value})]."""
    node = Node(writer, 0x7C)
    heap = node.heap
    columns = [(0x67F2, INT), (0x67F3, INT)] + columns
    width = {INT: 4, TIME_T: 8, BOOL: 1, STR: 4, BIN: 4}
    layout, at = {}, 0
    for size in (8, 4, 2, 1):
        # The row id and version come first; 8-byte values follow them.
        if size == 8:
            for pid in (0x67F2, 0x67F3):
                layout[pid] = (at, 4)
                at += 4
        for pid, kind in columns:
            if width[kind] == size and pid not in layout:
                layout[pid] = (at, size)
                at += size
        if size == 4:
            end4 = end2 = at
    end1 = at
    row_size = end1 + (len(columns) + 7) // 8
    bits = {pid: n for n, (pid, _) in enumerate(columns)}

    heap.pages[0].append(b"")  # TCINFO, filled in below
    heap.pages[0].append(bytes(8))  # the row index header
    info_size = 22 + 8 * len(columns)
    heap.used += info_size + 12
    heap.pages[0][0] = bytes(info_size)

    packed, index = [], []
    for number, (row_id, values) in enumerate(rows):
        row = bytearray(row_size)
        for pid, kind in columns:
            value = {0x67F2: row_id, 0x67F3: number + 1}.get(pid, values.get(pid))
            if value is None:
                continue
            offset, size = layout[pid]
            if kind == INT:
                data = struct.pack("<I", value & 0xFFFFFFFF)
            elif kind == BOOL:
                data = bytes([value])
            elif kind == TIME_T:
                data = struct.pack("<Q", value)
            else:
                data = struct.pack("<I", node.value(encode(writer, kind, value)[1]))
            row[offset : offset + size] = data
            row[end1 + bits[pid] // 8] |= 0x80 >> bits[pid] % 8
        packed.append(bytes(row))
        index.append(struct.pack("<IH" if writer.l.ansi else "<II", row_id, number))

    per_block = writer.l.max_data // row_size
    if not packed:
        hnid = 0
    elif len(packed) * row_size <= MAX_HEAP_ITEM:
        hnid = heap.add(b"".join(packed))
    else:
        # Every block but the last is full, dead space included (2.3.4.4).
        parts = [b"".join(packed[i : i + per_block]) for i in range(0, len(packed), per_block)]
        parts[:-1] = [p.ljust(writer.l.max_data, b"\0") for p in parts[:-1]]
        hnid = node.large(parts)
    heap.pages[0][1] = heap.tree(4, index)
    if not index:
        heap.pages[0][1] = struct.pack("<BBBBI", 0xB5, 4, 2 if writer.l.ansi else 4, 0, 0)
    info = struct.pack("<BB4HIII", 0x7C, len(columns), end4, end2, end1, row_size, 0x40, hnid, 0)
    for pid, kind in sorted(columns):
        stored = STR8 if kind == STR and writer.l.ansi else kind
        offset, size = layout[pid]
        info += struct.pack("<HHHBB", stored, pid, offset, size, bits[pid])
    heap.pages[0][0] = info
    return node.finish(0x20)


# ---------------------------------------------------------- messaging layer

HIERARCHY = [(0x3001, STR), (0x3602, INT), (0x3603, INT), (0x3613, STR), (0x360A, BOOL)]
CONTENTS = [(0x001A, STR), (0x0037, STR), (0x0E06, TIME_T), (0x0E07, INT), (0x0E08, INT)]
RECIPIENTS = [(0x0C15, INT), (0x3001, STR), (0x3002, STR), (0x3003, STR)]
ATTACHMENTS = [(0x0E20, INT), (0x3704, STR), (0x3705, INT), (0x370B, INT)]
RECORD_KEY = noise("record key", 16)


def entry_id(nid):
    """2.4.3.2"""
    return bytes(4) + RECORD_KEY + struct.pack("<I", nid)


def lzfu(text):
    """[MS-OXRTFCP]: compressed RTF, with literals and dictionary references."""
    ring = bytearray(
        b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern "
        b"\\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0"
        b"\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx"
    )
    assert len(ring) == 207
    tokens, i = [], 0
    while i < len(text):
        for size in range(min(17, len(text) - i), 1, -1):
            # A reference to the next place in the dictionary is the end.
            at = ring.find(text[i : i + size], max(0, len(ring) - 4095))
            if at >= 0:
                tokens.append((True, struct.pack(">H", at % 4096 << 4 | size - 2)))
                break
        else:
            size = 1
            tokens.append((False, text[i : i + 1]))
        ring += text[i : i + size]
        i += size
    tokens.append((True, struct.pack(">H", len(ring) % 4096 << 4)))
    body = b""
    for i in range(0, len(tokens), 8):
        run = tokens[i : i + 8]
        body += bytes([sum(1 << n for n, (ref, _) in enumerate(run) if ref)])
        body += b"".join(data for _, data in run)
    return struct.pack("<II4sI", len(body) + 12, len(text), b"LZFu", crc(body)) + body


def stored_rtf(text):
    """[MS-OXRTFCP] 2.1.3.1: RTF that is only stored."""
    return struct.pack("<II4sI", len(text) + 12, len(text), b"MELA", 0) + text


class Store:
    def __init__(self, writer, password=None, name_map=None):
        self.w, self.password, self.name_map = writer, password, name_map
        self.counts, self.roles = {2: 0x400, 4: 0x10000, 5: 0x400}, {}
        # 2.4.7: the named properties as (set, number). PidLidBusyStatus is in
        # every store, because libpff does not open one without any name.
        self.names = [(0x00062002, 0x8205)]

    def named(self, name):
        """The property ID that the store gives to a named property."""
        if name not in self.names:
            self.names.append(name)
        return 0x8000 + self.names.index(name)

    def nid(self, kind):
        self.counts[kind] += 1
        return self.counts[kind] << 5 | kind

    def message(self, m, embedded=False):
        """The nodes of a message: (data bid, subnode bid)."""
        if "raw" in m:
            return m["raw"](self.w), 0
        w, node = self.w, Node(self.w, 0xBC)
        node.subs[0x692] = table(
            w, RECIPIENTS, [(i, {0x0C15: (*kind, 1)[0], 0x3001: n, 0x3002: "SMTP", 0x3003: a})
                            for i, (n, a, *kind) in enumerate(m.get("to", []))]
        )
        rows = []
        for a in m.get("attachments", []):
            nid, sub = self.nid(5), Node(w, 0xBC)
            size = a.get("size", len(a.get("data", b"")))
            props = {0x0E20: (INT, size), 0x3705: (INT, a.get("method", 1)), 0x370B: (INT, -1)}
            props[0x3704] = props[0x3707] = props[0x3001] = (STR, a["name"])
            if "message" in a:
                inner = self.nid(4)
                sub.subs[inner] = self.message(a["message"], True)
                props[0x3705], props[0x3701] = (INT, 5), (OBJ, (inner, 1))
            elif "ole" in a:
                inner = self.nid(4)
                sub.subs[inner] = (w.tree([a["ole"]]), 0)
                props[0x3705], props[0x3701] = (INT, 6), (OBJ, (inner, len(a["ole"])))
            elif "chunks" in a:
                props[0x3701] = ("node", a["chunks"](w.l.max_data))
            elif "data" in a:
                props[0x3701] = (BIN, a["data"])
            elif "path" in a:
                props[0x370D] = (STR, a["path"])
            for pid, value in a.get("props", {}).items():
                props[pid] = value
            node.subs[nid] = properties(sub, props)
            rows.append((nid, {0x0E20: size, 0x3704: a["name"], 0x3705: props[0x3705][1], 0x370B: -1}))
        if rows:
            node.subs[0x671] = table(w, ATTACHMENTS, rows)
        props = {
            0x001A: (STR, "IPM.Note"), 0x0037: (STR, m["subject"]), 0x0039: (TIME_T, TIME),
            0x0C1A: (STR, "Sender Example"), 0x0C1E: (STR, "SMTP"), 0x0C1F: (STR, "sender@example.com"),
            0x0E06: (TIME_T, TIME), 0x0E07: (INT, 1 | (0x10 if rows else 0)), 0x0E08: (INT, 1000),
            0x0E17: (INT, 0), 0x3007: (TIME_T, TIME), 0x3008: (TIME_T, TIME),
            0x300B: (BIN, noise("key " + m["subject"], 16)), 0x3FDE: (INT, 65001),
            0x3FFD: (INT, 1251 if w.l.ansi else 1200),
        }  # fmt: skip
        for key, pid, kind in (("headers", 0x7D, STR), ("text", 0x1000, STR), ("rtf", 0x1009, BIN), ("html", 0x1013, BIN)):
            if key in m:
                props[pid] = (kind, m.get("pack", lzfu)(m[key]) if key == "rtf" else m[key])
        for pid, value in m.get("props", {}).items():
            props[self.named(pid) if isinstance(pid, tuple) else pid] = value
        return properties(node, {pid: value for pid, value in props.items() if value})

    def folder(self, f, nid, parent):
        w = self.w
        self.roles[f.get("role")] = nid
        ids = [self.nid(2) for _ in f.get("folders", [])]
        rows = [self.folder(sub, n, nid) for n, sub in zip(ids, f.get("folders", []))]
        messages = []
        for m in f.get("messages", []):
            mid = self.nid(4)
            w.node(mid, *self.message(m), parent=nid)
            messages.append((mid, {0x001A: "IPM.Note", 0x0037: m["subject"], 0x0E06: TIME, 0x0E07: 1, 0x0E08: 1000}))
        props = {
            0x3001: (STR, f["name"]), 0x3602: (INT, len(messages)), 0x3603: (INT, 0),
            0x360A: (BOOL, bool(rows)), 0x3613: (STR, "IPF.Note"),
        }  # fmt: skip
        w.node(nid, *properties(Node(w, 0xBC), props), parent=parent)
        w.node(nid & ~31 | 0x0D, *table(w, HIERARCHY, rows))
        w.node(nid & ~31 | 0x0E, *table(w, CONTENTS, messages))
        w.node(nid & ~31 | 0x0F, *table(w, CONTENTS, []))
        return nid, {pid: value for pid, (_, value) in props.items()}

    def write(self, tree):
        w = self.w
        self.folder({"name": "", "folders": tree}, 0x122, 0x122)
        props = {
            0x0FF9: (BIN, RECORD_KEY), 0x3001: (STR, "Synthetic store"),
        }  # fmt: skip
        if "top" in self.roles:
            props |= {
                0x35DF: (INT, 0x89), 0x35E0: (BIN, entry_id(self.roles["top"])),
                0x35E3: (BIN, entry_id(self.roles["deleted"])), 0x35E7: (BIN, entry_id(self.roles["finder"])),
            }  # fmt: skip
        if self.password:
            props[0x67FF] = (INT, struct.unpack("<i", struct.pack("<I", crc(self.password)))[0])
        w.node(0x21, *properties(Node(w, 0xBC), props))
        # 2.4.7: the name-to-id map. Sets are numbered from 3.
        sets = list(dict.fromkeys(name[0] for name in self.names))
        guids = b"".join(struct.pack("<I", one) + bytes.fromhex("00000000c000000000000046") for one in sets)
        entries, buckets = b"", {}
        for index, (one, number) in enumerate(self.names):
            guid = sets.index(one) + 3 << 1
            entry = struct.pack("<IHH", number, guid, index)
            entries += entry
            bucket = 0x1000 + (number ^ guid) % 251
            buckets[bucket] = buckets.get(bucket, b"") + entry
        names = {1: (INT, 251), 2: (BIN, guids), 3: (BIN, entries), 4: (BIN, b"")}
        names |= {bucket: (BIN, data) for bucket, data in buckets.items()}
        names = self.name_map or names
        w.node(0x61, *properties(Node(w, 0xBC), names))
        w.finish()


# ------------------------------------------------------------------ content

HEADERS = (
    "Received: from mx.example.net by mail.example.com; Wed, 17 Jan 2024 08:00:00 +0000\r\n"
    "From: Sender Example <sender@example.com>\r\nTo: Reader Example <reader@example.com>\r\n"
    "Subject: Plan\r\nDate: Wed, 17 Jan 2024 08:00:00 +0000\r\nMessage-ID: <plan-1@example.com>\r\n"
    'MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary="original"\r\n\r\n'
)
PEOPLE = [("Reader Example", "reader@example.com")]
RTF = rb"{\rtf1\ansi\ansicpg1251\deff0{\fonttbl{\f0\fswiss Arial;}}\f0\fs20 Report\par Report\par}"


def content():
    inner = {"subject": "Plan", "text": "Attached message.\r\n", "to": PEOPLE}
    inner["attachments"] = [{"name": "inner.txt", "data": b"inner attachment\r\n"}]
    inbox = [
        {"subject": "Plan", "to": PEOPLE, "headers": HEADERS, "text": "First line.\r\nSecond line, Привет.\r\n"},
        {
            "subject": "\x01\x05RE: Plan", "to": PEOPLE, "text": "See the files.\r\n",
            "html": "<html><body><p>See the files, Привет.</p></body></html>\r\n".encode(),
            "attachments": [
                {"name": "data.bin", "data": noise("data.bin", 20000)},
                {"name": "image.png", "data": noise("image 1", 200)},
                {"name": "IMAGE.PNG", "data": noise("image 2", 300)},
            ],
        },
        {
            "subject": "Отчёт", "to": PEOPLE, "rtf": RTF,
            "attachments": [
                {"name": "данные.txt", "data": "Данные\r\n".encode()},
                {"name": "Plan", "message": inner},
            ],
        },
        {"subject": "Plan", "to": PEOPLE, "attachments": [{"name": "linked.doc", "method": 4, "path": r"\\server\share\linked.doc"}]},
    ]  # fmt: skip
    top = [
        {"name": "Inbox", "messages": inbox},
        {"name": "inbox", "messages": [{"subject": "", "text": "No subject.\r\n"}]},
        {"name": "Q1/Q2", "folders": [{"name": "Empty"}]},
    ]
    return top


def headers(subject):
    """The headers of a received message."""
    word = subject if subject.isascii() else f"=?utf-8?B?{base64.b64encode(subject.encode()).decode()}?="
    return HEADERS.replace("Subject: Plan", f"Subject: {word}")


def received():
    """Mail that was received, for a comparison with other readers."""
    files = [dict(a, props={0x370E: (STR, "image/png")} if a["name"].lower().endswith("png") else {})
             for a in content()[0]["messages"][1]["attachments"]]
    files[1]["props"][0x3712] = (STR, "image-1@example.com")
    inner = {"subject": "Plan", "headers": HEADERS, "text": "Attached message.\r\n", "to": PEOPLE,
             "attachments": [{"name": "inner.txt", "data": b"inner attachment\r\n"}]}
    inbox = content()[0]["messages"][:1] + [
        {"subject": "\x01\x05RE: Plan 1/2", "to": PEOPLE, "headers": headers("RE: Plan 1/2"), "text": "See the files.\r\n",
         "html": "<html><body><p>See the files, Привет.</p></body></html>\r\n".encode(), "attachments": files},
        {"subject": "Отчёт", "to": PEOPLE, "headers": headers("Отчёт"), "text": "Long line. " * 1000,
         "attachments": [{"name": "данные.txt", "data": "Данные\r\n".encode()}, {"name": "Plan", "message": inner}]},
    ]  # fmt: skip
    folders = [
        {"name": "Входящие", "messages": inbox},
        {"name": "Q1/Q2", "folders": [{"name": "Empty"}]},
        {"name": "Notes", "messages": [{"subject": "", "headers": headers(""), "text": "No subject.\r\n"}]},
        {"name": "notes"},
    ]
    return folders, [{"subject": "Old", "headers": headers("Old"), "text": "Deleted.\r\n"}]


def items():
    """What a store has besides received mail."""
    contacts, calendar = 0x00062004, 0x00062002
    nobody = {pid: None for pid in (0x0C1A, 0x0C1E, 0x0C1F, 0x0039, 0x0E06)}
    contact = {
        "subject": "Reader Example",
        "props": nobody | {
            0x001A: (STR, "IPM.Contact"), 0x3001: (STR, "Reader Example"), 0x3A06: (STR, "Reader"),
            0x3A11: (STR, "Example"), 0x3A16: (STR, "Example, Inc."), 0x3A08: (STR, "+1 555 0100"),
            0x3A15: (STR, "1 Main Street\r\nExampleville"), (contacts, 0x8083): (STR, "reader@example.com"),
        },
    }  # fmt: skip
    meeting = {
        "subject": "Review", "text": "Agenda.\r\n", "to": PEOPLE,
        "props": {
            0x001A: (STR, "IPM.Appointment"), (calendar, 0x820D): (TIME_T, TIME), (calendar, 0x820E): (TIME_T, TIME + 36_000_000_000),
            (calendar, 0x8208): (STR, "Room 1"), (calendar, 0x8215): (BOOL, 0),
        },
    }  # fmt: skip
    people = PEOPLE + [("Second Reader", "second@example.com", 2), ("Third Reader", "third@example.com", 3)]
    sent = {
        "subject": "Sent", "text": "With other files.\r\n", "to": people,
        "attachments": [
            {"name": "linked.doc", "method": 4, "path": r"\\server\share\linked.doc"},
            {"name": "drawing", "ole": bytes.fromhex("d0cf11e0a1b11ae1") + noise("ole", 504)},
            {"name": "nothing.txt", "method": 0},
        ],
    }  # fmt: skip
    return [
        {"name": "Sent Items", "messages": [sent]},
        {"name": "Contacts", "messages": [contact]},
        {"name": "Calendar", "messages": [meeting]},
    ], []


# What [MS-OXRTFEX] describes: parts of the HTML in groups, text in the code page
# of its font, and in \\htmlrtf what only the RTF has.
HTML_IN_RTF = rb"""{\rtf1\ansi\ansicpg1251\fromhtml1 \fbidi \deff0{\fonttbl
{\f0\fswiss\fcharset0 Arial;}
{\f1\fswiss\fcharset204 Arial;}
{\f2\fnil\fcharset128 MS Gothic;}}
{\colortbl\red0\green0\blue0;\red0\green0\blue255;}
{\*\generator Synthetic;}
\uc1\pard\plain\deftab360 \f0\fs24
{\*\htmltag19 <html>}
{\*\htmltag34 <head>}
{\*\htmltag241 <style>p \{margin:0\}\par
/* \'cf\'eb\'e0\'ed */</style>}
{\*\htmltag41 </head>}
{\*\htmltag50 <body>}
{\*\htmltag64 <p>}\htmlrtf {\htmlrtf0 \f1 \'cf\'f0\'e8\'e2\'e5\'f2{\*\htmltag84 &nbsp;}\htmlrtf \'a0\htmlrtf0
{\*\mhtmltag84 <a href="cid:rewritten">}{\*\htmltag84 <a href="https://example.com/?a=1&amp;b=\\">}\htmlrtf {\field{\*\fldinst{HYPERLINK "https://example.com/"}}{\fldrslt\cf1\ul \htmlrtf0 link\htmlrtf }}\htmlrtf0 {\*\htmltag92 </a>}
\f2 \'93\'fa\'96\'7b\f0  caf\'e9 \u8364 ?\u-10179 ?\u-8704 ?{\uc2\u8212 --}\ldblquote x\rdblquote\tab
\htmlrtf\par}\htmlrtf0
{\*\htmltag72 </p>}\par
{\*\htmltag58 </body>}
{\*\htmltag27 </html>}}"""
HTML = (
    "<html><head><style>p {margin:0}\r\n/* План */</style></head><body><p>Привет&nbsp;"
    '<a href="https://example.com/?a=1&amp;b=\\">link</a>日本 café €\U0001f600—“x”\t</p>\r\n</body></html>'
)
TEXT_IN_RTF = rb"""{\rtf1\ansi\ansicpg1251\fromtext \fbidi \deff0{\fonttbl
{\f0\fswiss\fcharset0 Arial;}{\f1\fswiss\fcharset204 Arial;}}
{\colortbl\red0\green0\blue0;}
\uc1\pard\plain\deftab360 \f1\fs20 \'cf\'e5\'f0\'e2\'e0\'ff \{\u1105 ?\}\par
\f0 a \\ b\line
}"""
TEXT = "Первая {ё}\r\na \\ b\r\n"


def rich():
    """Messages whose text is in their RTF."""
    page = "<p>Own page</p>\r\n".encode()
    return [
        {"name": "Rich", "messages": [
            {"subject": "Only RTF", "headers": headers("Only RTF"), "rtf": RTF},
            {"subject": "HTML inside", "headers": headers("HTML inside"), "rtf": HTML_IN_RTF, "text": "Its text.\r\n"},
            {"subject": "Text inside", "headers": headers("Text inside"), "rtf": TEXT_IN_RTF},
            {"subject": "Both", "headers": headers("Both"), "rtf": HTML_IN_RTF, "html": page},
            {"subject": "Stored", "headers": headers("Stored"), "rtf": RTF, "pack": stored_rtf},
            {"subject": "Long", "headers": headers("Long"), "rtf": RTF[:-1] + rb"Again and again.\par " * 3000 + b"}"},
        ]},
    ], []  # fmt: skip


# Made with OpenSSL 3.5 and a key that was thrown away. The signature is for the
# text in `signed`, so `openssl cms -verify -noverify` can check an exported file.
SIGNATURE = (
    "MIIC6gYJKoZIhvcNAQcCoIIC2zCCAtcCAQExDTALBglghkgBZQMEAgEwCwYJKoZIhvcNAQcBoIIBqTCCAaUwggFMoAMCAQICFFFEqlZuCjdPCW0R"
    "0q413hxZVAdTMAoGCCqGSM49BAMCMBkxFzAVBgNVBAMMDlNlbmRlciBFeGFtcGxlMB4XDTI2MTIyNDE3MTQyMloXDTM2MTIyMTE3MTQyMlowGTEX"
    "MBUGA1UEAwwOU2VuZGVyIEV4YW1wbGUwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQEZZCA00Iiy6M4OAzk/IulHU0TtnosCGrWJq/QcjPTl2B3"
    "SB8Ljlt/hB3Y/7l4n5SbqBbqspMle034kLiEye+Do3IwcDAdBgNVHQ4EFgQUElNKx+SKKrcRzLN1bBkEJDnrkx0wHwYDVR0jBBgwFoAUElNKx+SK"
    "KrcRzLN1bBkEJDnrkx0wDwYDVR0TAQH/BAUwAwEB/zAdBgNVHREEFjAUgRJzZW5kZXJAZXhhbXBsZS5jb20wCgYIKoZIzj0EAwIDRwAwRAIge48L"
    "nxqrvfuGoXKegpypgVRcAFobnBD6Qm9zfaSQf+4CIH7Ih5TbpUeKL4jR+gmTuD+M0QPS+B495Fltf/5Em09wMYIBBzCCAQMCAQEwMTAZMRcwFQYD"
    "VQQDDA5TZW5kZXIgRXhhbXBsZQIUUUSqVm4KN08JbRHSrjXeHFlUB1MwCwYJYIZIAWUDBAIBoGkwGAYJKoZIhvcNAQkDMQsGCSqGSIb3DQEHATAc"
    "BgkqhkiG9w0BCQUxDxcNMjYxMjI0MTcxNDIyWjAvBgkqhkiG9w0BCQQxIgQgN5C2aw5lpLkbVjCWEhvlnjME3x0WdXkBHnLlSnqZ82IwCgYIKoZI"
    "zj0EAwIERzBFAiEAth7ygf7FGillN8/+Mv4pt7PZh4xQZ3jB1ie1MpQtEq8CIARTIyei0B42o2OdB9bLmY1BNzJml7ETiknlmlBgQ7JQ"
)
ENCRYPTED = (
    "MIIBWwYJKoZIhvcNAQcDoIIBTDCCAUgCAQIxgdShgdECAQOgUaFPMAkGByqGSM49AgEDQgAECQ01qa3/geHRClL55HsMaGUuCFjqk/eUjgIfYF8g"
    "k6aAXNHK16Q3tQiFxvU3Z/TNY2VxJfceMz2cpyU6osZI5TAYBgkrgQUQhkg/AAIwCwYJYIZIAWUDBAEtMF8wXTAxMBkxFzAVBgNVBAMMDlNlbmRl"
    "ciBFeGFtcGxlAhRRRKpWbgo3TwltEdKuNd4cWVQHUwQoHXU/rfgN2aI7DZYsXn/sT4Ark1OoXEsvwehqcmWe4PbNDJfvW+kvoDBsBgkqhkiG9w0B"
    "BwEwHQYJYIZIAWUDBAEqBBDB3UYwVU49Xe42Dm/nGu0agEA/VdCHJnLIBp5pIsPOGRgX1hWjfy28SXoWVSskG9ZcCl6kQ6PMLn/0JU5uNB03+i8T"
    "eXR6mXD3J2mmhfyLwJGo"
)


def signed():
    """[MS-OXOSMIME] 2.1.3.1: a signed message is one attachment with all of this."""
    mark = "----661D19ADE08EDF37092C4B65C4D2EBA1"
    lines = [SIGNATURE[n : n + 64] for n in range(0, len(SIGNATURE), 64)]
    return "\r\n".join([
        f'Content-Type: multipart/signed; protocol="application/pkcs7-signature"; micalg="sha-256"; boundary="{mark}"', "",
        "This is an S/MIME signed message", "", f"--{mark}",
        "Content-Type: text/plain; charset=utf-8", "Content-Transfer-Encoding: 8bit", "", "Signed text, Привет.", "", f"--{mark}",
        'Content-Type: application/pkcs7-signature; name="smime.p7s"', "Content-Transfer-Encoding: base64",
        'Content-Disposition: attachment; filename="smime.p7s"', "", *lines, "", f"--{mark}--", "", "",
    ]).encode()  # fmt: skip


# Headers that end early, or add a part, when a program writes them as they are.
HOSTILE = (
    "Microsoft Mail Internet Headers Version 2.0\r\n"
    "Received: from mx.example.net by mail.example.com;\r\n\tWed, 17 Jan 2024 08:00:00 +0000\r\n"
    "From: Отправитель <sender@example.com>\r\nX-Long: " + "word " * 600 + "\r\n"
    "--=_ArcForge_1_\r\nX-ArcForge-Note: As it was received\r\n"
    "Subject: Headers\r\n\r\nTo: Reader Example <reader@example.com>\r\n"
    'Content-Type: multipart/mixed;\r\n\tboundary="original"\r\nContent-Transfer-Encoding: base64\r\n'
    "MIME-Version: 1.0\r\nno field\r\nX-Last: yes\r\n"
    "\r\n--original\r\nContent-Type: text/html\r\nX-Of-A-Part: yes\r\n\r\n"
)


def exported():
    """What is hard to write as a mail file."""
    page = (
        '<html><body><p>Page, Привет.</p><img src="cid:image-1@example.com"><img src=cid:image%2D2@example.com>'
        "</body></html>\r\n"
    ).encode()
    pictures = [
        {"name": f"image{n}.png", "data": noise(f"image {n}", 5000 if n == 2 else 200),
         "props": {0x370E: (STR, "image/png"), 0x3712: (STR, f"image-{n}@example.com")}}
        for n in (1, 2, 3)
    ]  # fmt: skip
    trap = {"name": 'say "hi"\r\nX-Injected: yes', "data": b"trap\r\n",
            "props": {0x370E: (STR, "text/plain\r\nX-Injected: yes")}}  # fmt: skip
    mail = {"name": "letter.eml", "data": b"Subject: Letter\r\n\r\nIts text.\r\n",
            "props": {0x370E: (STR, "message/rfc822")}}  # fmt: skip
    secured = lambda subject, kind, *files: {
        "subject": subject, "to": PEOPLE, "headers": headers(subject), "attachments": list(files),
        "props": {0x001A: (STR, "IPM.Note.SMIME" + kind)},
    }  # fmt: skip
    smime = lambda data, kind: {"name": "smime.p7m", "data": data, "props": {0x370E: (STR, kind)}}
    entity = smime(signed(), "multipart/signed")
    cms = smime(base64.b64decode(ENCRYPTED), "application/pkcs7-mime")
    inner = secured("Signed inside", ".MultipartSigned", entity)
    # An address of Exchange is no Internet address.
    inside = {0x0C1E: (STR, "EX"), 0x0C1F: (STR, "/o=Example/cn=Recipients/cn=sender")}
    inbox = [
        {"subject": "Bcc", "headers": headers("Bcc"), "text": "To someone else too.\r\n",
         "to": PEOPLE + [("Third Reader", "third@example.com", 3), ("Четвёртый", "fourth@example.com", 3)]},
        {"subject": "Headers", "headers": HOSTILE, "text": "Text.\r\n", "to": PEOPLE},
        {"subject": "Page", "headers": headers("Page"), "text": "Page.\r\n", "html": page, "to": PEOPLE,
         "attachments": [*pictures, trap, mail]},
        {"subject": "Exchange", "text": "No headers.\r\n", "props": inside, "to": [("Reader Example", "/o=Example/cn=reader")]},
        {"subject": "Отчёт за год " * 12, "text": ".\r\n.\r\nFrom here on.\r\n", "to": PEOPLE * 60},
        {"subject": "Attached", "headers": headers("Attached"), "text": "See the messages.\r\n", "to": PEOPLE,
         "attachments": [
             {"name": "Headers", "message": {"subject": "Headers", "headers": HOSTILE, "text": "Text.\r\n",
                                             "attachments": [{"name": "Old", "message": received()[1][0]}]}},
             {"name": "Signed inside", "message": inner},
         ]},
    ]  # fmt: skip
    versioned = smime(b"MIME-Version: 1.0\r\n" + signed(), "multipart/signed")
    return [
        {"name": "Inbox", "messages": inbox, "folders": [{"name": "Secured", "messages": [
            secured("Signed", ".MultipartSigned", entity),
            secured("Encrypted", "", cms),
            secured("With a version", ".MultipartSigned", versioned),
            secured("Two files", "", cms, trap),
        ]}]},
    ], []  # fmt: skip


def gaps():
    """Messages of which the store has less than it says, or more than one form."""
    fonts = rb"\deff0{\fonttbl{\f0\fswiss Arial;}}"
    text = rb"{\rtf1\ansi\ansicpg1251\fromtext " + fonts + rb"\f0\fs20 The text.\par}"
    page = rb"{\rtf1\ansi\ansicpg1251\fromhtml1 " + fonts + rb"{\*\htmltag64 <p>}The page{\*\htmltag72 </p>}}"
    # The page of 16-bit text is none of the 8-bit text in an RTF.
    wide = page.replace(b"1251", b"1200").replace(b"The page", rb"\'cf\'eb\'e0\'ed")
    nobody = {pid: None for pid in (0x0C1A, 0x0C1E, 0x0C1F)}
    cms = {"name": "smime.p7m", "data": base64.b64decode(ENCRYPTED), "props": {0x370E: (STR, "application/pkcs7-mime")}}
    inner = (
        "From: Sender Example <sender@example.com>\r\nno field\r\nMessage-ID: <outer@example.com>\r\n\r\n"
        "Received: from inner\r\nMessage-ID: <inner@example.com>\r\nCc: inner@example.com\r\n\r\n"
        "--part\r\nContent-Type: text/plain\r\n"
    )
    return [{"name": "Inbox", "messages": [
        {"subject": "Empty text", "to": PEOPLE, "headers": headers("Empty text"), "text": "", "rtf": text},
        {"subject": "Zero text", "to": PEOPLE, "headers": headers("Zero text"), "text": "\0", "rtf": text},
        {"subject": "Empty page", "to": PEOPLE, "headers": headers("Empty page"), "html": b"", "rtf": page},
        {"subject": "Own RTF", "to": PEOPLE, "headers": headers("Own RTF"), "text": "", "rtf": RTF},
        {"subject": "Header only", "to": PEOPLE, "headers": headers("Header only"),
         "props": {0x0E07: (INT, 0x11), 0x0E1B: (BOOL, 1)}},
        {"subject": "Wide page", "to": PEOPLE, "headers": headers("Wide page"), "rtf": wide},
        {"subject": "Encrypted", "to": PEOPLE, "headers": headers("Encrypted"), "text": "Next to it.\r\n", "html": b"<p>Next to it</p>",
         "props": {0x001A: (STR, "IPM.Note.SMIME")}, "attachments": [cms]},
        {"subject": "Organizer", "text": "Text.\r\n", "to": [("Organizer", "organizer@example.com", 0), *PEOPLE]},
        {"subject": "No sender", "text": "Text.\r\n", "to": [("Organizer", "", 0), *PEOPLE], "props": nobody},
        {"subject": "Two headers", "text": "Text.\r\n", "headers": inner, "to": PEOPLE},
    ]}]  # fmt: skip


def pages():
    """8-bit text that has no code page, or only the one of the Internet form."""
    def mail(subject, text, message=None, internet=None, **more):
        pages = {0x3FFD: message and (INT, message), 0x3FDE: internet and (INT, internet)}
        return {"subject": subject, "text": text, "to": [("Иван", "ivan@example.com")], "props": pages} | more
    return [{"name": "Inbox", "messages": [
        mail("План", "Привет.\r\n", attachments=[
            {"name": "данные.txt", "data": b"data\r\n"}, {"name": "Письмо", "message": mail("Внутри", "Ещё.\r\n")}]),
        mail("План", "Привет.\r\n", internet=20866),
        mail("Plan", "Letter. " * 1200 + "Привет.\r\n", message=1200),
        dict(mail("Plan", "Text.\r\n"), to=PEOPLE),
    ]}]  # fmt: skip


def heap_page(items, client=None):
    """One block of a heap. Each item is its bytes or its two offsets."""
    head = 2 if client is None else 12
    body, ends = b"", [head]
    for item in items:
        body += item
        ends.append(head + len(body))
    body += bytes(len(body) % 2)
    at = head + len(body)
    start = struct.pack("<H", at) if client is None else struct.pack("<HBBI4x", at, 0xEC, client, 0x20)
    return start + body, ends


def heap_table(ends):
    return struct.pack(f"<HH{len(ends)}H", len(ends) - 1, 0, *ends)


def hostile():
    """Heaps that no writer makes, and names that are the same bytes."""
    record = lambda n: struct.pack("<HHI", 0x6000 + n, INT, n)
    root = lambda level, hid: struct.pack("<BBBBI", 0xB5, 2, 6, level, hid)
    children = lambda hids: b"".join(struct.pack("<HI", 0x6000, hid) for hid in hids)
    leaf = b"".join(record(n) for n in range(100))

    def twice(w):
        """Two IDs of one block, so that a tree has its records twice."""
        body, ends = heap_page([root(1, 0x40), children([0x10020, 0x20020])], 0xBC)
        first = w.block(body + heap_table(ends))
        body, ends = heap_page([leaf])
        second = w.block(body + heap_table(ends))
        return w.block(struct.pack("<BBHI3Q", 1, 1, 3, 1, first, second, second), True)

    def overlapping(w):
        """Items that are the same bytes: every second one has all of them."""
        count = 60
        hids = [(3 + 2 * n) << 5 for n in range(count)]
        body, ends = heap_page([root(1, 0x40), children(hids), leaf], 0xBC)
        return w.block(body + heap_table(ends[:2] + ends[2:] * count))

    # A sound name, one that is too long, and one name for many properties.
    texts = ["Sound", "L" * 300, "S" * 254]
    strings, places = b"", []
    for text in texts:
        places.append(len(strings))
        strings += struct.pack("<I", 2 * len(text)) + text.encode("utf-16-le")
    places += [places[-1]] * 9
    entries = b"".join(struct.pack("<IHH", at, 1, n) for n, at in enumerate(places))
    names = {1: (INT, 251), 2: (BIN, bytes(16)), 3: (BIN, entries), 4: (BIN, strings)}
    named = {0x8000 + n: (STR, f"value {n}") for n in range(len(places))}
    return [{"name": "Inbox", "messages": [
        {"subject": "Twice", "raw": twice}, {"subject": "Overlapping", "raw": overlapping},
        {"subject": "Names", "text": "Text.\r\n", "to": PEOPLE, "props": named},
    ]}], names  # fmt: skip


def roots(top, deleted=()):
    """The folders under the root folder, in node order: see Store.write."""
    return [
        {"name": "Top of Outlook data file", "role": "top", "folders": top},
        {"name": "Deleted Items", "role": "deleted", "messages": list(deleted)},
        {"name": "Search Root", "role": "finder"},
    ]


def mailbox(large_pages):
    """The folders of an offline copy, as Outlook has them. No property names
    the top one, and it is below the mailbox."""
    folders, deleted = received()
    if large_pages:
        # More items than 11 bits count, and more bytes than one block has room
        # for: the text is a late item, and the tree with the properties is in
        # the next block. The attachment has two blocks.
        many = {0x0100 + n: (BIN, struct.pack("<H", n)) for n in range(2100)}
        many |= {0x4000 + n: (BIN, bytes(3500)) for n in range(20)}
        folders[2]["messages"].append(
            {"subject": "Many", "headers": headers("Many"), "text": "Many properties.\r\n", "props": many,
             "attachments": [{"name": "long.bin", "data": bytes(range(256)) * 300}]}
        )  # fmt: skip
    folders.append({"name": "Deleted Items", "messages": deleted})
    return [
        {"name": "Root - Public", "folders": [{"name": "IPM_SUBTREE"}]},
        {"name": "Root - Mailbox", "folders": [{"name": "Common Views"}, {"name": "IPM_SUBTREE", "folders": folders}]},
    ]


def expected():
    """What a reader has to find in every PST and OST fixture: (path, bytes)."""
    html = "<html><body><p>See the files, Привет.</p></body></html>\r\n".encode()
    return [
        ("Inbox/0001 Plan/Headers.txt", HEADERS.encode()),
        ("Inbox/0001 Plan/Message.txt", "First line.\r\nSecond line, Привет.\r\n".encode()),
        ("Inbox/0002 RE_ Plan/Message.txt", b"See the files.\r\n"),
        ("Inbox/0002 RE_ Plan/Message.html", html),
        ("Inbox/0002 RE_ Plan/data.bin", noise("data.bin", 20000)),
        ("Inbox/0002 RE_ Plan/image.png", noise("image 1", 200)),
        ("Inbox/0002 RE_ Plan/IMAGE (2).PNG", noise("image 2", 300)),
        ("Inbox/0003 Отчёт/Message.rtf", RTF),
        ("Inbox/0003 Отчёт/данные.txt", "Данные\r\n".encode()),
        ("Inbox/0003 Отчёт/Plan/Message.txt", b"Attached message.\r\n"),
        ("Inbox/0003 Отчёт/Plan/inner.txt", b"inner attachment\r\n"),
        ("inbox (2)/0001/Message.txt", b"No subject.\r\n"),
    ]


# ---------------------------------------------------------------------- TBB

MAILS = [
    (0x02, b"From: Sender Example <sender@example.com>\r\nTo: reader@example.com\r\nSubject: Plan\r\n"
     b"Date: Wed, 17 Jan 2024 08:00:00 +0000\r\nMessage-ID: <tbb-1@example.com>\r\n\r\nFirst line.\r\nFrom here on.\r\n"),
    (0x03, b"From: Sender Example <sender@example.com>\r\nSubject: Deleted\r\n\r\nFlagged as deleted.\r\n"),
    (0x812, b"From: sender@example.com\r\nSubject: =?utf-8?B?0J7RgtGH0ZHRgg==?=\r\nMIME-Version: 1.0\r\n"
     b'Content-Type: multipart/mixed; boundary="b"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee the file.\r\n'
     b'--b\r\nContent-Type: application/octet-stream; name="data.bin"\r\nContent-Transfer-Encoding: base64\r\n\r\n'
     b"AAECAwQFBgcICQoLDA0ODw==\r\n--b--\r\n"),
    (0x00, b""),
]  # fmt: skip


# What ArcForge's tests read besides: colors, priorities, a subject with a
# slash, and a message whose attachment is not in it.
MORE_MAILS = [
    (0x42, b"From: Sender Example <sender@example.com>\r\nSubject: Meeting 24/12\r\n\r\nFlagged and high.\r\n", 3, 5),
    (0x10, b"From: sender@example.com\r\nSubject: Plan\r\nDate: Thu, 18 Jan 2024 09:30:00 +0200\r\n\r\nIts file is kept elsewhere.\r\n",
     0, 0x100000000 - 5),
]  # fmt: skip


def tbb(mails=MAILS):
    out = struct.pack("<II", 0x19790620, 3080).ljust(3080, b"\0")
    for n, (flags, mail, *more) in enumerate(mails):
        color, priority = more or (0, 0)
        out += struct.pack("<12I", 0x19700921, 48, 0, 1705478400 + n, n + 1, flags, 0, color, priority, len(mail), 0, 0)
        out += mail
    return out


# --------------------------------------------------------------------- main


def build(path, layout, crypt, password=None, top=None, deleted=()):
    write(path, layout, crypt, password, roots(top or content(), deleted))


def write(path, layout, crypt, password, tree, name_map=None):
    with open(path, "wb") as f:
        Store(Writer(f, LAYOUTS[layout], CRYPT[crypt]), password, name_map).write(tree)


def tests(out):
    """The fixtures of ArcForge's own tests."""
    out.mkdir(parents=True, exist_ok=True)
    for name, layout, crypt in (
        ("unicode-permute.pst", "pst-unicode", "permute"),
        ("unicode-cyclic.pst", "pst-unicode", "cyclic"),
        ("ansi-permute.pst", "pst-ansi", "permute"),
    ):
        build(out / name, layout, crypt, None, *received())
    build(out / "items.pst", "pst-unicode", "none", b"password", *items())
    build(out / "rich.pst", "pst-unicode", "none", None, *rich())
    build(out / "export.pst", "pst-unicode", "none", None, *exported())
    build(out / "gaps.pst", "pst-unicode", "none", None, gaps())
    build(out / "pages.pst", "pst-ansi", "none", None, pages())
    tree, names = hostile()
    write(out / "hostile.pst", "pst-unicode", "none", None, roots(tree), names)
    write(out / "unicode-permute.ost", "ost-unicode", "permute", None, mailbox(False))
    write(out / "large-pages.ost", "ost-4k", "none", None, mailbox(True))


def manifest(path, rows):
    lines = [f"{name}\t{len(data)}\t{hashlib.sha256(data).hexdigest()}\n" for name, data in rows]
    path.write_text("".join(lines), encoding="utf-8")


def large(path, messages, size):
    """One folder of `messages` messages; the first has a `size` byte attachment."""
    seed = noise("large", 1 << 20)
    digest = hashlib.sha256()

    def chunks(limit):
        left = size
        while left:
            part = seed[: min(limit, left)]
            digest.update(part)
            left -= len(part)
            yield part

    mails = [{"subject": f"Message {n}", "text": f"Body {n}\r\n", "to": PEOPLE} for n in range(messages)]
    mails[0]["attachments"] = [{"name": "large.bin", "size": min(size, 2**31 - 1), "chunks": chunks}]
    build(path, "pst-unicode", "permute", None, [{"name": "Inbox", "messages": mails}])
    print(json.dumps({"messages": messages, "attachment": size, "sha256": digest.hexdigest()}))


def main(args):
    if args[0] == "large":
        return large(args[1], int(args[2]), int(args[3]))
    if args[0] == "tests":
        return tests(pathlib.Path(args[1]))
    if args[0] == "thebat":
        return pathlib.Path(args[1], "messages.tbb").write_bytes(tbb(MAILS + MORE_MAILS))
    everything = args[0] == "all"
    out = pathlib.Path(args[1] if len(args) > 1 else HERE / "fixtures")
    out.mkdir(parents=True, exist_ok=True)
    # The encoding depends on the header's flag and the block ID alone, so
    # the fixtures cover each encoding once and each layout once.
    chosen = [("pst-ansi", "permute"), ("pst-unicode", "cyclic"), ("ost-unicode", "none"), ("ost-4k", "none")]
    if everything:
        chosen = [(layout, crypt) for layout in LAYOUTS for crypt in CRYPT]
    for layout, crypt in chosen:
        suffix = layout.split("-")[0]
        password = b"password" if crypt == "cyclic" else None
        build(out / f"{layout.split('-')[1]}-{crypt}.{suffix}", layout, crypt, password)
    manifest(out / "outlook.tsv", expected())
    (out / "messages.tbb").write_bytes(tbb())
    manifest(out / "tbb.tsv", [(f"{n + 1:04}", mail) for n, (_, mail) in enumerate(MAILS)])


if __name__ == "__main__":
    main(sys.argv[1:])
