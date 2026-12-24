#!/usr/bin/python3
"""Prototype of an optional host service that mounts an archive for the
Flatpak of ArcForge (#902). A study, not product code: it shows the smallest
interface and its checks, and runs the unchanged `afc mount` for the rest.

The service takes no path, command, password or mount option. It accepts a
descriptor only to learn which document of the document portal the caller
holds. The portal, not the caller, names the host file."""
import configparser, fcntl, json, os, select, signal, stat, subprocess, sys, threading, time

from gi.repository import Gio, GLib, GLibUnix

NAME = "com.stokaro.ArcForgeFolders1"
PATH = "/" + NAME.replace(".", "/")
PROTOCOL = int(os.environ.get("ARCFORGE_FOLDERS_PROTOCOL", "1"))
CALLERS = set(os.environ.get("ARCFORGE_FOLDERS_CALLERS", "com.stokaro.ArcForge").split())
XML = """<node><interface name="%s">
<method name="Hello"><arg name="protocol" type="u" direction="out"/>
 <arg name="unavailable" type="s" direction="out"/></method>
<method name="Open"><arg name="token" type="s" direction="in"/>
 <arg name="archive" type="h" direction="in"/><arg name="revision" type="s" direction="in"/>
 <arg name="omitted" type="u" direction="out"/></method>
<method name="Close"><arg name="token" type="s" direction="in"/></method>
</interface></node>""" % NAME
AFC = os.environ.get("ARCFORGE_FOLDERS_AFC", "/usr/libexec/arcforge-folders/afc")
IDLE = os.environ.get("ARCFORGE_FOLDERS_IDLE", "900")
QUIT_AFTER = float(os.environ.get("ARCFORGE_FOLDERS_QUIT", "30"))
CONSENT = os.environ.get("ARCFORGE_FOLDERS_CONSENT", "ask")
DOCUMENTS = ("org.freedesktop.portal.Documents", "/org/freedesktop/portal/documents",
             "org.freedesktop.portal.Documents")
NOFOLLOW = os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
runtime = os.environ["XDG_RUNTIME_DIR"]
lock = threading.Lock()
folders = {}  # (app ID, token) -> Folder
last_use = time.monotonic()


class Declined(Exception):
    def __init__(self, name, text):
        super().__init__(text)
        self.name = name


def log(**fields):
    print(json.dumps({"at": round(time.time(), 3), **fields}, ensure_ascii=False), file=sys.stderr, flush=True)


def ask(name, path, interface, method, args=None, timeout=5000):
    return bus.call_sync(name, path, interface, method, args, None, 0, timeout, None).unpack()


def identify(sender):
    """The Flatpak app ID behind a bus connection. The peer of the bus is
    xdg-dbus-proxy. Flatpak starts it with the app's own /.flatpak-info, so
    the desktop portal reads the same file. Any other process of this user
    can forge it. That process could run afc itself."""
    creds = ask("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "GetConnectionCredentials",
                GLib.Variant("(s)", (sender,)))[0]
    if creds.get("UnixUserID") != os.getuid() or "ProcessID" not in creds:
        raise Declined("Denied", "The caller has no known user or process.")
    pid = creds["ProcessID"]
    process = os.pidfd_open(pid)
    root = info = None
    try:
        root = os.open("/proc/%d/root" % pid, os.O_PATH | os.O_DIRECTORY | os.O_CLOEXEC)
        info = os.open(".flatpak-info", NOFOLLOW, dir_fd=root)
        if not stat.S_ISREG(os.fstat(info).st_mode):
            raise Declined("Denied", "The caller has no package identity.")
        text = os.read(info, 64 * 1024).decode()
    except FileNotFoundError:
        raise Declined("Denied", "The caller is not a Flatpak.") from None
    finally:
        # Dead by now: its number could belong to another process.
        alive = not select.select([process], [], [], 0)[0]
        for fd in (process, root, info):
            if fd is not None:
                os.close(fd)
    # The name still has to be on the bus, or the process ID was reused.
    if not alive or not ask("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "NameHasOwner",
                            GLib.Variant("(s)", (sender,)))[0]:
        raise Declined("Denied", "The caller left.")
    config = configparser.ConfigParser(strict=False, interpolation=None)
    config.read_string(text)
    app = config.get("Application", "name", fallback="")
    if app not in CALLERS or not config.get("Instance", "instance-id", fallback=""):
        raise Declined("Denied", "This service works only for ArcForge.")
    return app


def same(a, b):
    """The document portal invents dev and ino and clears write permission.
    Size and both times pass through."""
    return (a.st_size, a.st_mtime_ns, a.st_ctime_ns) == (b.st_size, b.st_mtime_ns, b.st_ctime_ns)


