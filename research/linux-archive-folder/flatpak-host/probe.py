#!/usr/bin/python3
"""Print what a host service sees of a sandboxed caller and its descriptor
(#902). It takes the bus name of the prototype and mounts nothing."""
import configparser, fcntl, json, os, sys, threading, time

from gi.repository import Gio, GLib

NAME = "com.stokaro.ArcForgeFolders1"
XML = """<node><interface name="%s">
<method name="Hello"><arg type="u" direction="out"/><arg type="s" direction="out"/></method>
<method name="Open"><arg type="s" direction="in"/><arg type="h" direction="in"/>
<arg type="s" direction="in"/><arg type="u" direction="out"/></method>
</interface></node>""" % NAME
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
DOC = os.path.join(os.environ["XDG_RUNTIME_DIR"], "doc")


def say(**fields):
    print(json.dumps(fields, ensure_ascii=False), flush=True)


def ask(name, path, interface, method, args=None):
    try:
        return bus.call_sync(name, path, interface, method, args, None, 0, 5000, None).unpack()
    except GLib.Error as error:
        return error.message


def facts(stat):
    return {"dev": stat.st_dev, "ino": stat.st_ino, "size": stat.st_size,
            "mtime": stat.st_mtime_ns, "ctime": stat.st_ctime_ns, "links": stat.st_nlink,
            "mode": oct(stat.st_mode)}


def attempt(action):
    try:
        return action()
    except OSError as error:
        return error.strerror


def caller(sender):
    creds = ask("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "GetConnectionCredentials",
                GLib.Variant("(s)", (sender,)))[0]
    pid = creds["ProcessID"]
    root = "/proc/%d/root" % pid
    info = attempt(lambda: open(root + "/.flatpak-info").read())
    config = configparser.ConfigParser(strict=False, interpolation=None)
    config.read_string(info if info.startswith("[") else "")
    say(step="caller", fields=sorted(creds), exe=attempt(lambda: os.readlink("/proc/%d/exe" % pid)),
        comm=attempt(lambda: open("/proc/%d/comm" % pid).read().strip()),
        app=config.get("Application", "name", fallback=None),
        instance="instance-id" in (config["Instance"] if "Instance" in config else {}),
        bus_policy=dict(config["Session Bus Policy"]) if "Session Bus Policy" in config else None)


def descriptor(fd):
    link = attempt(lambda: os.readlink("/proc/self/fd/%d" % fd))
    parts = link.strip("/").split("/")
    portal = os.stat(DOC).st_dev
    say(step="descriptor", link=link, flags=oct(fcntl.fcntl(fd, fcntl.F_GETFL)),
        on_document_portal=os.fstat(fd).st_dev == portal, stat=facts(os.fstat(fd)))
    for document in dict.fromkeys(parts):
        info = ask("org.freedesktop.portal.Documents", "/org/freedesktop/portal/documents",
                   "org.freedesktop.portal.Documents", "Info", GLib.Variant("(s)", (document,)))
        if isinstance(info, tuple):
            path = bytes(info[0]).rstrip(b"\0").decode()
            say(step="document", id=document, host_path=path, permissions=info[1],
                stat=attempt(lambda: facts(os.stat(path))))
            return document, path
    return None, None


def watch(fd, document, path):
    """Report every change of the descriptor, its data and the document."""
    before = None
    while True:
        info = ask("org.freedesktop.portal.Documents", "/org/freedesktop/portal/documents",
                   "org.freedesktop.portal.Documents", "Info", GLib.Variant("(s)", (document or "",)))
        now = {"descriptor": attempt(lambda: facts(os.fstat(fd))),
               "link": attempt(lambda: os.readlink("/proc/self/fd/%d" % fd)),
               "data": attempt(lambda: os.pread(fd, 24, 0).hex()),
               "host": attempt(lambda: facts(os.stat(path))) if path else None,
               "info": [bytes(info[0]).rstrip(b"\0").decode(), info[1]] if isinstance(info, tuple) else info}
        if now != before:
            say(step="watch", **{k: v for k, v in now.items() if not before or before[k] != v})
            before = now
        time.sleep(0.3)


def handle(_bus, sender, _path, _interface, method, args, invocation):
    if method == "Hello":
        caller(sender)
        invocation.return_value(GLib.Variant("(us)", (1, "probe only")))
        return
    fd = invocation.get_message().get_unix_fd_list().get(args.unpack()[1])
    caller(sender)
    document, path = descriptor(fd)
    threading.Thread(target=watch, args=(fd, document, path), daemon=True).start()
    invocation.return_value(GLib.Variant("(u)", (0,)))


node = Gio.DBusNodeInfo.new_for_xml(XML)
bus.register_object("/" + NAME.replace(".", "/"), node.interfaces[0], handle, None, None)
Gio.bus_own_name_on_connection(bus, NAME, 0, None, lambda *_: sys.exit("name lost"))
GLib.MainLoop().run()
