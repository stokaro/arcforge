#!/usr/bin/python3
"""Run the host service study (#902) in one desktop session of the lab.

    scenarios.py NAME... >results.jsonl

Each scenario starts the installed test package fresh, sends requests from
the real Flatpak and records what is left: mounts, processes and folders.
The question is off here. flows.py answers it on both desktops."""
import json, os, subprocess, sys, time, zipfile

APP, OTHER = "com.stokaro.ArcForge", "com.example.OtherArchiver"
NAME = "com.stokaro.ArcForgeFolders1"
HOME = os.path.expanduser("~")
RUNTIME = os.environ["XDG_RUNTIME_DIR"]
DOCS = HOME + "/Documents"
desktop = os.environ.get("XDG_CURRENT_DESKTOP", "")
GNOME = desktop == "GNOME"
CLIENT = os.path.dirname(os.path.abspath(__file__)) + "/client.py"


def run(*args, **kwargs):
    return subprocess.run(args, capture_output=True, text=True, **kwargs)


def service(**settings):
    """Restart the service with settings for this scenario."""
    run("systemctl", "--user", "stop", "arcforge-folders")
    folder = RUNTIME + "/systemd/user.control/arcforge-folders.service.d"
    os.makedirs(folder, exist_ok=True)
    values = {"CONSENT": "off", **settings}
    with open(folder + "/lab.conf", "w") as conf:
        conf.write("[Service]\n" + "".join('Environment="ARCFORGE_FOLDERS_%s=%s"\n' % v for v in values.items()))
    run("systemctl", "--user", "daemon-reload")


