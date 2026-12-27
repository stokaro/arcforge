#!/usr/bin/env python3
"""Test the rule for glyph numbers in crates/pdf/src/fonts.rs of stokaro/uturis.

A PDF can have the glyph numbers and widths of a font that it does not
contain. This script writes random texts with one version of a font, reads the
numbers in another version, and counts the texts in which the rule would show
a wrong character. It also counts how much the rule shows with the right
version.

A glyph that has no character in the installed font is counted separately. In the
files of 2026-12-25 this is one early Noto Sans, whose character map lacks the
digits.

    python3 glyph_numbers.py font.ttf [...more versions and families]

Every two files with the same family name are compared, in both directions.
It needs fontTools. The files of 2026-12-25 were all versions in the history
of github.com/google/fonts of the regular fonts of 50 families that had static
files there, such as Asap, Comfortaa, Lato, Merriweather, Noto Sans, Open Sans,
Roboto and Ubuntu. `git log -- ofl/asap/Asap-Regular.ttf` in that repository
lists the versions of one.
"""

import collections
import itertools
import random
import string
import sys
from bisect import bisect_left, bisect_right
from pathlib import Path

from fontTools.ttLib import TTFont

NEAR = 32
TEXTS = {
    "English": "The quick brown fox jumps over the lazy dog and runs away from it",
    "Numbers": "Invoice No. 1234567890 total € 12,50 – £ 3.99 “quoted” ‘x’ • 50% §4 ±3 ×2 ½",
    "French": "Où est la forêt ? L'élève a reçu une très belle œuvre à Noël, bientôt août naïf",
    "German": "Größe über Straße, schöne Mädchen müßig Ärger Öl Übung",
    "Spanish": "El niño comió pingüinos según él, ¿cuándo? ¡mañana! corazón árbol",
    "Portuguese": "A avó não está à procura de pão, três irmãos lêem ações às vezes",
    "Italian": "Perché la città è così più bella, virtù però",
    "Polish": "Zażółć gęślą jaźń, łódź się świeci ćma",
    "Czech": "Příliš žluťoučký kůň úpěl ďábelské ódy",
    "Turkish": "Şirket için güneş ışığı çağrı değil",
    "Romanian": "Românească știință și țară, înșelăciune",
    "Hungarian": "Árvíztűrő tükörfúrógép",
    "Swedish": "Åsa kör på väg för höst",
    "Danish": "Rødgrød med fløde på åen, æble",
    "Icelandic": "Þórður á það",
    "Latvian": "Ķēniņš ģērbj šūpoles ļoti čakli",
    "Vietnamese": "Tiếng Việt có dấu, những người đã được",
    "Russian": "Съешь же ещё этих мягких французских булок да выпей чаю",
    "Ukrainian": "Щастя їжак єдиний ґанок від п'яти",
    "Bulgarian": "Щъркел жълт юноша",
    "Greek": "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία, άνθρωπος έργο ήλιος ίδιος όνομα ύδωρ ώρα",
}
SIZES = (1, 3, 8, 20, 60)
LETTERS = string.ascii_letters + string.digits
ASCII = LETTERS + string.punctuation
TIMES = 3
# Any long English text.
PAGES = Path(__file__).resolve().parents[2] / "docs/architecture.md"
PAGE = 3000


class Font:
    def __init__(self, path):
        font = TTFont(path, lazy=True)
        em = font["head"].unitsPerEm
        order = font.getGlyphOrder()
        self.path = path
        self.family = font["name"].getBestFamilyName()
        self.widths = [font["hmtx"][name][0] * 1000 / em for name in order]
        ids = {name: number for number, name in enumerate(order)}
        self.numbers = {character: ids[name] for character, name in font.getBestCmap().items()}
        self.characters = {}
        for character, number in self.numbers.items():
            self.characters.setdefault(number, set()).add(character)
        self.letters = {self.numbers[ord(c)] for c in LETTERS if ord(c) in self.numbers}
        self.ascii = {self.numbers[ord(c)] for c in ASCII if ord(c) in self.numbers}
        self.by_width = sorted((width, number) for number, width in enumerate(self.widths))

    def with_width(self, width):
        first = bisect_left(self.by_width, (width - 1, -1))
        last = bisect_right(self.by_width, (width + 1, len(self.widths)))
        return [number for _, number in self.by_width[first:last]]

    def fits(self, glyphs, shift):
        return all(
            0 <= number + shift < len(self.widths)
            and abs(self.widths[number + shift] - width) <= 1
            for number, width in glyphs
        )

    def words(self, text):
        return [word for word in text.split() if all(ord(c) in self.numbers for c in word)]

    def used(self, text):
        numbers = {self.numbers[ord(character)] for character in text if character != " "}
        return [(number, round(self.widths[number])) for number in sorted(numbers)]