class Document:
    """One archive the document portal exposed to the app."""

    def __init__(self, app, fd):
        self.app = app
        if fcntl.fcntl(fd, fcntl.F_GETFL) & (os.O_ACCMODE | os.O_PATH) != os.O_RDONLY:
            raise Declined("InvalidFile", "The descriptor must be open for reading only.")
        held = os.fstat(fd)
        portal = os.path.join(runtime, "doc")
        if not stat.S_ISREG(held.st_mode) or held.st_dev != os.stat(portal).st_dev:
            raise Declined("InvalidFile", "Choose the archive in a file dialog first.")
        # The link shows the caller's mount point. Take only the document ID
        # and prove it in the part of the portal that belongs to this app.
        # The portal gives each app its own inode numbers.
        parts = os.readlink("/proc/self/fd/%d" % fd).removesuffix(" (deleted)").split("/")
        self.id = parts[-2] if len(parts) > 2 else ""
        if not self.id.isalnum():
            raise Declined("InvalidFile", "The descriptor names no document.")
        self.path = self.lookup()
        try:
            seen = os.stat(os.path.join(portal, "by-app", app, self.id, os.path.basename(self.path)),
                           follow_symlinks=False)
        except OSError:
            raise Declined("Denied", "The document is not shared with ArcForge.") from None
        self.file = os.open(self.path, NOFOLLOW)
        self.initial = os.fstat(self.file)
        if (seen.st_dev, seen.st_ino) != (held.st_dev, held.st_ino) or not same(held, self.initial) \
                or not stat.S_ISREG(self.initial.st_mode):
            os.close(self.file)
            raise Declined("SourceChanged", "The archive changed. Open it again.")

    def lookup(self):
        """The host path, while the app still holds the read permission."""
        try:
            path, apps = ask(*DOCUMENTS, "Info", GLib.Variant("(s)", (self.id,)))
        except GLib.Error:
            raise Declined("Denied", "The document is no longer shared with ArcForge.") from None
        if "read" not in apps.get(self.app, []):
            raise Declined("Denied", "The document is not shared with ArcForge.")
        return os.fsdecode(bytes(path).rstrip(b"\0"))

    def check(self):
        path = self.lookup()
        now = os.lstat(path)
        was = self.initial
        if path != self.path or (now.st_dev, now.st_ino) != (was.st_dev, was.st_ino) or not same(now, was):
            raise Declined("SourceChanged", "The archive changed. Open it again.")


