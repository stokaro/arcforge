"""Record the XIM traffic between X clients and the input method server.

Usage: linux_xim_record.py OUTPUT.jsonl [NAME=WINDOW ...]

It uses the X RECORD extension on $DISPLAY, so the recorded clients run
unchanged. One JSON line is written per key event on the device and per
XIM message sent in a ClientMessage or a property, decoded far enough to
show forwarded keys, commits and preedit draws. Each NAME=WINDOW argument
labels the client that owns WINDOW; the IBus XIM server is labeled
ibus-x11. SIGTERM stops the recording.
"""

import json
import os
from pathlib import Path
import signal
import struct
import sys

from Xlib import X, display
from Xlib.ext import record


MESSAGES = {
    1: "CONNECT", 2: "CONNECT_REPLY", 3: "DISCONNECT", 4: "DISCONNECT_REPLY", 20: "ERROR",
    30: "OPEN", 31: "OPEN_REPLY", 32: "CLOSE", 33: "CLOSE_REPLY", 34: "REGISTER_TRIGGERKEYS",
    35: "TRIGGER_NOTIFY", 36: "TRIGGER_NOTIFY_REPLY", 37: "SET_EVENT_MASK", 38: "ENCODING_NEGOTIATION",
    39: "ENCODING_NEGOTIATION_REPLY", 40: "QUERY_EXTENSION", 41: "QUERY_EXTENSION_REPLY",
    42: "SET_IM_VALUES", 43: "SET_IM_VALUES_REPLY", 44: "GET_IM_VALUES", 45: "GET_IM_VALUES_REPLY",
    50: "CREATE_IC", 51: "CREATE_IC_REPLY", 52: "DESTROY_IC", 53: "DESTROY_IC_REPLY",
    54: "SET_IC_VALUES", 55: "SET_IC_VALUES_REPLY", 56: "GET_IC_VALUES", 57: "GET_IC_VALUES_REPLY",
    58: "SET_IC_FOCUS", 59: "UNSET_IC_FOCUS", 60: "FORWARD_EVENT", 61: "SYNC", 62: "SYNC_REPLY",
    63: "COMMIT", 64: "RESET_IC", 65: "RESET_IC_REPLY", 70: "GEOMETRY", 71: "STR_CONVERSION",
    72: "STR_CONVERSION_REPLY", 73: "PREEDIT_START", 74: "PREEDIT_START_REPLY", 75: "PREEDIT_DRAW",
    76: "PREEDIT_CARET", 77: "PREEDIT_CARET_REPLY", 78: "PREEDIT_DONE", 79: "STATUS_START",
    80: "STATUS_DRAW", 81: "STATUS_DONE", 82: "PREEDITSTATE",
}
EVENTS = {2: "KeyPress", 3: "KeyRelease"}


def compound_text(raw):
    """Decode the COMPOUND_TEXT that IBus sends, as far as it is needed here."""
    text, lower, upper, index = [], "ascii", "latin-1", 0
    while index < len(raw):
        if raw.startswith(b"\x1b%G", index):
            end = raw.find(b"\x1b%@", index + 3)
            end = len(raw) if end < 0 else end
            text.append(raw[index + 3:end].decode("utf-8", "replace"))
            index = end + 3
        elif raw.startswith(b"\x1b$(B", index):
            lower, index = "jis", index + 4
        elif raw.startswith(b"\x1b$)B", index):
            upper, index = "euc-jp", index + 4
        elif raw.startswith(b"\x1b-A", index):
            upper, index = "latin-1", index + 3
        elif raw.startswith(b"\x1b(B", index):
            lower, index = "ascii", index + 3
        elif 0x21 <= raw[index] <= 0x7E and lower == "jis":
            text.append(bytes(byte | 0x80 for byte in raw[index:index + 2]).decode("euc-jp", "replace"))
            index += 2
        elif raw[index] >= 0xA0 and upper == "euc-jp":
            text.append(raw[index:index + 2].decode("euc-jp", "replace"))
            index += 2
        else:
            text.append(chr(raw[index]))
            index += 1
    return "".join(text)


