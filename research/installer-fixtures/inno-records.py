"""List the records of Inno Setup's setup data from the author's structure units.

Each argument is NAME=FILE, where FILE is Projects/Struct.pas (older tags) or
Projects/Src/Shared.Struct.pas (newer tags) of the issrc repository at the tag
of a release. NAME+ansi=FILE adds the build without Unicode, which releases had
up to 5.6.1. The output is tests/fixtures/inno/records.txt, which the tests
use to write setup data. ArcForge's reader has its own description of the same
records, so a mistake in either one makes the tests fail.
"""
import re
import sys

BASIC = {
    "integer": 4, "longint": 4, "cardinal": 4, "dword": 4, "int32": 4, "uint32": 4, "hkey": 4,
    "word": 2, "smallint": 2, "byte": 1, "boolean": 1, "int64": 8, "integer64": 8,
    "tfiletime": 8, "tsha1digest": 20, "tsha256digest": 32, "tguid": 16, "ansichar": 1,
}
# Fields that a test sets or reads. The others are written as zeros.
NAMED = re.compile(
    r"^(AppName|AppVersion|SevenZipLibraryName|CompiledCodeText|LeadBytes|LanguageID|"
    r"LanguageCodePage|Num\w+|Password\w+|"
    r"Encryption\w+|SlicesPerDisk|CompressMethod|Options|SourceFilename|DestName|Components|"
    r"Tasks|Languages|Check|AfterInstall|BeforeInstall|MinVersion|OnlyBelowVersion|"
    r"LocationEntry|Attribs|Bitness|FileType|FirstSlice|LastSlice|StartOffset|ChunkSuboffset|"
    r"OriginalSize|ChunkCompressedSize|SHA1Sum|SHA256Sum|TimeStamp|FileVersion\w+|Flags|Sign)$")
BITS = {
    "Header": ("shPassword", "shEncryptionUsed"),
    "File": ("foDontCopy", "fo32Bit", "fo64Bit", "foDownload", "foExtractArchive"),
}


def prepared(source, unicode):
    """The declarations for one build: no comments, one branch of each $IFDEF."""
    out, keep = [], [True]
    pattern = r"\{\$(IFDEF|IFNDEF|ELSE|ENDIF)\s*(\w*)[^}]*\}|\{[^}]*\}|//[^\n]*|[^{/]+|/"
    for found in re.finditer(pattern, source):
        word, name = found.group(1), found.group(2)
        if word in ("IFDEF", "IFNDEF"):
            keep.append(((name.upper() == "UNICODE") == unicode) == (word == "IFDEF"))
        elif word == "ELSE":
            keep[-1] = not keep[-1]
        elif word == "ENDIF":
            keep.pop()
        elif all(keep) and not found.group(0).startswith(("{", "//")):
            out.append(found.group(0))
    return " ".join("".join(out).split())


