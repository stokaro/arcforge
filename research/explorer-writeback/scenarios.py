"""Save, replace, rename and delete files in an archive folder of Explorer.

    scenarios.py PROBE.exe OUTPUT [ARCFORGE.exe]

Each scenario starts with a new folder of the probe, runs one program or
call, and records what Windows told the probe and what is in the folder
afterward. With ARCFORGE.exe the same programs run on the read-only folder
that ArcForge has today. For a disposable Windows desktop only: it starts
editors, sends keys and formats a small virtual disk.
"""

import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import zipfile

PROBE = Path(sys.argv[1]).resolve()
OUTPUT = Path(sys.argv[2]).resolve()
ARCFORGE = Path(sys.argv[3]).resolve() if len(sys.argv) > 3 else None
WORK = Path(tempfile.mkdtemp(prefix="writeback-"))
SOURCE = WORK / "source"
VIM = Path(r"C:\Program Files\Git\usr\bin\vim.exe")
NOTEPADPP = Path(r"C:\Program Files\Notepad++\notepad++.exe")
CODE = Path(r"C:\Program Files\Microsoft VS Code\Code.exe")
OFFICE = Path(r"C:\Program Files\LibreOffice\program")
user32 = ctypes.windll.user32
# Programs that run as an administrator can turn on a privilege that skips
# access lists. The workflow runs everything once with it and once without.
ADMINISTRATOR = bool(ctypes.windll.shell32.IsUserAnAdmin())
results = [{"name": "administrator", "result": ADMINISTRATOR}]


def make_source():
    (SOURCE / "Folder").mkdir(parents=True)
    (SOURCE / "Notes.txt").write_bytes(b"first line\r\n" * 40)
    (SOURCE / "Other.txt").write_bytes(b"another file\r\n" * 10)
    (SOURCE / "Folder" / "Inside.txt").write_bytes(b"inside\r\n" * 10)
    (SOURCE / "Large.bin").write_bytes(bytes(range(256)) * 32768)
    if OFFICE.exists():
        text = WORK / "Letter.txt"
        text.write_text("A letter.\n", encoding="utf-8")
        subprocess.run([str(OFFICE / "soffice.exe"), "--headless", "--convert-to", "odt",
                        "--outdir", str(SOURCE), str(text)], check=True, timeout=240)


class Probe:
    count = 0

    def __init__(self, root=None, source=None):
        Probe.count += 1
        self.root = root or WORK / f"Root {Probe.count}" / "Archive.zip"
        self.source = source or SOURCE
        self.start()

    def start(self):
        is_new = not self.root.exists()
        self.process = subprocess.Popen([str(PROBE), str(self.root), str(self.source)],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        encoding="utf-8")
        for _ in range(3 if is_new else 2):
            reply = self.read()
            if "error" in reply:
                raise RuntimeError(reply)

    def read(self):
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError(f"The probe ended with {self.process.wait()}")
        return json.loads(line)

    def ask(self, command):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()
        return self.read()

    def kill(self):
        self.process.kill()
        self.process.wait()

    def end(self, command="unregister"):
        if self.process.poll() is None:
            reply = self.ask(command)
            self.process.wait(30)
            return reply
        return None