def xim_message(raw):
    if len(raw) < 4:
        return None
    major, minor, units = raw[0], raw[1], struct.unpack_from("<H", raw, 2)[0]
    body = raw[4:4 + 4 * units]
    item = {"xim": MESSAGES.get(major, str(major))}
    if minor:
        item["minor"] = minor
    try:
        if major == 60:
            _, context, flag, _ = struct.unpack_from("<HHHH", body)
            event = body[8:40]
            item.update(ic=context, flag=flag, event=EVENTS.get(event[0] & 0x7F, event[0] & 0x7F),
                        keycode=event[1], state=struct.unpack_from("<H", event, 28)[0])
        elif major == 63:
            _, context, flag = struct.unpack_from("<HHH", body)
            item.update(ic=context, flag=flag)
            offset = 6
            if flag & 4:
                item["keysym"] = f"{struct.unpack_from('<I', body, 8)[0]:#x}"
                offset = 12
            if flag & 2:
                size = struct.unpack_from("<H", body, offset)[0]
                value = body[offset + 2:offset + 2 + size]
                item.update(text=compound_text(value), text_hex=value.hex())
        elif major == 75:
            _, context, caret, first, length, status, size = struct.unpack_from("<HHiiiIH", body)
            value = body[22:22 + size]
            item.update(ic=context, caret=caret, chg_first=first, chg_length=length, status=status,
                        text=compound_text(value))
        elif major >= 50 and len(body) >= 4:
            item["ic"] = struct.unpack_from("<HH", body)[1]
    except struct.error:
        item["raw"] = raw.hex()
    return item


def main():
    output = Path(sys.argv[1]).open("a", encoding="utf-8", buffering=1)

    def write(item):
        output.write(json.dumps(item, ensure_ascii=False) + "\n")

    signal.signal(signal.SIGTERM, lambda *_: (output.flush(), os._exit(0)))
    control = display.Display()
    if not control.has_extension("RECORD"):
        write({"error": "the X server has no RECORD extension"})
        return
    mask = control.display.info.resource_id_mask
    labels = {}
    for argument in sys.argv[2:]:
        name, window = argument.split("=", 1)
        labels[int(window, 0) & ~mask] = name
    owner = control.get_selection_owner(control.intern_atom("@server=ibus"))
    owner = getattr(owner, "id", owner)
    if owner:
        labels[owner & ~mask] = "ibus-x11"
    atoms = {}

    def atom(value):
        if value not in atoms:
            try:
                atoms[value] = control.get_atom_name(value)
            except Exception:
                atoms[value] = str(value)
        return atoms[value]

    def label(value):
        base = value & ~mask
        return labels.get(base, f"{base:#x}")

    pending, chunks = {}, {}

    def request(time, client, opcode, data):
        if opcode == 18 and len(data) >= 24:
            mode = data[1]
            window, prop = struct.unpack_from("<II", data, 4)
            size = struct.unpack_from("<I", data, 20)[0]
            if data[16] == 8 and atom(prop).startswith(("_client", "_server")):
                buffer = pending.setdefault((window, prop), bytearray())
                if mode == X.PropModeReplace:
                    buffer.clear()
                buffer += data[24:24 + size]
        elif opcode == 25 and len(data) >= 44:
            event = data[12:44]
            if event[0] & 0x7F != 33:
                return
            form = event[1]
            window, kind = struct.unpack_from("<II", event, 4)
            name = atom(kind)
            if not name.startswith("_XIM"):
                return
            line = {"t": time, "from": client, "to": label(window)}
            if name == "_XIM_XCONNECT":
                write({**line, "xim": "XCONNECT"})
                return
            if form == 8:
                buffer = chunks.setdefault((client, window), bytearray())
                buffer += event[12:32]
                if name == "_XIM_MOREDATA":
                    return
                raw = bytes(buffer)
                buffer.clear()
            elif form == 32:
                size, prop = struct.unpack_from("<II", event, 12)
                buffer = pending.get((window, prop), bytearray())
                raw = bytes(buffer[:size])
                del buffer[:size]
            else:
                return
            message = xim_message(raw)
            if message:
                write({**line, **message})

    def callback(reply):
        if reply.category == record.StartOfData:
            write({"ready": True, "labels": {f"{key:#x}": value for key, value in labels.items()}})
            return
        data = bytes(reply.data)
        if reply.category == record.FromServer:
            for index in range(0, len(data) - 31, 32):
                kind = data[index] & 0x7F
                if kind in EVENTS:
                    write({"t": reply.server_time, "from": "device", "key": EVENTS[kind], "keycode": data[index + 1]})
        elif reply.category == record.FromClient:
            client = label(reply.id_base)
            index = 0
            while index + 4 <= len(data):
                size = struct.unpack_from("<H", data, index + 2)[0] * 4
                if size == 0:
                    break
                request(reply.server_time, client, data[index], data[index:index + size])
                index += size

    recorder = display.Display()
    context = recorder.record_create_context(0, [record.AllClients], [{
        "core_requests": (18, 25), "core_replies": (0, 0),
        "ext_requests": (0, 0, 0, 0), "ext_replies": (0, 0, 0, 0), "delivered_events": (0, 0),
        "device_events": (X.KeyPress, X.KeyRelease), "errors": (0, 0),
        "client_started": False, "client_died": False,
    }])
    recorder.record_enable_context(context, callback)


if __name__ == "__main__":
    main()
