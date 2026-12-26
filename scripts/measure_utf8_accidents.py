#!/usr/bin/env python3
"""Count how often a word in an older encoding is valid UTF-8 by accident.

ArcForge reads a filename without a recorded encoding as UTF-8 when its bytes
are valid UTF-8 (#1110). This script measures the risk. Each word is encoded in
the DOS and Windows code pages of its language, and the bytes are read as
strict UTF-8. docs/filename-codecs.md has the result.

    python3 -I scripts/measure_utf8_accidents.py LANGUAGE=FILE ...

LANGUAGE is one of the names in ENCODINGS. FILE is a UTF-8 word list with one
word a line, a hunspell .dic file (what follows "/" is left out), the dict.txt
of jieba (what follows the first space is left out), or a dictionary of SKK
(.euc, whose readings and candidates are both used).
"""

import collections
import random
import sys
import unicodedata

ENCODINGS = {
    "Russian": ("cp866", "cp1251"),
    "German": ("cp850", "cp1252"),
    "Polish": ("cp852", "cp1250"),
    "Greek": ("cp737", "cp1253"),
    "Japanese": ("cp932",),
    "Chinese": ("cp936", "cp950"),
    "Korean": ("cp949",),
}
# The numbers of characters outside ASCII that have a column of their own.
COLUMNS = (1, 2, 3, 4)


def words(path):
    skk = path.endswith(".euc")
    with open(path, encoding="euc_jp" if skk else "utf-8", errors="ignore") as lines:
        for line in lines:
            line = line.strip()
            if skk:
                if line.startswith(";;") or "/" not in line:
                    continue
                reading, _, rest = line.partition(" ")
                yield reading.rstrip("abcdefghijklmnopqrstuvwxyz")
                yield from (word.partition(";")[0] for word in rest.strip("/").split("/"))
            else:
                yield unicodedata.normalize("NFC", line.partition("/")[0].partition(" ")[0])


def accidents(names, encoding):
    """The names that the encoding has, and those of them that are UTF-8, by
    the number of characters that UTF-8 makes of them."""
    total = 0
    found = collections.Counter()
    examples = {}
    for name in names:
        try:
            data = name.encode(encoding)
        except UnicodeEncodeError:
            continue
        if data.isascii():
            continue
        total += 1
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            continue
        count = sum(character >= "\x80" for character in text)
        found[count] += 1
        examples.setdefault(count, (name, text))
    return total, found, examples


def main():
    print("| Language | Encoding | Form | Names | UTF-8 by accident | 1 | 2 | 3 | 4 or more |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    shown = []
    for argument in sys.argv[1:]:
        language, _, path = argument.partition("=")
        listed = sorted({word for word in words(path) if word and not word.isascii()})
        forms = {"words": listed}
        if any(word.upper() != word for word in listed):
            forms["capitals"] = sorted({word.upper() for word in listed})
        draw = random.Random(1110)
        forms["two words"] = [
            f"{draw.choice(listed)} {draw.choice(listed)}" for _ in range(len(listed))
        ]
        for encoding in ENCODINGS[language]:
            for form, names in forms.items():
                total, found, examples = accidents(names, encoding)
                more = sum(count for number, count in found.items() if number >= COLUMNS[-1])
                cells = [found[number] for number in COLUMNS[:-1]] + [more]
                share = 100 * sum(found.values()) / total
                print(
                    f"| {language} | {encoding} | {form} | {total:,} | {share:.3f}% |",
                    " | ".join(f"{100 * cell / total:.4f}%" if cell else "0" for cell in cells),
                    "|",
                )
                shown += [
                    f"{language} {encoding} {form} {number}: {name} -> {text}"
                    for number, (name, text) in sorted(examples.items())
                ]
    print("\n".join(shown), file=sys.stderr)


if __name__ == "__main__":
    main()