def run(name, action, after=None, **options):
    record = {"name": name}
    probe = None
    try:
        probe = Probe(**options)
        time.sleep(0.3)
        probe.ask("events")
        record["result"] = action(probe)
    except Exception as error:
        record["failed"] = f"{type(error).__name__}: {error}"
        traceback.print_exc()
    try:
        if probe and probe.process.poll() is None:
            time.sleep(1.5)
            record["events"] = probe.ask("events")["ok"]
            record["state"] = probe.ask("state")["ok"]
            if after:
                record["after"] = after(probe)
            record["unregister"] = probe.end()
    except Exception as error:
        record["check failed"] = f"{type(error).__name__}: {error}"
    results.append(record)
    print(json.dumps(record, ensure_ascii=True)[:1500], flush=True)
    (OUTPUT / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    if len(results) == 2 and "failed" in record:
        sys.exit("The first and simplest scenario failed.")


# Calls that programs use to save.

def in_place(probe):
    with open(probe.root / "Notes.txt", "r+b") as file:
        file.seek(0, 2)
        file.write(b"added\r\n")


def truncate(probe):
    with open(probe.root / "Notes.txt", "wb") as file:
        file.write(b"new contents\r\n")


def write_and_rename(probe):
    new = probe.root / "Notes.txt.tmp"
    new.write_bytes(b"new contents\r\n")
    os.replace(new, probe.root / "Notes.txt")


def replace_file(probe):
    new = probe.root / "~new.tmp"
    new.write_bytes(b"new contents\r\n")
    call = ctypes.windll.kernel32.ReplaceFileW
    ok = call(str(probe.root / "Notes.txt"), str(new), str(probe.root / "Notes.bak"), 0, None, None)
    if not ok:
        raise ctypes.WinError()


def office_sequence(probe):
    """The renames that Microsoft describes for a save in Word, without Word."""
    root = probe.root
    owner = root / "~$tes.txt"
    owner.write_bytes(b"owner")
    (root / "~WRD0000.tmp").write_bytes(b"new contents\r\n")
    os.rename(root / "Notes.txt", root / "~WRL0001.tmp")
    os.rename(root / "~WRD0000.tmp", root / "Notes.txt")
    os.remove(root / "~WRL0001.tmp")
    os.remove(owner)


# Real programs.

def windows():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(window, _):
        if user32.IsWindowVisible(window):
            title = ctypes.create_unicode_buffer(512)
            user32.GetWindowTextW(window, title, 512)
            if title.value:
                found.append((window, title.value))
        return True

    user32.EnumWindows(each, 0)
    return found


def wait_window(part, seconds=60):
    limit = time.monotonic() + seconds
    while time.monotonic() < limit:
        for window, title in windows():
            if part.lower() in title.lower():
                return window, title
        time.sleep(0.25)
    raise RuntimeError(f"No window with {part}: {[title for _, title in windows()]}")


def keys(text):
    subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms;"
                    f"[System.Windows.Forms.SendKeys]::SendWait('{text}')"], check=True, timeout=30)


def focus(window):
    """Windows 11 on the runner shows the Start menu, which takes the keyboard."""
    user32.GetForegroundWindow.restype = wintypes.HWND
    for _ in range(6):
        user32.SetForegroundWindow(window)
        time.sleep(0.5)
        if user32.GetForegroundWindow() == window:
            return
        keys("{ESC}")
        time.sleep(0.5)
        box = wintypes.RECT()
        user32.GetWindowRect(window, ctypes.byref(box))
        user32.SetCursorPos((box.left + box.right) // 2, (box.top + box.bottom) // 2)
        user32.mouse_event(2, 0, 0, 0, 0)
        user32.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.5)
    raise RuntimeError("The editor did not come to the front")


def picture(name):
    target = OUTPUT / f"{name}.png"
    script = ("Add-Type -AssemblyName System.Windows.Forms, System.Drawing;"
              "$b=[Windows.Forms.Screen]::PrimaryScreen.Bounds;"
              "$i=New-Object Drawing.Bitmap $b.Width,$b.Height;"
              "$g=[Drawing.Graphics]::FromImage($i);$g.CopyFromScreen(0,0,0,0,$i.Size);"
              f"$i.Save('{target}')")
    subprocess.run(["powershell.exe", "-NoProfile", "-Command", script], check=False, timeout=60)


def typed(command, title, label, settle=2.0):
    def action(probe):
        before = {window for window, _ in windows()}
        process = subprocess.Popen([*map(str, command), str(probe.root / "Notes.txt")])
        try:
            window, _ = wait_window(title)
            time.sleep(settle)
            focus(window)
            keys("typed ")
            time.sleep(0.5)
            keys("^s")
            time.sleep(2.5)
            picture(label)
            return [title for window, title in windows() if window not in before]
        finally:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)],
                           check=False, capture_output=True)
            for image in ("notepad.exe", "notepad++.exe", "Code.exe"):
                subprocess.run(["taskkill", "/F", "/IM", image], check=False, capture_output=True)
    return action


