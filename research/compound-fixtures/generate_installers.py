"""Generate unsigned, inert test databases for ArcForge with msitools 0.106.

Run in a new directory. No installation, administrative extraction or custom
action is run. Only test text files ever go into these packages.
"""
from pathlib import Path
import os
import shutil
import subprocess
import sys


def run(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE).stdout


def export(package, table):
    return run("msiinfo", "export", package, table).decode("utf-8").splitlines()


def add_table(package, name, lines):
    path = Path(name + ".idt")
    path.write_bytes(("\r\n".join(lines) + "\r\n").encode())
    run("msibuild", package, "-i", path)


def verify(package):
    target = Path("extracted-" + package)
    target.mkdir()
    run("msiextract", "-C", target, package)
    for name, source in [("Read me.txt", "first.txt"), ("Docs/Guide.txt", "second.txt")]:
        assert (target / "Field Notes" / name).read_bytes() == Path(source).read_bytes()


def main():
    directory = Path(sys.argv[1])
    directory.mkdir()
    source = Path(__file__).with_name("notes.wxs").resolve().read_text()
    os.chdir(directory)
    Path("first.txt").write_bytes(b"Read me.\n")
    Path("second.txt").write_bytes(b"The second file.\n")
    for item in ["first.txt", "second.txt"]:
        os.utime(item, (1735787046, 1735787046))
    Path("embedded.wxs").write_text(source)
    Path("external.wxs").write_text(source.replace('EmbedCab="yes"', 'EmbedCab="no"'))
    for mode in ["embedded", "external"]:
        run("wixl", "-o", mode + ".msi", mode + ".wxs")
    Path("notes.cab").write_bytes(run("msiinfo", "extract", "embedded.msi", "notes.cab"))
    for table, records in {
        "Environment": [
            "Environment\tName\tValue\tComponent_", "s72\tl255\tL255\ts72",
            "Environment\tEnvironment", "EnvExample\t=FIELD_NOTES\t[NOTES]\tMain"],
        "ServiceInstall": [
            "ServiceInstall\tName\tDisplayName\tServiceType\tStartType\tErrorControl\tLoadOrderGroup\tDependencies\tStartName\tPassword\tArguments\tComponent_\tDescription",
            "s72\ts255\tL255\ti4\ti4\ti4\tS255\tS255\tS255\tS255\tS255\ts72\tL255",
            "ServiceInstall\tServiceInstall",
            "Sample\tSampleName\tExample only\t16\t3\t1\t\t\t\t\t\tMain\tRead-only data"],
        "Shortcut": [
            "Shortcut\tDirectory_\tName\tComponent_\tTarget\tArguments\tDescription\tHotkey\tIcon_\tIconIndex\tShowCmd\tWkDir",
            "s72\ts72\tl128\ts72\ts72\tS255\tL255\tI2\tS72\tI2\tI2\tS72",
            "Shortcut\tShortcut", "GuideLink\tNOTES\tGuide\tHelp\t[#Guide]\t\t\t\t\t\t\t"],
        "CustomAction": [
            "Action\tType\tSource\tTarget", "s72\ti2\tS72\tL0", "CustomAction\tAction",
            "ExampleOnly\t51\tTESTPROPERTY\t[NOTES]"],
    }.items():
        add_table("embedded.msi", table, records)
        actual = [line.rstrip("\t") for line in export("embedded.msi", table)[3:]]
        assert actual == [line.rstrip("\t") for line in records[3:]], (table, actual)
    verify("embedded.msi")
    verify("external.msi")

    # The same two members in a single uncompressed CFDATA block.
    shutil.copy2("first.txt", "ReadMe")
    shutil.copy2("second.txt", "Guide")
    run("gcab", "-c", "stored.cab", "ReadMe", "Guide")
    Path("stored-check").mkdir()
    run("cabextract", "-q", "-d", "stored-check", "stored.cab")
    for item in ["ReadMe", "Guide"]:
        assert (Path("stored-check") / item).read_bytes() == Path(item).read_bytes()

    for package in ["module.msm", "loose.msi"]:
        run("msibuild", package, "-s", "Field Notes", "ArcForge", "Intel;1033",
            "{9147907C-FC00-4886-BC33-246443D733A9}")
        for table in ["Directory", "Component", "File"]:
            data = export("embedded.msi", table)
            if table == "File":
                if package.endswith(".msm"):
                    data = [line.replace("\t512\t","\t16384\t") for line in data]
                else:
                    data = data[:3] + ["ReadMe\tMain\tREADME.TXT|Read me.txt\t9\t\t\t8192\t1"]
            if package.endswith(".msi"):
                if table == "Directory":
                    data = data[:3] + ["TARGETDIR\t\tSourceDir"]
                if table == "Component":
                    data = data[:3] + [data[3].replace("\tNOTES\t","\tTARGETDIR\t")]
            add_table(package, table, data)
    add_table("module.msm", "ModuleSignature", [
        "ModuleID\tLanguage\tVersion", "s72\ti2\ts32",
        "ModuleSignature\tModuleID\tLanguage", "FieldNotes\t1033\t1.0.0"])
    run("msibuild", "module.msm", "-a", "MergeModule.CABinet", "notes.cab")
    assert run("msiinfo","extract","module.msm","MergeModule.CABinet") == Path("notes.cab").read_bytes()
    add_table("loose.msi", "Media", export("external.msi","Media")[:3] + ["1\t1\t\t\t\t"])
    shutil.copyfile("first.txt", "Read me.txt")
    for package in ["embedded.msi", "external.msi", "module.msm", "loose.msi"]:
        print(package, export(package, "File")[3:])


if __name__ == "__main__":
    main()