class Folder:
    def __init__(self, key, sender, document, revision):
        self.key, self.sender, self.document, self.revision = key, sender, document, revision
        self.cancelled = threading.Event()
        self.child = None
        self.ready = False
        self.stopping = threading.Lock()
        self.stopped = False
        self.watch = bus.signal_subscribe(
            "org.freedesktop.DBus", "org.freedesktop.DBus", "NameOwnerChanged", "/org/freedesktop/DBus",
            sender, 0, self.left)

    def left(self, _bus, _sender, _path, _interface, _signal, args):
        # A folder on screen outlives the window. Work under way does not.
        if args.unpack()[2] == "" and not self.ready:
            log(event="caller left", token=self.key[1])
            self.cancelled.set()

    def check(self):
        if self.cancelled.is_set():
            raise Declined("Cancelled", "Opening the folder was canceled.")

    def consent(self):
        """The desktop's own question. org.freedesktop.impl.portal.Access is
        the interface between the portal and its backends. It is not public."""
        if CONSENT != "ask":
            return
        desktop = os.environ.get("XDG_CURRENT_DESKTOP", "").lower()
        backend = "org.freedesktop.impl.portal.desktop." + ("kde" if "kde" in desktop else "gnome")
        handle = "/org/freedesktop/portal/desktop/request/arcforge/r%d" % time.monotonic_ns()
        name = os.path.basename(self.document.path)
        args = GLib.Variant("(osssssa{sv})", (
            handle, self.key[0], "", "Open “%s” as a folder?" % name,
            "ArcForge wants to show the contents in your file manager.",
            "All your programs can read the folder. It closes after 15 minutes without use.",
            {"deny_label": GLib.Variant("s", "Cancel"), "grant_label": GLib.Variant("s", "Open Folder"),
             "modal": GLib.Variant("b", True)}))
        answer = {}

        def done(connection, result):
            try:
                answer["code"] = connection.call_finish(result).unpack()[0]
            except GLib.Error as error:
                answer["code"], answer["why"] = 2, error.message
        bus.call(backend, "/org/freedesktop/portal/desktop", "org.freedesktop.impl.portal.Access",
                 "AccessDialog", args, None, 0, 120000, None, done)
        while "code" not in answer:
            if self.cancelled.wait(0.05):
                try:
                    ask(backend, handle, "org.freedesktop.impl.portal.Request", "Close")
                except GLib.Error as error:
                    log(event="dialog", close=error.message)
                self.check()
        log(event="consent", **answer)
        if answer["code"] != 0:
            raise Declined("Denied", "The folder was not opened.")

    def start(self):
        self.consent()
        self.document.check()
        self.child = subprocess.Popen(
            [AFC, "mount", "--json", "--idle-seconds", IDLE, "--", self.document.path],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
        line = b""
        while not line.endswith(b"\n"):
            self.check()
            if select.select([self.child.stdout], [], [], 0.05)[0]:
                part = os.read(self.child.stdout.fileno(), 32 * 1024)
                line += part
                if not part or len(line) > 64 * 1024:
                    break
        reply = json.loads(line or b"{}")
        data = reply.get("data", {})
        if reply.get("kind") != "mount":
            error = data.get("error", {})
            raise Declined("Failed", str(error.get("message") or error.get("detail") or error.get("kind")))
        if data["metadata_revision"] != self.revision:
            raise Declined("SourceChanged", "The archive changed. Open it again.")
        # The last moment to notice a change, a revoked document or Cancel.
        self.document.check()
        self.check()
        uri = Gio.File.new_for_path(data["path"]).get_uri()
        log(event="mounted", token=self.key[1], path=data["path"])
        ask("org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1",
            "ShowFolders", GLib.Variant("(ass)", ([uri], "")), 25000)
        self.check()
        self.ready = True
        threading.Thread(target=self.guard, daemon=True).start()
        return data["omitted"]

    def guard(self):
        """afc watches the file. Nothing tells it about the document."""
        why = "ended"
        while self.child.poll() is None:
            time.sleep(1)
            try:
                self.document.lookup()
            except Declined as reason:
                why = str(reason)
                break
        log(event="folder closed", token=self.key[1], why=why, code=self.child.poll())
        self.stop()

    def stop(self):
        # Close, the guard and the end of the service can all come here.
        with self.stopping:
            if not self.stopped:
                self.stopped = True
                self.finish()

    def finish(self):
        self.cancelled.set()
        bus.signal_unsubscribe(self.watch)
        # The first TERM asks afc to finish. The second detaches the folder.
        for _ in range(2):
            if self.child and self.child.poll() is None:
                self.child.send_signal(signal.SIGTERM)
                try:
                    self.child.wait(3)
                except subprocess.TimeoutExpired:
                    pass
        os.close(self.document.file)
        with lock:
            if folders.get(self.key) is self:
                del folders[self.key]


def unavailable():
    if not os.access(AFC, os.X_OK):
        return "The folder helper is not installed."
    if not os.access("/dev/fuse", os.R_OK | os.W_OK):
        return "FUSE is not available."
    return ""


def handle(sender, method, args, fds):
    global last_use
    last_use = time.monotonic()
    app = identify(sender)
    if method == "Hello":
        return GLib.Variant("(us)", (PROTOCOL, unavailable()))
    token = args[0]
    if not (0 < len(token) <= 64 and token.isascii() and token.isalnum()):
        raise Declined("InvalidArgs", "Invalid token.")
    key = (app, token)
    if method == "Close":
        with lock:
            folder = folders.get(key)
        if folder is None:
            raise Declined("NotFound", "There is no such folder.")
        # The thread of Open cleans up a folder that is still on its way.
        folder.cancelled.set()
        if folder.ready:
            folder.stop()
        return None
    if len(args[2]) > 256:
        raise Declined("InvalidArgs", "Invalid revision.")
    fd = fds.get(args[1])
    try:
        document = Document(app, fd)
    finally:
        os.close(fd)
    folder = Folder(key, sender, document, args[2])
    with lock:
        if key in folders or len(folders) >= 8:
            folder.cancelled.set()
        else:
            folders[key] = folder
    if folder.cancelled.is_set():
        folder.stop()
        raise Declined("InvalidArgs", "The token is in use, or too many folders are open.")
    try:
        return GLib.Variant("(u)", (folder.start(),))
    except BaseException:
        folder.stop()
        raise


def serve(_bus, sender, _path, _interface, method, args, invocation):
    def work():
        try:
            fds = invocation.get_message().get_unix_fd_list()
            reply = handle(sender, method, args.unpack(), fds)
            log(event="reply", method=method, sender=sender)
            invocation.return_value(reply)
        except Declined as reason:
            log(event="declined", method=method, sender=sender, error=reason.name, why=str(reason))
            invocation.return_dbus_error(NAME + "." + reason.name, str(reason))
        except Exception as error:
            log(event="failed", method=method, sender=sender, why=repr(error))
            invocation.return_dbus_error(NAME + ".Failed", "The folder could not be opened.")
    threading.Thread(target=work, daemon=True).start()


loop = GLib.MainLoop()


def finish(*_):
    with lock:
        waiting = list(folders.values())
    for folder in waiting:
        folder.stop()
    loop.quit()
    return False


def idle():
    if not folders and time.monotonic() - last_use > QUIT_AFTER:
        log(event="idle exit")
        loop.quit()
    return True


bus.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], serve, None, None)
Gio.bus_own_name_on_connection(bus, NAME, Gio.BusNameOwnerFlags.DO_NOT_QUEUE, None, lambda *_: loop.quit())
for number in (signal.SIGTERM, signal.SIGINT):
    GLibUnix.signal_add(GLib.PRIORITY_HIGH, number, finish)
GLib.timeout_add_seconds(1, idle)
log(event="started")
loop.run()