def vim(probe):
    done = subprocess.run([str(VIM), "-u", "NONE", "-i", "NONE", "-n", "-es", "Notes.txt",
                           "-c", "normal! ityped ", "-c", "wq"], cwd=probe.root,
                          capture_output=True, text=True, timeout=60)
    return {"exit": done.returncode, "text": (done.stdout + done.stderr)[-400:]}


def libreoffice(probe):
    script = WORK / "edit.py"
    script.write_text('''
import sys, time, subprocess, uno
from com.sun.star.beans import PropertyValue
office = subprocess.Popen([sys.argv[1], "--headless", "--norestore",
                           "--accept=socket,host=localhost,port=2002;urp;"])
local = uno.getComponentContext()
resolver = local.ServiceManager.createInstanceWithContext("com.sun.star.bridge.UnoUrlResolver", local)
for _ in range(120):
    try:
        context = resolver.resolve("uno:socket,host=localhost,port=2002;urp;StarOffice.ComponentContext")
        break
    except Exception:
        time.sleep(0.5)
desktop = context.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", context)
hidden = PropertyValue()
hidden.Name, hidden.Value = "Hidden", True
document = desktop.loadComponentFromURL(uno.systemPathToFileUrl(sys.argv[2]), "_blank", 0, (hidden,))
print("read-only", document.isReadonly(), flush=True)
document.Text.setString("changed")
try:
    document.store()
    print("stored", flush=True)
finally:
    document.close(True)
    try:
        desktop.terminate()
    except Exception:
        pass
''', encoding="utf-8")
    done = subprocess.run([str(OFFICE / "python.exe"), str(script), str(OFFICE / "soffice.exe"),
                           str(probe.root / "Letter.odt")], capture_output=True, text=True, timeout=240)
    return {"exit": done.returncode, "text": (done.stdout + done.stderr)[-600:]}


def shell(script):
    def action(probe):
        code = (f"$root='{probe.root}'; $work='{WORK}';"
                "$app=New-Object -ComObject Shell.Application;" + script)
        done = subprocess.run(["powershell.exe", "-NoProfile", "-STA", "-Command", code],
                              capture_output=True, text=True, timeout=120)
        return {"exit": done.returncode, "text": (done.stdout + done.stderr)[-600:]}
    return action


# 4 no progress, 16 yes to all, 1024 no error window.
SHELL_REPLACE = "$app.NameSpace($root).CopyHere(\"$work\\new\\Notes.txt\", 1044); Start-Sleep 4"
SHELL_RENAME = "$app.NameSpace($root).ParseName('Notes.txt').Name='Renamed'; Start-Sleep 2"
SHELL_DELETE = ("Add-Type -AssemblyName Microsoft.VisualBasic;"
                "[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile(\"$root\\Notes.txt\","
                "'OnlyErrorDialogs','SendToRecycleBin'); Start-Sleep 2")
SHELL_MOVE_OUT = "$app.NameSpace($work+'\\out').MoveHere(\"$root\\Notes.txt\", 1044); Start-Sleep 4"


def rename_folder(probe):
    os.rename(probe.root / "Folder", probe.root / "Moved")


def delete_folder(probe):
    shutil.rmtree(probe.root / "Folder")


# The archive and the folder change at the same time.

def together(probe):
    """What the program may do to a file that somebody has open or has saved."""
    answers = {"untouched": probe.ask("update Other.txt")}
    with open(probe.root / "Notes.txt", "r+b") as file:
        file.read(1)
        answers["open in an editor"] = probe.ask("update-checked Notes.txt")
    in_place(probe)
    answers["saved, checked"] = probe.ask("update-checked Notes.txt")
    answers["size after checked"] = (probe.root / "Notes.txt").stat().st_size
    answers["saved, not checked"] = probe.ask("update Notes.txt")
    answers["size after not checked"] = (probe.root / "Notes.txt").stat().st_size
    return answers


