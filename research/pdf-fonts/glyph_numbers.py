#!/usr/bin/env python3
"""Test the rule for glyph numbers in crates/ui-egui/src/preview_pdf/fonts.rs.

A PDF can have the glyph numbers and widths of a font that it does not
contain. This script writes random texts with one version of a font, reads the
numbers in another version, and counts the texts in which the rule would show
a wrong character.

    python3 glyph_numbers.py made-with.ttf installed.ttf [...more pairs]

It needs fontTools. The versions that were compared on 2026-12-25:

    Noto Sans 1.06, 2.007   github.com/googlefonts/noto-fonts, tags
                            v2017-10-24-phase3-second-cleanup and
                            v20201206-phase3
    Noto Sans 2.010, 2.013, 2.015
                            github.com/notofonts/latin-greek-cyrillic,
                            releases, full/ttf
    Open Sans 1.10          crates/ui-egui/assets/fonts
    Open Sans 3             github.com/googlefonts/opensans, main
    DejaVu Sans 2.30, 2.37  dejavu-fonts.github.io
    Roboto 2                github.com/googlefonts/roboto-2, main
"""

import random
import sys

from fontTools.ttLib import TTFont

NEAR = 32
TEXTS = {
    "Latin": "The quick brown fox jumps over the lazy dog and runs away from Invoice "
    "number due to payment terms 0123456789 , . - : ( ) / € é ü ç",
    "Cyrillic": "Съешь же ещё этих мягких французских булок да выпей чаю Счёт на оплату "
    "от года итого рублей 0123456789 , . -",
    "Greek": "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία Τιμολόγιο πληρωμή ημερομηνία σύνολο "
    "0123456789 , .",
    "digits": "1 2 34 56 789 0 12 2026 1.234,56 15.03 7 40 99",
}
SIZES = (1, 3, 8, 20)
TIMES = 150


class Font:
    def __init__(self, path):
        font = TTFont(path, lazy=True)
        em = font["head"].unitsPerEm
        order = font.getGlyphOrder()
        self.widths = [font["hmtx"][name][0] * 1000 / em for name in order]
        ids = {name: number for number, name in enumerate(order)}
        self.numbers = {character: ids[name] for character, name in font.getBestCmap().items()}
        self.characters = {}
        for character, number in self.numbers.items():
            self.characters.setdefault(number, set()).add(character)


def shown(widths, used):
    """The numbers in `used`, with their widths, that the rule shows."""

    def fits(glyphs, shift):
        return all(
            0 <= number + shift < len(widths) and abs(widths[number + shift] - width) <= 1
            for number, width in glyphs
        )

    if not fits(used, 0):
        return set()
    shifts = range(-used[-1][0], len(widths) - used[0][0])
    result = set()
    for number, _ in used:
        near = [glyph for glyph in used if abs(glyph[0] - number) <= NEAR]
        near.sort(key=lambda glyph: abs(glyph[0] - number))
        if not any(shift and fits(near, shift) for shift in shifts):
            result.add(number)
    return result


def compare(made_with, installed):
    chance = random.Random(1)
    texts = wrong = 0
    print(f"  {'text':<9}{'words':>6}{'shown':>8}{'wrong':>7}")
    for kind, words in TEXTS.items():
        words = words.split()
        for size in SIZES:
            share, bad, count = 0.0, 0, 0
            for _ in range(TIMES):
                text = " ".join(chance.choices(words, k=size))
                if any(ord(character) not in made_with.numbers for character in text):
                    continue
                numbers = {made_with.numbers[ord(character)] for character in text}
                used = [(number, round(made_with.widths[number])) for number in sorted(numbers)]
                result = shown(installed.widths, used)
                count += 1
                share += len(result) / len(used)
                bad += any(
                    not made_with.characters[number] & installed.characters.get(number, set())
                    for number in result
                )
            print(f"  {kind:<9}{size:>6}{share / max(count, 1):>8.0%}{bad:>7}")
            texts += count
            wrong += bad
    return texts, wrong


def main():
    paths = sys.argv[1:]
    if not paths or len(paths) % 2:
        sys.exit(__doc__)
    texts = wrong = 0
    for pair in zip(paths[::2], paths[1::2]):
        made_with, installed = map(Font, pair)
        same = sum(
            bool(characters & installed.characters.get(number, set()))
            for number, characters in made_with.characters.items()
        )
        print(f"{pair[0]} in {pair[1]}: same character at {same} of {len(made_with.characters)}")
        result = compare(made_with, installed)
        texts += result[0]
        wrong += result[1]
    print(f"{texts} texts, {wrong} with a wrong character")


if __name__ == "__main__":
    main()
