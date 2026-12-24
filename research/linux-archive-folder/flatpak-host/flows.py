#!/usr/bin/python3
"""The flows of the host service study (#902) that need windows.

    flows.py SHOTS_DIR NAME... >results.jsonl

Coordinates belong to the 1280 x 800 screens of lab/session.sh."""
import hashlib, os, signal, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) + "/lab")
import desktop
from scenarios import (APP, DOCS, GNOME, RUNTIME, answer, client, folders, leave, left, log, make, read, run, say,
                       service, settle, share)

HERE = os.path.dirname(os.path.abspath(__file__))
AFC = "/usr/libexec/arcforge-folders/afc"
shots = os.path.abspath(sys.argv[1])


def shot(name):
    desktop.shot("%s/%s-%s.png" % (shots, name, "gnome" if GNOME else "plasma"))


def digest(path):
    with open(path, "rb") as file:
        return hashlib.sha256(file.read()).hexdigest()


def start_app(path):
    """The real application on a file that the document portal lends it."""
    run("flatpak", "kill", APP)
    leave()
    subprocess.Popen(["systemd-run", "-q", "--user", "--unit=lab-app", "--collect", "flatpak", "run",
                      "--file-forwarding", APP, "--", "@@", path, "@@"])
    time.sleep(9)


def begin(*args):
    return subprocess.Popen(["flatpak", "run", "--command=folder-client", APP, *args], stdout=subprocess.PIPE, text=True)


def last(process):
    import json
    lines = [json.loads(line) for line in process.communicate(timeout=60)[0].splitlines()]
    return answer(lines), lines


def work():
    """Browse, edit and extract inside the sandbox, whatever the host has."""
    path = make("Field Notes.zip")
    before, document = digest(path), share(path)
    data = os.path.expanduser("~/.var/app/%s/data/work902" % APP)
    run("rm", "-rf", data)
    os.makedirs(data)

    def afc(*args):
        return run("flatpak", "run", "--command=afc", APP, *args)
    renamed = afc("rename", document, "--folder", "Research", "--name", "Guides", "-o", data + "/new.zip").returncode
    extracted = afc("extract", data + "/new.zip", "-o", data + "/out").returncode
    names = ("Budget.csv", "Notes.txt", "Schedule.txt", "Guides/Guide.md")
    good = all(read(data + "/out", n) == "Field Notes.zip - %s\n" % n.replace("Guides", "Research") for n in names)
    mount = afc("mount", "--json", document)
    say("work without a mount", service=os.path.exists(AFC), listed=afc("list", document).stdout.count(".txt"),
        rename=renamed, extract=extracted, bytes_match=good, mount_exit=mount.returncode,
        mount_explains="unavailable in Flatpak" in mount.stderr, source_unchanged=digest(path) == before)


def menu():
    start_app(make("Field Notes.zip"))
    desktop.key("alt+f")
    time.sleep(1)
    shot("menu")
    desktop.key("Escape", "Escape")


def dialogs():
    """File dialog, question, folder in the file manager, end of the application."""
    service(CONSENT="ask")
    path = make("Field Notes.zip")
    before = digest(path)
    start_app(path)
    process = begin("open")
    time.sleep(5)
    if GNOME:
        desktop.key("ctrl+l", "text:" + DOCS + "/", "Return")
        time.sleep(2)
        shot("chooser")
        desktop.key("click:474,269")
        time.sleep(1)
        desktop.key("click:1017,657")
    else:
        desktop.key("text:" + path)
        shot("chooser")
        desktop.key("Return")
    time.sleep(4)
    shot("question")
    desktop.key(*(["Tab"] if GNOME else []), "Return")
    time.sleep(5)
    shot("folder")
    reply, steps = last(process)
    run("flatpak", "kill", APP)
    time.sleep(1)
    now = folders()
    say("dialogs", document=[s for s in steps if s["step"] == "chosen"][0]["uris"][0].split("/doc/")[0] + "/doc/…",
        opened=reply, consent=[e.get("code") for e in log() if e["event"] == "consent"],
        app_processes=int(run("pgrep", "-u", str(os.getuid()), "-c", "-x", "arcforge|xdg-dbus-proxy").stdout),
        names=sorted(os.listdir(now[0])) if now else None, notes=read(now[0]) if now else None,
        source_unchanged=digest(path) == before)
    client("close")
    leave()
    settle()


