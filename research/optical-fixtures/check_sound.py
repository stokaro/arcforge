"""Compare the tracks of audio CUE sheets with cuetools, shntool and libMirage.

Run with Python 3, ffmpeg, cuetools, shntool and gir1.2-mirage-3.2. Set AFC to
the built CLI or put it on PATH. The sound is synthetic and stays in a
temporary folder. Python's wave module and FFmpeg write the sound files, so
their headers do not come from ArcForge.
"""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import wave

FRAME = 2352
# Tracks at 0, 3 and 6 seconds. The last two have a pregap in the file, and
# the recording ends 100 samples after a CD frame.
SHEET = """PERFORMER "Example"
TITLE "Concert"
FILE "{name}" {kind}
  TRACK 01 AUDIO
    TITLE "One"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Two"
    INDEX 00 00:02:10
    INDEX 01 00:03:00
  TRACK 03 AUDIO
    TITLE "Three"
    INDEX 00 00:05:20
    INDEX 01 00:06:00
"""


def pcm(label, frames, extra=0):
    return hashlib.shake_256(label.encode()).digest(frames * FRAME + extra)


class Sound(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        afc = shutil.which(os.environ.get("AFC", "afc"))
        self.assertIsNotNone(afc, "Set AFC to the built afc executable")
        self.afc = Path(afc).resolve()

    def run_in(self, *args, stdin=None):
        return subprocess.run(
            args, cwd=self.root, env=dict(os.environ, LC_ALL="C"), input=stdin,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True,
        ).stdout

    def write(self, name, samples):
        with wave.open(str(self.root / name), "wb") as out:
            out.setnchannels(2)
            out.setsampwidth(2)
            out.setframerate(44100)
            out.writeframes(samples)

    def samples(self, path):
        with wave.open(str(path), "rb") as sound:
            self.assertEqual(sound.getparams()[:3], (2, 2, 44100))
            return sound.readframes(sound.getnframes())

    def arcforge(self, sheet):
        out = self.root / (Path(sheet).stem + " tracks")
        self.run_in(str(self.afc), "extract", sheet, "--output", str(out))
        return sorted(out.rglob("Track *"))

    def test_one_wave_file(self):
        samples = pcm("concert", 9 * 75, 400)
        self.write("Concert.wav", samples)
        # FFmpeg adds a LIST chunk before the samples.
        self.run_in(
            "ffmpeg", "-i", "Concert.wav", "-metadata", "title=odd", "-c:a",
            "pcm_s16le", "FFmpeg.wav",
        )
        for name in ("Concert.wav", "FFmpeg.wav"):
            stem = Path(name).stem
            sheet = self.root / f"{stem}.cue"
            sheet.write_text(SHEET.format(name=name, kind="WAVE"))
            tracks = [self.samples(t) for t in self.arcforge(sheet.name)]
            self.assertTrue(b"".join(tracks) == samples)
            # A gap belongs to the track before it by default there too.
            points = self.run_in("cuebreakpoints", sheet.name)
            split = self.root / f"{stem} split"
            split.mkdir()
            self.run_in("shnsplit", "-d", str(split), "-o", "wav", name, stdin=points)
            wanted = [self.samples(t) for t in sorted(split.iterdir())]
            self.assertEqual(len(wanted), 3)
            self.assertTrue(tracks == wanted)

    def test_libmirage_starts_tracks_at_the_same_samples(self):
        import wrappers

        samples = pcm("mirage", 9 * 75)
        self.write("Disc.wav", samples)
        sheet = self.root / "Disc.cue"
        sheet.write_text(SHEET.format(name="Disc.wav", kind="WAVE"))
        tracks = [self.samples(t) for t in self.arcforge(sheet.name)]
        read = wrappers.mirage_read(sheet)
        self.assertEqual([t[0] for t in read], [1, 2, 3])
        self.assertEqual([t[4] for t in read], [0, 225, 450])
        for ours, theirs in zip(tracks, read):
            # libMirage keeps a pregap apart from both tracks.
            self.assertTrue(theirs[2] and ours.startswith(theirs[2]))

    def test_aiff(self):
        samples = pcm("aiff", 9 * 75)
        self.write("in.wav", samples)
        for name, codec, extension in [
            ("big.aiff", "pcm_s16be", ".aiff"),
            ("little.aiff", "pcm_s16le", ".wav"),
        ]:
            self.run_in("ffmpeg", "-i", "in.wav", "-c:a", codec, "-f", "aiff", name)
            sheet = self.root / f"{Path(name).stem}.cue"
            sheet.write_text(SHEET.format(name=name, kind="AIFF"))
            tracks = self.arcforge(sheet.name)
            self.assertEqual({t.suffix for t in tracks}, {extension})
            raw = [
                self.run_in("ffmpeg", "-i", str(t), "-f", "s16le", "-c:a", "pcm_s16le", "-")
                for t in tracks
            ]
            self.assertEqual([len(t) // FRAME for t in raw], [225, 225, 225])
            self.assertTrue(b"".join(raw) == samples)

    def test_one_file_per_track(self):
        # Exact Audio Copy's sheet for files with the gaps at their ends.
        sounds = [pcm(f"track {n}", 200 + n, 40) for n in range(3)]
        lines = []
        for n, sound in enumerate(sounds, 1):
            self.write(f"0{n}.wav", sound)
            lines.append(f'FILE "0{n}.wav" WAVE')
            if n == 1:
                lines.append("  TRACK 01 AUDIO")
            lines.append("    INDEX 01 00:00:00")
            if n < 3:
                lines += [f"  TRACK 0{n + 1} AUDIO", "    INDEX 00 00:02:30"]
        (self.root / "Album.cue").write_text("\n".join(lines) + "\n")
        tracks = [self.samples(t) for t in self.arcforge("Album.cue")]
        self.assertTrue(tracks == sounds)

    def test_one_file_per_track_with_the_gaps_at_their_starts(self):
        # A hidden song in a file of its own, then a gap before track 2.
        hidden, first, second = pcm("0", 90), pcm("1", 200, 40), pcm("2", 210)
        for n, sound in enumerate((hidden, first, second)):
            self.write(f"0{n}.wav", sound)
        (self.root / "Album.cue").write_text(
            'FILE "00.wav" WAVE\n  TRACK 01 AUDIO\n    INDEX 00 00:00:00\n'
            'FILE "01.wav" WAVE\n    INDEX 01 00:00:00\n'
            'FILE "02.wav" WAVE\n  TRACK 02 AUDIO\n    INDEX 00 00:00:00\n'
            "    INDEX 01 00:00:33\n"
        )
        tracks = [self.samples(t) for t in self.arcforge("Album.cue")]
        gap = 33 * FRAME
        self.assertTrue(tracks == [hidden, first + second[:gap], second[gap:]])


if __name__ == "__main__":
    unittest.main()