def make(name, size=4):
    os.makedirs(DOCS, exist_ok=True)
    path = "%s/%s" % (DOCS, name)
    if os.path.lexists(path):
        os.remove(path)
    with zipfile.ZipFile(path, "w") as archive:
        if size > 4:
            for i in range(size):
                archive.writestr("Records/%03d/%06d.txt" % (i // 1000, i), "%d\n" % i)
        else:
            for member in ("Budget.csv", "Notes.txt", "Schedule.txt", "Research/Guide.md")[:size]:
                archive.writestr(zipfile.ZipInfo(member, (2026, 8, 24, 10, 30, 0)), "%s - %s\n" % (name, member))
    return path


def share(path, app=APP, *flags):
    """What a file dialog does. The document portal exposes one file."""
    return run("flatpak", "document-export", "--app=" + app, "-r", *flags, path).stdout.strip()


def client(*args, app=APP):
    done = run("flatpak", "run", "--command=folder-client", app, *args)
    steps = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    if done.returncode:
        steps.append({"step": "exit", "code": done.returncode, "stderr": done.stderr[-300:]})
    return steps


def answer(steps, step="open"):
    reply = next((s["reply"] for s in steps if s["step"] == step), steps[-1:])
    if isinstance(reply, dict) and "error" in reply:
        return reply.get("message", reply["error"]).replace("GDBus.Error:", "")
    return reply


def folders():
    with open("/proc/self/mounts") as mounts:
        return [line.split()[1] for line in mounts if "fuse.arcforge" in line and RUNTIME in line]


def helpers():
    return len(run("pgrep", "-u", str(os.getuid()), "-f", "arcforge-folders/afc mount").stdout.split())


def left():
    holder = RUNTIME + "/arcforge"
    return {"mounts": len(folders()), "helpers": helpers(),
            "entries": sorted(os.listdir(holder)) if os.path.isdir(holder) else []}


def settle(seconds=8, what=lambda: folders() or helpers()):
    """Seconds until no mount and no helper is left, or None."""
    start = time.monotonic()
    while what():
        if time.monotonic() - start > seconds:
            return None
        time.sleep(.05)
    return round(time.monotonic() - start, 1)


def leave():
    """Close the windows of the file manager. An open window keeps reading."""
    run("nautilus", "-q") if GNOME else run("pkill", "-x", "dolphin")
    time.sleep(1)


def read(folder, member="Notes.txt"):
    try:
        with open(folder + "/" + member, "rb") as file:
            return file.read().decode()
    except OSError as error:
        return error.strerror


def log():
    since = run("systemctl", "--user", "show", "-p", "InvocationID", "--value", "arcforge-folders").stdout.strip()
    out = run("journalctl", "--user", "_SYSTEMD_INVOCATION_ID=" + since, "-o", "cat", "--no-pager").stdout
    return [json.loads(line) for line in out.splitlines() if line.startswith('{"at"')]


def why():
    return [e["why"] for e in log() if e["event"] == "folder closed"][-1:]


def say(scenario, **fields):
    print(json.dumps({"desktop": desktop, "scenario": scenario, **fields}, ensure_ascii=False), flush=True)


def opened(name, *flags):
    path = make(name)
    document = share(path, APP, *flags)
    reply = answer(client("open", "--file", document))
    time.sleep(1)
    now = folders()
    return path, document, reply, now[0] if now else None


def missing():
    """The package is absent, or its service hangs or speaks another version."""
    path = make("absent.zip")
    present = os.path.exists("/usr/share/dbus-1/services/%s.service" % NAME)
    say("missing", package_installed=present, hello=client("hello"),
        open=answer(client("open", "--file", share(path))), left=left())


def incompatible():
    service(PROTOCOL="7")
    say("incompatible", hello=client("hello"))
    service(AFC="/nonexistent")
    say("no helper", hello=client("hello"))
    service()
    client("hello")
    run("systemctl", "--user", "kill", "-s", "STOP", "arcforge-folders")
    say("hangs", hello=client("hello"))
    run("systemctl", "--user", "kill", "-s", "CONT", "arcforge-folders")


def callers():
    service()
    say("caller", other_flatpak=answer(client("hello", app=OTHER), "hello"),
        no_permission=answer([json.loads(run("flatpak", "run", "--no-talk-name=" + NAME,
            "--command=folder-client", APP, "hello").stdout)], "hello"),
        host_program=answer([json.loads(run("python3", CLIENT, "hello").stdout)], "hello"))
    # Two accepted applications. Neither may touch the other's folder.
    service(CALLERS=APP + " " + OTHER)
    path, document, reply, folder = opened("mine.zip")
    foreign = answer(client("close", app=OTHER), "close")
    # The other application learns the document ID, but holds no permission.
    say("handles", opened=reply, other_closes=foreign, still_there=read(folder),
        other_sees_document=client("stat", "--file", document, app=OTHER)[-1].get("stderr", "")[-60:],
        owner_closes=answer(client("close"), "close"), gone_after=settle(), left=left())


def descriptors():
    service()
    own = client("copy", "--file", share(make("copy.zip")))[-1]["path"]
    document = share(make("fd.zip"))
    writable = run("flatpak", "document-export", "--app=" + APP, "-r", "-w", make("rw.zip")).stdout.strip()
    cases = {"own data folder": (own, 0), "directory": (os.path.dirname(document), 0), "fifo": (own + ".fifo", 0),
             "device": ("/dev/null", 0), "memfd": ("memfd", 0), "socket": ("socket", 0),
             "O_PATH": (document, os.O_PATH), "writable": (writable, os.O_RDWR)}
    for name, (path, flags) in cases.items():
        steps = client("open", "--file", path, "--flags", str(flags), "--revision", "x")
        say("descriptor", case=name, reply=answer(steps), left=left())
    say("descriptor", case="stale revision", reply=answer(client("open", "--file", document, "--revision", "x")),
        gone_after=settle(), left=left())


def lifetime():
    service()
    path, document, reply, folder = opened("life.zip")
    before = open(path, "rb").read()
    names = sorted(os.listdir(folder)) if folder else None
    run("flatpak", "kill", APP)
    time.sleep(1)
    # `flatpak ps` still lists an instance for a few seconds after its end.
    apps = run("pgrep", "-u", str(os.getuid()), "-c", "-x", "arcforge|xdg-dbus-proxy").stdout.strip()
    say("after exit", opened=reply, app_processes=int(apps), names=names, notes=read(folder), folders=left())
    run("systemctl", "--user", "restart", "xdg-document-portal")
    time.sleep(4)
    say("portal restarted", document="persistent", notes=read(folder), closed=why(), left=left())
    client("close")
    settle()
    say("closed", source_unchanged=open(path, "rb").read() == before, left=left())
    path, document, reply, folder = opened("transient.zip", "--transient")
    run("systemctl", "--user", "restart", "xdg-document-portal")
    say("portal restarted", document="transient", gone_after=settle(), closed=why(), left=left())
    time.sleep(1)
    path, document, reply, folder = opened("revoke.zip")
    run("flatpak", "document-unexport", path)
    say("revoked", opened=reply, gone_after=settle(), closed=why(), left=left())


def changes():
    def patch(path):
        stat = os.stat(path)
        with open(path, "r+b") as file:
            file.seek(60)
            file.write(b"?")
        os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns))

    def replace(path):
        os.rename(make("other.zip", 2), path)

    actions = {"written, time restored": patch, "truncated": lambda p: os.truncate(p, 100),
               "replaced": replace, "deleted": os.remove, "moved": lambda p: os.rename(p, DOCS + "/elsewhere.zip")}
    for name, action in actions.items():
        service()
        path, document, reply, folder = opened("change.zip")
        action(path)
        now = read(folder)
        gone = settle(4, folders)
        after = left()
        # The detached helper waits for the window that still shows it.
        leave()
        say("source changed", case=name, opened=reply, first_read=now, mount_gone_after=gone,
            later_read=read(folder), left=after, helper_gone_after_window_closed=settle(20), closed=why())
        client("close")
        settle()
    service()
    path = make("early.zip")
    document = share(path)
    revision = client("open", "--file", document, "--revision", "none")[0]["revision"]
    steps = run("flatpak", "run", "--command=afc", APP, "list", "--json", document).stdout
    revision = json.loads(steps)["data"]["metadata_revision"] if '"metadata_revision"' in steps else revision
    replace(path)
    say("replaced before the request", reply=answer(client("open", "--file", document, "--revision", revision)),
        gone_after=settle(), left=left())