class Unit:
    def __init__(self, source, unicode):
        self.text = prepared(source, unicode)
        self.types = {}
        for name, body in re.findall(r"\b(T\w+) = ((?:packed )?record .*?end|[^;]+);", self.text):
            self.types[name.lower()] = body

    def members(self, body):
        """The names of an enumeration with their values."""
        values, value = {}, 0
        for item in body.strip("() ").split(","):
            name, _, given = item.partition("=")
            value = int(given) if given.strip() else value
            values[name.strip()] = value
            value += 1
        return values

    def enumeration(self, kind):
        body = self.types.get(kind.lower(), kind).strip()
        return self.members(body) if body.startswith("(") else None

    def size(self, kind):
        kind = kind.strip()
        lower = kind.lower()
        if lower in BASIC:
            return BASIC[lower]
        if found := re.match(r"(?:packed )?set of (.+)", kind):
            if found.group(1).lower() == "ansichar":
                return 32
            count = max(self.enumeration(found.group(1)).values()) + 1
            size = (count + 7) // 8
            return 4 if size == 3 else size
        if found := re.match(r"array\[0\.\.(\d+)\] of (\w+)", kind):
            return (int(found.group(1)) + 1) * self.size(found.group(2))
        if found := re.match(r"(?:packed )?record (.*)end", kind):
            return sum(size for _, size, _ in self.fields(found.group(1)))
        if kind.startswith("("):
            return 1
        return self.size(self.types[lower])

    def fields(self, body):
        for names, kind in re.findall(r"([\w, ]+): (.+?)(?:; ?|$)", body):
            for name in names.split(","):
                name, lower = name.strip().replace("SourceTimeStamp", "TimeStamp"), kind.strip().lower()
                if lower in ("string", "ansistring"):
                    yield name, None, "s" if lower == "string" else "a"
                elif self.types.get(lower, "").startswith("packed record ISSigAllowedKeys"):
                    yield from self.fields(self.types[lower][len("packed record "):-len("end")])
                else:
                    yield name, self.size(kind), ""

    def record(self, name):
        body = self.types.get(f"TSetup{name}".lower())
        return None if body is None else body[body.index("record ") + 7:-3]

    def describe(self, name):
        words = []
        for field, size, kind in self.fields(self.record(name)):
            named = NAMED.match(field)
            if named:
                words.append([f"{field}:{kind or size}", "", 0])
            elif words and words[-1][1] == (kind or "+"):
                words[-1][2] += size or 1
            else:
                words.append(["", kind or "+", size or 1])
        return " ".join(text or (f"+{count}" if kind == "+" else f"{count}{kind}")
                        for text, kind, count in words)

    def bits(self, name):
        kinds = {"Header": "TSetupHeaderOption", "File": "TSetupFileEntryOption"}
        values = self.enumeration(kinds[name])
        if values is None:
            values = self.members(re.search(r"Options: set of (\([^)]*\))",
                                            self.record("FileEntry")).group(1))
        return " ".join(f"{bit}={values[bit]}" for bit in BITS[name] if bit in values)

    def flags(self):
        kind = re.search(r"Flags: set of (\([^)]*\)|\w+)", self.record("FileLocationEntry"))
        values = self.enumeration(kind.group(1))
        return " ".join(f"{re.sub('^flo|^fo', '', name)}={value}" for name, value in values.items())


RECORDS = ("Header", "EncryptionHeader", "LanguageEntry", "CustomMessageEntry", "PermissionEntry",
           "TypeEntry", "ComponentEntry", "TaskEntry", "DirEntry", "ISSigKeyEntry", "FileEntry",
           "FileLocationEntry", "IconEntry", "IniEntry", "RegistryEntry", "DeleteEntry", "RunEntry")


def main():
    print("# Written by research/installer-fixtures/inno-records.py from the structure units of")
    print("# Inno Setup. NAME:s is a String, NAME:a an AnsiString and NAME:4 a field of 4 bytes.")
    print("# 9s, 2a and +12 are fields without a use in the tests. A section has only the records")
    print("# that differ from the ones of the section behind the <.")
    known, before = {}, None
    for argument in sys.argv[1:]:
        name, _, path = argument.partition("=")
        name, _, ansi = name.partition("+")
        with open(path, encoding="utf-8-sig", errors="replace") as file:
            source = file.read()
        for unicode in [True, False] if ansi else [True]:
            unit = Unit(source, unicode)
            lines = {record: unit.describe(record) for record in RECORDS if unit.record(record)}
            lines["HeaderBits"] = unit.bits("Header")
            lines["FileBits"] = unit.bits("File")
            lines["LocationBits"] = unit.flags()
            title = name if unicode else f"{name} ANSI"
            parent = before if unicode else name
            print(f"[{title} < {parent}]" if parent else f"[{title}]")
            for record, line in lines.items():
                if known.get(parent, {}).get(record) != line:
                    print(record, line)
            known[title] = lines
        before = name


if __name__ == "__main__":
    main()