def in_one_place(font, used):
    """The numbers whose widths, with those near them, fit no other place in the font."""
    if not font.fits(used, 0):
        return set()
    result = set()
    for number, _ in used:
        near = [glyph for glyph in used if abs(glyph[0] - number) <= NEAR]
        places = [(font.with_width(width), rare) for rare, width in near]
        places, rare = min(places, key=lambda place: len(place[0]))
        if not any(place != rare and font.fits(near, place - rare) for place in places):
            result.add(number)
    return result


def shown(font, used):
    """The numbers in `used`, with their widths, that the rule shows."""
    result = in_one_place(font, used)
    for number, width in used:
        first, last = number - NEAR, number + NEAR
        for other, own in used:
            if other != number and (abs(own - width) > 1 or other in font.letters):
                if other < number:
                    first = max(first, other + 1)
                else:
                    last = min(last, other - 1)
        others = {other for other in font.with_width(width) if first <= other <= last} - {number}
        if number in font.ascii:
            others &= font.ascii
        if others:
            result.discard(number)
    return result


def texts(font, chance):
    # The last text has words of all languages.
    for text in [*TEXTS.values(), " ".join(TEXTS.values())]:
        if words := font.words(text):
            for size in SIZES:
                for _ in range(TIMES):
                    yield size, font.used(" ".join(chance.choices(words, k=size)))


def pages(font):
    """Three pages of English text without spaces."""
    text = " ".join(PAGES.read_text(encoding="utf-8").split())
    for start in range(0, 3 * PAGE, PAGE):
        page = text[start : start + PAGE]
        yield "".join(c for c in page if c != " " and ord(c) in font.numbers)


def page_share(font, rule):
    """How much of these pages the rule shows."""
    parts = []
    for page in pages(font):
        numbers = rule(font, font.used(page))
        parts.append(sum(font.numbers[ord(c)] in numbers for c in page) / len(page))
    return sum(parts) / len(parts)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    families = collections.defaultdict(list)
    for path in sys.argv[1:]:
        font = Font(path)
        versions = families[font.family]
        if all((font.widths, font.numbers) != (other.widths, other.numbers) for other in versions):
            versions.append(font)

    chance = random.Random(1)
    pairs = count = unnamed = 0
    wrong = collections.Counter()
    share = {size: [] for size in SIZES}
    page_shares = {}
    examples = collections.Counter()
    for versions in families.values():
        for font in versions:
            page_shares[font.path] = [page_share(font, rule) for rule in (in_one_place, shown)]
            for size, used in texts(font, chance):
                share[size].append(
                    [len(rule(font, used)) / len(used) for rule in (in_one_place, shown)]
                )
        for made_with, installed in itertools.permutations(versions, 2):
            pairs += 1
            bad = 0
            samples = [used for _, used in texts(made_with, chance)]
            for used in samples + [made_with.used(page) for page in pages(made_with)]:
                count += 1
                for rule in (in_one_place, shown):
                    glyphs = [
                        (made_with.characters[number], installed.characters.get(number))
                        for number in rule(installed, used)
                    ]
                    if others := [pair for pair in glyphs if pair[1] and not pair[0] & pair[1]]:
                        wrong[rule] += 1
                        bad += rule is in_one_place
                        if rule is shown:
                            examples.update(
                                (made_with.path, installed.path, chr(min(meant)), chr(min(own)))
                                for meant, own in others
                            )
                    elif rule is shown and any(not own for _, own in glyphs):
                        unnamed += 1
            if bad:
                print(f"{made_with.path} in {installed.path}: {bad} without the second condition")
    print(f"{len(families)} families, {pairs} pairs of versions, {count} texts")
    print(f"glyph without a character in the installed font in {unnamed} texts")
    print("The rule without and with its second condition:")
    print(f"wrong character in {wrong[in_one_place]} and {wrong[shown]} texts")
    for (made_with, installed, meant, own), times in examples.items():
        print(f"  {meant} of {made_with} shown as {own} of {installed}: {times}")
    for size, parts in share.items():
        one, both = (sum(part[rule] for part in parts) / len(parts) for rule in (0, 1))
        print(f"shown with the right version, {size:>2} words: {one:.0%} and {both:.0%}")
    parts = page_shares.values()
    one, both = (sum(part[rule] for part in parts) / len(parts) for rule in (0, 1))
    print(f"shown of a page of English: {one:.0%} and {both:.0%}")
    for limit in (0.5, 0.8):
        less = sum(both < limit for _, both in parts)
        print(f"fonts that show less than {limit:.0%} of it: {less} of {len(parts)}")
    for path, (one, both) in sorted(page_shares.items(), key=lambda item: item[1][1])[:10]:
        print(f"  {path}: {one:.0%} and {both:.0%}")


if __name__ == "__main__":
    main()
