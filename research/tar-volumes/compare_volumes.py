#!/usr/bin/env python3
"""Compare how ArcForge and GNU tar read the volumes of `tar --multi-volume`.

Makes random trees, writes each as a set with GNU tar 1.35, and extracts it with
GNU tar and with afc, from the first volume, the last one and one between them.
Then a volume is taken away, and one is replaced by that of another set. afc has
to say so: files that are missing or mixed up with exit code 0 and no warning
are an error, unless GNU tar cannot tell either.

    python3 -I research/tar-volumes/compare_volumes.py AFC [SETS] [SEED]
"""

import collections
import os
import random
import shutil
import subprocess
import sys
import tempfile

ENVIRONMENT = dict(os.environ, LC_ALL="C.UTF-8", TZ="UTC")


def tree(chance, root, prefix):
    """Files of all sizes, folders, links and long names, in a random order."""
    folders = [""]
    files = []
    for number in range(chance.randint(3, 40)):
        folder = chance.choice(folders)
        name = f"{prefix}{number}"
        if chance.random() < 0.15:
            name += "-" + "long" * chance.randint(20, 35)
        elif chance.random() < 0.1:
            name += "-été"
        path = os.path.join(folder, name)
        full = os.path.join(root, path)
        kind = chance.random()
        if kind < 0.12:
            os.mkdir(full)
            folders.append(path)
        elif kind < 0.2 and files:
            os.symlink(os.path.relpath(chance.choice(files), folder or "."), full)
        elif kind < 0.25 and files:
            os.link(os.path.join(root, chance.choice(files)), full)
        else:
            size = chance.choice([0, 1, 511, 512, 513, chance.randint(0, 9000), chance.randint(0, 60000)])
            with open(full, "wb") as file:
                if chance.random() < 0.1:
                    file.truncate(300_000)
                    file.seek(chance.randint(0, 200_000))
                file.write(chance.randbytes(size))
            files.append(path)


def contents(root):
    found = {}
    for folder, folders, files in os.walk(root):
        for name in folders + files:
            full = os.path.join(folder, name)
            path = os.path.relpath(full, root)
            if os.path.islink(full):
                found[path] = ("link", os.readlink(full))
            elif os.path.isdir(full):
                found[path] = ("folder",)
            else:
                with open(full, "rb") as file:
                    found[path] = ("file", file.read())
    return found


def run(command, folder):
    return subprocess.run(command, cwd=folder, env=ENVIRONMENT, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)


def write_set(source, folder, options):
    os.mkdir(folder)
    names = [f"--file={folder}/v-{number}.tar" for number in range(1, 400)]
    done = run(["tar", "--sort=name", *options, "-c", "-M", *names, "."], source)
    volumes = [f"v-{number}.tar" for number in range(1, 400) if os.path.exists(f"{folder}/v-{number}.tar")]
    return volumes if done.returncode == 0 else []


class Work:
    def __init__(self, afc):
        self.afc = os.path.abspath(afc)
        self.root = tempfile.mkdtemp()
        self.counts = collections.Counter()
        self.errors = []

    def fresh(self, name):
        path = os.path.join(self.root, name)
        shutil.rmtree(path, ignore_errors=True)
        return path

    def extract(self, folder, volume):
        """What afc writes, its exit code and what it says."""
        out = self.fresh("out")
        done = run([self.afc, "extract", os.path.join(folder, volume), "-o", out], self.root)
        found = contents(out) if os.path.isdir(out) else {}
        return found, done.returncode, done.stdout.decode(errors="replace")

    def read(self, case, expected, folder, volumes, chance):
        if len(volumes) == 1:
            self.counts["one volume"] += 1
            return
        chosen = {volumes[0], volumes[-1], chance.choice(volumes)}
        for volume in sorted(chosen):
            found, code, text = self.extract(folder, volume)
            if found == expected and code == 0:
                self.counts["equal"] += 1
                if "Nothing in the volume" in text:
                    self.counts["equal, with a note that only a name joins two volumes"] += 1
            elif code == 0:
                self.counts["WRONG WITH EXIT CODE 0"] += 1
                self.errors.append(f"{case} {volume}: {text.splitlines()[-2:]}")
            else:
                self.counts["not read"] += 1
                self.errors.append(f"{case} {volume}: {code} {text.strip().splitlines()[-3:]}")

    def tar(self, folder, volumes):
        out = self.fresh("reference")
        os.mkdir(out)
        done = run(["tar", "-xM", *[f"--file={folder}/{volume}" for volume in volumes]], out)
        return contents(out), done.returncode

    def damaged(self, what, case, expected, folder, volumes, rest):
        """A set with a missing or wrong volume must not look whole."""
        for volume in volumes:
            found, code, text = self.extract(folder, volume)
            if code != 0:
                self.counts[f"{what}: said by the exit code"] += 1
            elif found == expected:
                self.counts[f"{what}: nothing lost"] += 1
            elif "Warning" in text:
                self.counts[f"{what}: said in a warning"] += 1
            elif (found, 0) == self.tar(folder, rest[rest.index(volume):] if "away" in what else rest):
                self.counts[f"{what}: no header says it, and tar reads the same"] += 1
            elif (found, 0) == self.tar(folder, [volume]):
                self.counts[f"{what}: the file is an archive of its own, without a mark"] += 1
            else:
                self.counts[f"{what}: NOT SAID"] += 1
                self.errors.append(f"{case} {what} {volume}: {text.splitlines()[-2:]}")


def main():
    work = Work(sys.argv[1])
    sets = int(sys.argv[2]) if len(sys.argv) > 2 else 300
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1113
    print(run(["tar", "--version"], "/").stdout.decode().splitlines()[0], f"- {sets} sets, seed {seed}")
    for number in range(sets):
        chance = random.Random(seed * 1_000_003 + number)
        options = [f"--format={chance.choice(['gnu', 'posix'])}", "-L", str(chance.choice([20, 30, 50]))]
        if chance.random() < 0.3:
            options += ["-V", "Set"]
        if chance.random() < 0.3:
            options.append("-S")
        case = f"set {number} {' '.join(options)}"
        made = []
        for prefix in "ab":
            source = work.fresh("source-" + prefix)
            os.mkdir(source)
            tree(chance, source, prefix)
            made.append((contents(source), work.fresh("set-" + prefix)))
            made[-1] += (write_set(source, made[-1][1], options),)
        expected, folder, volumes = made[0]
        if not volumes:
            work.counts["not written by tar"] += 1
            continue
        equal = work.tar(folder, volumes)[0] == expected
        work.counts["tar reads it back" if equal else "tar does not read it back"] += 1
        work.read(case if equal else case + " (nor does tar)", expected, folder, volumes, chance)
        if len(volumes) > 1 and made[1][2]:
            taken = chance.choice(volumes)
            path = os.path.join(folder, taken)
            os.rename(path, path + ".away")
            work.damaged("a volume away", case, expected, folder,
                         [volume for volume in {volumes[0], volumes[-1]} if volume != taken],
                         [volume for volume in volumes if volume != taken])
            other = made[1][2][min(volumes.index(taken), len(made[1][2]) - 1)]
            shutil.copyfile(os.path.join(made[1][1], other), path)
            work.damaged("a volume of another set", case, expected, folder, sorted({volumes[0], volumes[-1]}), volumes)
    for what, count in sorted(work.counts.items()):
        print(f"{count:6} {what}")
    for error in work.errors:
        print(error)
    shutil.rmtree(work.root)
    sys.exit(any(what.isupper() or "NOT SAID" in what or "WRONG" in what for what in work.counts))


if __name__ == "__main__":
    main()
