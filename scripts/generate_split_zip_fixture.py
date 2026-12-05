"""Write the inputs of tests/fixtures/split-zip-sets.hex, and pack the sets.

The split ZIP sets (#491) were made in a Debian 12 container
(rust:1.100-bookworm) by two independent writers, Info-ZIP Zip 3.0
(Debian package zip 3.0-13+deb12u1) and zip4j 2.11.5 (libzip4j-java
2.11.5-1, run by OpenJDK 17), and read back by a third program, 7-Zip
26.02 (Debian package 7zip 22.01+really26.02+dfsg-0+deb12u1), which lists
and tests each set. 7-Zip writes no split ZIP: its `-v` switch cuts a ZIP
into numbered byte parts, which #84 reads.

    python3 scripts/generate_split_zip_fixture.py inputs in
    cd in
    find . -exec touch -t 202612011200 {} +
    TZ=UTC zip -q -X -n .bin -s 64k ../out/Field.zip -@ < field.txt
    TZ=UTC zip -q -X -fz -n .bin -s 64k ../out/Tide.zip -@ < tide.txt
    javac -cp /usr/share/java/zip4j.jar SplitZip4j.java
    TZ=UTC java -cp /usr/share/java/zip4j.jar:. SplitZip4j \\
        ../out/Harbor.zip Harbor $(cat harbor.txt)
    cd ../out
    for set in Field Tide Harbor; do 7zz t $set.zip; done
    python3 ../scripts/generate_split_zip_fixture.py pack \\
        ../split-zip-sets.hex Field.z01 Field.z02 Field.zip \\
        Tide.z01 Tide.zip Harbor.z01 Harbor.z02 Harbor.zip

`Field` is three files whose central directory starts in `Field.z02` and
ends in `Field.zip`; a stored file and a deflated one run from one file
into the next. `Tide` is a ZIP64 set of two files (`zip -fz`), its
central directory running from `Tide.z01` into `Tide.zip`. `Harbor` is
three files from zip4j, all stored, one file spanning all three.

The fixture holds each file as its name on a line of its own and then its
bytes compressed with raw DEFLATE, in hexadecimal: the parts are at least
64 KiB each, Info-ZIP's and zip4j's smallest split size, and their stored
files repeat a few lines, which compress well.
"""
import os
import sys
import zlib

# Each line of a filler file repeats after 64 lines.
FILLER_LINE = "survey line {:02d}: calm water, no ice\n"

# The sizes that make each set split as described above.
FIELD_SURVEY = 64800
FIELD_TIDE_TABLE = 60745
TIDE_HEIGHTS = 63600
HARBOR_SURVEY = 126500

ZIP4J_WRITER = """import java.io.File;
import java.util.ArrayList;
import java.util.List;
import net.lingala.zip4j.ZipFile;
import net.lingala.zip4j.model.ZipParameters;
import net.lingala.zip4j.model.enums.CompressionMethod;

/** Writes a stored split ZIP of 64 KiB parts with zip4j: args are the
 * archive, the folder and the names of its files in the order to add
 * them, which keep the folder's name before theirs. */
public class SplitZip4j {
    public static void main(String[] args) throws Exception {
        ZipParameters parameters = new ZipParameters();
        parameters.setCompressionMethod(CompressionMethod.STORE);
        File folder = new File(args[1]);
        parameters.setRootFolderNameInZip(folder.getName());
        List<File> files = new ArrayList<>();
        for (int i = 2; i < args.length; i++) {
            files.add(new File(folder, args[i]));
        }
        new ZipFile(args[0]).createSplitZipFile(files, parameters, true, 65536);
    }
}
"""


def write(path, text):
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path, "w", newline="\n") as f:
        f.write(text)


def filler(size):
    text = []
    written = 0
    line = 0
    while written < size:
        part = FILLER_LINE.format(line % 64)[: size - written]
        text.append(part)
        written += len(part)
        line += 1
    return "".join(text)


def readings(rows):
    lines = ["time,depth_m,temperature_c"]
    x = 491
    for row in range(rows):
        x = (x * 1103515245 + 12345) & 0xFFFFFFFF
        lines.append(f"{row:04d},{(x >> 16) % 400 / 10:.1f},{4 + (x >> 8) % 90 / 10:.1f}")
    return "\n".join(lines) + "\n"


def logs(folder, count, word):
    names = []
    for i in range(1, count + 1):
        name = f"{word}-{i:02d}.txt"
        write(os.path.join(folder, name), f"{word} {i}: station visited, water calm\n" * (i % 3 + 1))
        names.append(name)
    return names


def inputs(root):
    field = os.path.join(root, "Field Notes")
    write(os.path.join(field, "survey.bin"), filler(FIELD_SURVEY))
    write(os.path.join(field, "readings.csv"), readings(400))
    field_logs = logs(field, 24, "log")
    write(os.path.join(field, "tide-table.bin"), filler(FIELD_TIDE_TABLE))
    listed = ["Field Notes/", "Field Notes/survey.bin", "Field Notes/readings.csv"]
    listed += [f"Field Notes/{name}" for name in field_logs]
    listed.append("Field Notes/tide-table.bin")
    write(os.path.join(root, "field.txt"), "\n".join(listed) + "\n")

    tide = os.path.join(root, "Tide")
    write(os.path.join(tide, "heights.bin"), filler(TIDE_HEIGHTS))
    tide_notes = logs(tide, 12, "note")
    listed = ["Tide/", "Tide/heights.bin"] + [f"Tide/{name}" for name in tide_notes]
    write(os.path.join(root, "tide.txt"), "\n".join(listed) + "\n")

    harbor = os.path.join(root, "Harbor")
    write(os.path.join(harbor, "readings.csv"), readings(200))
    write(os.path.join(harbor, "survey.bin"), filler(HARBOR_SURVEY))
    harbor_logs = logs(harbor, 16, "log")
    write(os.path.join(root, "harbor.txt"), " ".join(["readings.csv", "survey.bin"] + harbor_logs) + "\n")
    write(os.path.join(root, "SplitZip4j.java"), ZIP4J_WRITER)


def pack(output, files):
    lines = []
    for path in files:
        with open(path, "rb") as f:
            data = f.read()
        compressor = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed = (compressor.compress(data) + compressor.flush()).hex()
        lines.append(os.path.basename(path))
        lines += [packed[at : at + 96] for at in range(0, len(packed), 96)]
    write(output, "\n".join(lines) + "\n")


if __name__ == "__main__":
    if sys.argv[1:2] == ["inputs"] and len(sys.argv) == 3:
        inputs(sys.argv[2])
    elif sys.argv[1:2] == ["pack"] and len(sys.argv) > 3:
        pack(sys.argv[2], sys.argv[3:])
    else:
        sys.exit("usage: generate_split_zip_fixture.py inputs DIR | pack OUT FILE...")