def question():
    """Cancel, leave and deny while the question is on the screen."""
    service(CONSENT="ask")
    path = make("Field Notes.zip")
    start_app(path)
    document = share(path)
    for how in ("cancel", "vanish"):
        process = begin(how, "--file", document, "--after", "5")
        time.sleep(8)
        shot("after-" + how)
        reply = last(process)[0] if how == "cancel" else None
        dialog = [e for e in log() if e["event"] == "dialog"]
        # GNOME keeps the question on the screen. Accept it now.
        desktop.key(*(["Tab", "Return"] if GNOME else ["Escape"]))
        time.sleep(2)
        say(how + " during the question", reply=reply, dialog_stays=bool(dialog), after_a_late_answer=left())
        service(CONSENT="ask")
    process = begin("open", "--file", document)
    time.sleep(4)
    desktop.key("Escape")
    say("denied", reply=last(process)[0], left=left())
    # GNOME asks only for the application in front.
    run("flatpak", "kill", APP)
    time.sleep(1)
    process = begin("open", "--file", document)
    time.sleep(4)
    if not GNOME:
        desktop.key("Escape")
    say("no window in front", reply=last(process)[0], why=[e.get("why", "")[-60:] for e in log() if e["event"] == "consent"],
        left=left())


def handoff():
    """The OpenURI portal and the native package, without any service."""
    path = make("Field Notes.zip")
    # The default program comes first in Plasma's dialog.
    run("xdg-mime", "default", APP + ".desktop", "application/zip")
    start_app(path)
    process = begin("uri", "--file", share(path), "--after", "20")
    time.sleep(4)
    if GNOME:
        desktop.key("click:542,448")
        time.sleep(1)
        shot("handoff")
        desktop.key("click:801,215")
    else:
        shot("handoff")
        desktop.key("click:363,234")
    time.sleep(9)
    native = [a for a in run("ps", "-u", str(os.getuid()), "-o", "args=").stdout.splitlines()
              if a.startswith("/usr/bin/arcforge")]
    desktop.key("alt+f", "click:84,280" if GNOME else "click:84,240")
    time.sleep(5)
    shot("handoff-folder")
    now = folders()
    say("handoff", native=native, notes=read(now[0]) if now else None)
    process.kill()
    for name in ("arcforge", "afc"):
        run("pkill", "-u", str(os.getuid()), "-x", name)
    leave()
    settle()


def broker():
    """broker.py: the sandbox serves the folder, the host only mounts it."""
    service()
    folder = RUNTIME + "/broker-902"
    host = subprocess.Popen(["python3", HERE + "/broker.py", "host"], stdout=subprocess.DEVNULL)
    time.sleep(1)
    with open(HERE + "/broker.py") as script:
        inside = subprocess.Popen(["flatpak", "run", "--command=python3", APP, "-", "sandbox"], stdin=script,
                                  stdout=subprocess.PIPE, text=True)
    served = inside.stdout.readline().strip()
    text = read(folder)
    pid = run("pgrep", "-u", str(os.getuid()), "-f", "^python3 - sandbox").stdout.split()
    for one in pid:
        os.kill(int(one), signal.SIGSTOP)
    blocked = run("timeout", "3", "cat", folder + "/Notes.txt").returncode
    for one in pid:
        os.kill(int(one), signal.SIGCONT)
    run("flatpak", "kill", APP)
    time.sleep(1)
    say("broker", served=served, notes=text, read_while_sandbox_is_stopped="blocked" if blocked == 124 else blocked,
        after_the_application=read(folder))
    run("fusermount3", "-u", "-z", folder)
    host.kill()


def native():
    """The unchanged afc: a killed helper, and a mount of the portal's own path."""
    path = make("Field Notes.zip")

    def mount(source):
        process = subprocess.Popen([AFC, "mount", "--", source], stdout=subprocess.PIPE, text=True)
        return process, process.stdout.readline().strip()
    process, folder = mount(path)
    process.kill()
    process.wait()
    say("native helper killed", read=read(folder), listed=folder in run(AFC, "mount", "--list").stdout,
        unmount=run(AFC, "mount", "--unmount", folder).returncode, left=left())
    os.rmdir(folder)
    os.unlink(os.path.join(os.path.dirname(folder), "." + os.path.basename(folder) + ".label"))
    process, folder = mount(share(path))
    before = read(folder)
    run("systemctl", "--user", "restart", "xdg-document-portal")
    time.sleep(2)
    say("mount of the portal path", before=before, after_portal_restart=read(folder))
    process.terminate()


if __name__ == "__main__":
    os.makedirs(shots, exist_ok=True)
    for name in sys.argv[2:]:
        globals()[name]()