def listing(root):
    found = {}
    for path in sorted(root.rglob("*")):
        name = str(path.relative_to(root))
        try:
            found[name] = "folder" if path.is_dir() else hashlib.sha256(path.read_bytes()).hexdigest()[:12]
        except OSError as error:
            found[name] = str(error)
    return found


def crash():
    """The provider ends without a word after one file was saved and one replaced."""
    record = {"name": "provider killed"}
    probe = Probe()
    try:
        in_place(probe)
        new = probe.root / "Other.txt.tmp"
        new.write_bytes(b"replaced\r\n")
        os.replace(new, probe.root / "Other.txt")
        probe.kill()
        record["without the provider"] = listing(probe.root)
        with open(probe.root / "Notes.txt", "ab") as file:
            file.write(b"saved without the provider\r\n")
        probe.start()
        record["after a new start"] = probe.ask("state")["ok"]
        record["unregister"] = probe.end()
        record["after unregister"] = listing(probe.root)
    except Exception as error:
        record["failed"] = f"{type(error).__name__}: {error}"
        traceback.print_exc()
    results.append(record)
    print(json.dumps(record)[:1500], flush=True)


def full_disk():
    """Saves on a volume without room. The volume is a virtual disk of 64 MB."""
    disk, letter = WORK / "small.vhdx", "V"
    commands = WORK / "disk.txt"
    commands.write_text(f'create vdisk file="{disk}" maximum=80 type=expandable\n'
                        f'select vdisk file="{disk}"\nattach vdisk\ncreate partition primary\n'
                        f'format fs=ntfs quick label=Small\nassign letter={letter}\n', encoding="ascii")
    subprocess.run(["diskpart", "/s", str(commands)], check=True, timeout=120)
    try:
        root = Path(f"{letter}:/Root/Archive.zip")

        def fill():
            free = shutil.disk_usage(f"{letter}:/").free
            with open(f"{letter}:/fill.bin", "wb") as file:
                while free > 1 << 20:
                    size = min(1 << 20, free - (1 << 20))
                    if size <= 0:
                        break
                    file.write(bytes(size))
                    free = shutil.disk_usage(f"{letter}:/").free

        big = os.urandom(6 << 20)

        def attempt(action):
            def inner(probe):
                (probe.root / "Notes.txt").read_bytes()
                fill()
                try:
                    action(probe)
                    outcome = "accepted"
                except OSError as error:
                    outcome = f"{type(error).__name__} {error.winerror or error.errno}"
                sizes = {p.name: p.stat().st_size for p in probe.root.iterdir() if p.is_file()}
                os.remove(f"{letter}:/fill.bin")
                return {"outcome": outcome, "sizes": sizes}
            return inner

        def write_over(probe):
            with open(probe.root / "Notes.txt", "wb") as file:
                file.write(big)

        def write_beside(probe):
            new = probe.root / "Notes.txt.tmp"
            with open(new, "wb") as file:
                file.write(big)
            os.replace(new, probe.root / "Notes.txt")

        def read_large(probe):
            (probe.root / "Large.bin").read_bytes()

        run("full disk, written over", attempt(write_over), root=root)
        run("full disk, written beside", attempt(write_beside), root=root.with_name("Second.zip"))
        run("full disk, first read", attempt(read_large), root=root.with_name("Third.zip"))
    finally:
        commands.write_text(f'select vdisk file="{disk}"\ndetach vdisk\n', encoding="ascii")
        subprocess.run(["diskpart", "/s", str(commands)], check=False, timeout=120)


