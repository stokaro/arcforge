#!/usr/bin/python3
"""The smaller design of the host service study (#902): the host only mounts.

    broker.py host      own the bus name, mount one empty folder on request
                        and hand the FUSE descriptor to the caller
    broker.py sandbox   ask for it and serve one file from inside the Flatpak

The host needs no archive reader then. The sandbox answers every read of
the host's programs. It has no /dev/fuse of its own. Not product code: the
host side skips the caller checks that service.py shows."""
import errno, os, signal, socket, stat, struct, subprocess, sys

from gi.repository import Gio, GLib

NAME = "com.stokaro.ArcForgeFolders1"
PATH = "/" + NAME.replace(".", "/")
XML = """<node><interface name="%s"><method name="Mount">
<arg type="h" direction="out"/><arg type="s" direction="out"/></method></interface></node>""" % NAME
TEXT = b"Served from the sandbox\n"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def mount():
    folder = os.path.join(os.environ["XDG_RUNTIME_DIR"], "broker-902")
    os.makedirs(folder, mode=0o700, exist_ok=True)
    ours, theirs = socket.socketpair()
    subprocess.run(["fusermount3", "-o", "ro,nosuid,nodev,noexec,fsname=broker,subtype=broker902", "--", folder],
                   env=dict(os.environ, _FUSE_COMMFD=str(theirs.fileno())), pass_fds=[theirs.fileno()], check=True)
    _, fds, _, _ = socket.recv_fds(ours, 1, 1)
    return fds[0], folder


def host():
    def handle(_bus, _sender, _path, _interface, _method, _args, invocation):
        fd, folder = mount()
        print("mounted", folder, flush=True)
        invocation.return_value_with_unix_fd_list(
            GLib.Variant("(hs)", (0, folder)), Gio.UnixFDList.new_from_array([fd]))
    bus.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], handle, None, None)
    Gio.bus_own_name_on_connection(bus, NAME, 0, None, None)
    GLib.MainLoop().run()


def attributes(inode):
    folder = inode == 1
    return struct.pack("<QQQQQQIIIIIIIIII", inode, 0 if folder else len(TEXT), 1, 0, 0, 0, 0, 0, 0,
                       (stat.S_IFDIR | 0o500) if folder else (stat.S_IFREG | 0o400), 1,
                       os.getuid(), os.getgid(), 0, 4096, 0)


def entries():
    out = b""
    for inode, name, kind in ((1, b".", 4), (1, b"..", 4), (2, b"Notes.txt", 8)):
        out += struct.pack("<QQII", inode, len(out) + 1, len(name), kind) + name + bytes(-len(name) % 8)
    return out


def sandbox():
    reply, fds = bus.call_with_unix_fd_list_sync(NAME, PATH, NAME, "Mount", None, None, 0, 5000, None, None)
    fd = fds.get(0)
    print("serving", reply.unpack()[1], "dev/fuse visible:", os.path.exists("/dev/fuse"), flush=True)
    while True:
        try:
            request = os.read(fd, 1 << 18)
        except OSError as error:
            sys.exit("the folder is gone: " + error.strerror)
        _, opcode, unique, node, *_ = struct.unpack_from("<IIQQIIII", request)
        body, error, data = request[40:], 0, b""
        if opcode in (2, 42, 36):
            continue
        if opcode == 26:
            major, minor, ahead, _ = struct.unpack_from("<IIII", body)
            data = struct.pack("<IIIIHHIIHHI28x", 7, min(minor, 31), ahead, 0, 12, 9, 4096, 1, 0, 0, 0)
        elif opcode == 3:
            data = struct.pack("<QII", 1, 0, 0) + attributes(node)
        elif opcode == 1:
            if node == 1 and body == b"Notes.txt\0":
                data = struct.pack("<QQQQII", 2, 0, 1, 1, 0, 0) + attributes(2)
            else:
                error = errno.ENOENT
        elif opcode in (14, 27):
            data = struct.pack("<QII", 0, 0, 0)
        elif opcode in (15, 28):
            _, offset, size = struct.unpack_from("<QQI", body)
            data = (TEXT if opcode == 15 else entries())[offset:offset + size]
            if opcode == 28 and offset:
                data = b""
        elif opcode not in (18, 29, 25):
            error = errno.ENOSYS
        os.write(fd, struct.pack("<IiQ", 16 + len(data), -error, unique) + data)


signal.signal(signal.SIGINT, signal.SIG_DFL)
{"host": host, "sandbox": sandbox}[sys.argv[1]]()
