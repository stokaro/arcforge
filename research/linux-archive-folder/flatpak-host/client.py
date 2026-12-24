#!/usr/bin/python3
"""The sandboxed side of the host service study (#902). It runs inside a
Flatpak and prints one JSON object per step. Not product code."""
import argparse, json, os, shutil, socket, subprocess, sys, time

from gi.repository import Gio, GLib

NAME = "com.stokaro.ArcForgeFolders1"
PATH = "/com/stokaro/ArcForgeFolders1"
PORTAL = "org.freedesktop.portal.Desktop"
DOCUMENTS = "org.freedesktop.portal.Documents"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def say(**fields):
    print(json.dumps(fields, ensure_ascii=False), flush=True)


def call(name, path, interface, method, args=None, fds=None, timeout=5000):
    """Return the reply, or the D-Bus error name and message."""
    try:
        reply, _ = bus.call_with_unix_fd_list_sync(
            name, path, interface, method, args, None, 0, timeout,
            Gio.UnixFDList.new_from_array(fds) if fds else None, None)
        return {"ok": reply.unpack()}
    except GLib.Error as error:
        name = Gio.DBusError.get_remote_error(error) or error.domain
        Gio.DBusError.strip_remote_error(error)
        return {"error": name, "message": error.message}


def hello(timeout=5000):
    return call(NAME, PATH, NAME, "Hello", timeout=timeout)


def revision(path):
    """The listing revision that ArcForge shows for this file."""
    out = subprocess.run(["afc", "list", "--json", path], capture_output=True, text=True)
    text = out.stdout or out.stderr
    data = json.loads(text)["data"]
    return data.get("metadata_revision") or data.get("archive", {}).get("metadata_revision")


def choose(title):
    """Ask the desktop's file chooser portal for one archive."""
    loop, answer = GLib.MainLoop(), {}
    token = "arcforge%d" % os.getpid()
    sender = bus.get_unique_name()[1:].replace(".", "_")
    request = "/org/freedesktop/portal/desktop/request/%s/%s" % (sender, token)

    def response(_bus, _sender, _path, _interface, _signal, args):
        answer["code"], answer["results"] = args.unpack()
        loop.quit()

    bus.signal_subscribe(PORTAL, "org.freedesktop.portal.Request", "Response", request,
                         None, 0, response)
    options = {"handle_token": GLib.Variant("s", token)}
    say(step="choose", request=call(PORTAL, "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser", "OpenFile",
        GLib.Variant("(ssa{sv})", ("", title, options))))
    GLib.timeout_add_seconds(120, loop.quit)
    loop.run()
    uris = answer.get("results", {}).get("uris", [])
    say(step="chosen", code=answer.get("code"), uris=uris)
    return Gio.File.new_for_uri(uris[0]).get_path() if uris else None


def descriptor(path, flags):
    """A real file, or one of the things a hostile caller could send."""
    if path == "memfd":
        return os.memfd_create("archive")
    if path == "socket":
        return socket.socket(socket.AF_UNIX).detach()
    return os.open(path, flags | os.O_CLOEXEC | os.O_NONBLOCK)


def open_folder(path, token, wanted, flags=os.O_RDONLY, timeout=120000):
    # The descriptor list closes it.
    fd = descriptor(path, flags)
    return call(NAME, PATH, NAME, "Open", GLib.Variant("(shs)", (token, 0, wanted)), [fd], timeout)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["names", "hello", "choose", "open", "cancel", "vanish",
                                           "close", "uri", "stat", "copy"])
    parser.add_argument("--file")
    parser.add_argument("--token", default="t1")
    parser.add_argument("--revision")
    parser.add_argument("--flags", type=int, default=os.O_RDONLY)
    parser.add_argument("--after", type=float, default=1.0)
    args = parser.parse_args()
    path = args.file
    if args.action == "names":
        for method in ("ListNames", "ListActivatableNames"):
            names = call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", method)["ok"][0]
            say(step=method, names=[n for n in names if not n.startswith(":")])
        return
    if args.action == "hello":
        start = time.monotonic()
        say(step="hello", reply=hello(), seconds=round(time.monotonic() - start, 2))
        return
    if args.action == "close":
        say(step="close", reply=call(NAME, PATH, NAME, "Close", GLib.Variant("(s)", (args.token,))))
        return
    if args.action == "copy":
        # An archive in the package's own data folder, never chosen by the user.
        own = os.path.join(GLib.get_user_data_dir(), "own.zip")
        shutil.copyfile(path, own)
        os.path.exists(own + ".fifo") or os.mkfifo(own + ".fifo")
        say(step="copied", path=own)
        return
    if path is None:
        path = choose("Choose an archive")
        if path is None:
            return
    if args.action == "choose":
        say(step="path", path=path)
        return
    if args.action == "stat":
        s = os.stat(path)
        say(step="stat", path=path, dev=s.st_dev, ino=s.st_ino, size=s.st_size, mtime=s.st_mtime_ns,
            links=s.st_nlink, mode=oct(s.st_mode))
        return
    if args.action == "uri":
        fd = os.open(path, os.O_RDONLY | os.O_CLOEXEC)
        options = {"ask": GLib.Variant("b", True)}
        say(step="open-uri", reply=call(PORTAL, "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.OpenURI", "OpenFile",
            GLib.Variant("(sha{sv})", ("", 0, options)), [fd]))
        time.sleep(args.after)
        return
    wanted = args.revision if args.revision is not None else revision(path)
    say(step="request", path=path, revision=wanted)
    if args.action == "open":
        say(step="open", reply=open_folder(path, args.token, wanted, args.flags))
        return
    # Send the request without waiting, then cancel it or leave the bus.
    fd = os.open(path, os.O_RDONLY | os.O_CLOEXEC)
    loop = GLib.MainLoop()

    def done(connection, result):
        try:
            reply, _ = connection.call_with_unix_fd_list_finish(result)
            say(step="open", reply={"ok": reply.unpack()})
        except GLib.Error as error:
            say(step="open", reply={"error": error.message})
        loop.quit()

    bus.call_with_unix_fd_list(NAME, PATH, NAME, "Open", GLib.Variant("(shs)", (args.token, 0, wanted)),
                               None, 0, 60000, Gio.UnixFDList.new_from_array([fd]), None, done)
    bus.flush_sync()

    def act():
        if args.action == "vanish":
            say(step="vanish")
            os._exit(0)
        say(step="cancel", reply=call(NAME, PATH, NAME, "Close", GLib.Variant("(s)", (args.token,))))
        return False

    GLib.timeout_add(int(args.after * 1000), act)
    loop.run()


if __name__ == "__main__":
    sys.exit(main())