def cancel():
    for action in ("cancel", "vanish"):
        service()
        document = share(make("large.zip", 150000) if not os.path.exists(DOCS + "/large.zip") else DOCS + "/large.zip")
        start = time.monotonic()
        steps = client(action, "--file", document, "--after", "0.4")
        say(action, reply=answer(steps) if action == "cancel" else None, gone_after=settle(), left=left(),
            log=[{k: v for k, v in e.items() if k not in ("at", "sender")} for e in log()][1:])
    service()
    document = share(DOCS + "/large.zip")
    start = time.monotonic()
    say("not canceled", reply=answer(client("open", "--file", document)), seconds=round(time.monotonic() - start, 1))
    client("close")
    settle()


def restart():
    for how in ("restart", "kill"):
        service()
        path, document, reply, folder = opened("restart.zip")
        if how == "restart":
            run("systemctl", "--user", "restart", "arcforge-folders")
        else:
            run("systemctl", "--user", "kill", "-s", "KILL", "arcforge-folders")
        time.sleep(1)
        say("service " + how, opened=reply, gone_after=settle(), read=read(folder),
            stale_token=answer(client("close"), "close"), left=left(),
            next_list=run("/usr/libexec/arcforge-folders/afc", "mount", "--list").stdout.count("\n"))
        for dead in folders():
            run("fusermount3", "-u", "-z", dead)


def idle():
    service(IDLE="6", QUIT="5")
    path, document, reply, folder = opened("idle.zip")
    leave()
    held = open(folder + "/Notes.txt")
    busy = settle(12)
    held.close()
    say("idle", opened=reply, gone_while_a_file_is_open=busy, gone_after=settle(30), closed=why(), left=left())
    time.sleep(8)
    say("idle service", state=run("systemctl", "--user", "is-active", "arcforge-folders").stdout.strip())


if __name__ == "__main__":
    for name in sys.argv[1:]:
        globals()[name]()