class Shipped:
    """The folder that ArcForge has today."""

    def __init__(self, archive):
        self.process = subprocess.Popen([str(ARCFORGE), "--archive-folder-helper"],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8")
        self.process.stdin.write(json.dumps({"open": str(archive)}) + "\n")
        self.process.stdin.flush()
        while True:
            reply = json.loads(self.process.stdout.readline())
            if "error" in reply:
                raise RuntimeError(reply["error"])
            if "path" in reply:
                break
        self.root = Path(reply["path"])

    def end(self):
        self.process.stdin.close()
        self.process.wait(60)


def leftovers():
    base = Path(os.environ["LOCALAPPDATA"], "ArcForge")
    return listing(base) if base.exists() else {}


def run_shipped(actions):
    """The same programs on the folder that ArcForge has today, a new one for each."""
    archive = WORK / "Archive.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as file:
        for path in sorted(SOURCE.rglob("*")):
            file.write(path, path.relative_to(SOURCE))
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    wanted = listing(SOURCE)
    for name, action in actions:
        record = {"name": f"read-only: {name}"}
        try:
            folder = Shipped(archive)
            try:
                record["result"] = action(folder)
            except Exception as error:
                record["refused"] = f"{type(error).__name__}: {error}"
            time.sleep(0.5)
            found = listing(folder.root)
            record["changed"] = {key: found.get(key) for key in sorted(set(found) | set(wanted))
                                 if found.get(key) != wanted.get(key)}
            folder.end()
            time.sleep(0.5)
            record["left after closing"] = leftovers()
        except Exception as error:
            record["failed"] = f"{type(error).__name__}: {error}"
            traceback.print_exc()
        results.append(record)
        print(json.dumps(record)[:900], flush=True)
    results.append({"name": "read-only: the archive",
                    "same": hashlib.sha256(archive.read_bytes()).hexdigest() == digest})


def main():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    make_source()
    (WORK / "new").mkdir()
    (WORK / "out").mkdir()
    (WORK / "new" / "Notes.txt").write_bytes(b"from another folder\r\n")
    actions = [
        ("written in place", in_place),
        ("written over", truncate),
        ("written beside, then renamed", write_and_rename),
        ("ReplaceFile with a backup", replace_file),
        ("the renames of Word", office_sequence),
        ("Notepad", typed(["notepad.exe"], "Notes", "notepad")),
    ]
    if VIM.exists():
        actions.append(("Vim", vim))
    if NOTEPADPP.exists():
        actions.append(("Notepad++", typed([NOTEPADPP, "-multiInst", "-nosession"], "Notepad++", "notepadpp")))
    if CODE.exists():
        actions.append(("Visual Studio Code", typed(
            [CODE, "--new-window", "--disable-workspace-trust", "--skip-welcome", "--skip-release-notes",
             f"--user-data-dir={WORK / 'code'}"], "Notes.txt", "vscode", 8.0)))
    if OFFICE.exists():
        actions.append(("LibreOffice", libreoffice))
    actions += [
        ("Explorer replaces a file", shell(SHELL_REPLACE)),
        ("Explorer renames a file", shell(SHELL_RENAME)),
        ("Explorer deletes a file", shell(SHELL_DELETE)),
        ("Explorer moves a file out", shell(SHELL_MOVE_OUT)),
        ("a folder is renamed", rename_folder),
        ("a folder is deleted", delete_folder),
    ]
    for name, action in actions:
        run(name, action)
    run("the archive changes too", together)
    crash()
    if ADMINISTRATOR:
        try:
            full_disk()
        except Exception as error:
            results.append({"name": "full disk", "failed": f"{type(error).__name__}: {error}"})
            traceback.print_exc()
    if ARCFORGE:
        shutil.rmtree(WORK / "out", ignore_errors=True)
        (WORK / "out").mkdir()
        try:
            run_shipped(actions)
        except Exception as error:
            results.append({"name": "read-only", "failed": f"{type(error).__name__}: {error}"})
            traceback.print_exc()
    (OUTPUT / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    (OUTPUT / "finished").touch()


main()
