#!/usr/bin/env python3
"""Draws hyad's faces, Literata and Commissioner, as the soft-edged letters of the theme Werkbank.

Takes the folder of npm's @fontsource-variable packages, with `literata` and `commissioner` in it, and the folder to
write to. Needs fonttools, brotli and Pillow.

A file: `TYPE`, the height of a line, the letters' count, and the length of their coverage, each a little-endian u32;
a record of 12 bytes for each letter in the order of their codes: code (u32), offset of its coverage in 16 bytes'
steps (u16), advance, left (signed), top, width and height in pixels (u8 each) and a zero; then the coverage, a
nibble a pixel, the left one high, each row filled up to a byte and each letter to 16.
"""
import io
import struct
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from PIL import Image, ImageDraw, ImageFont, features

# File, family, package file's axis, axes, size, the line's height, its baseline, the space between letters, and
# whether it needs only what figures and short words take.
FACES = [
    ("title", "literata", "opsz", {"opsz": 24, "wght": 400}, 33, 42, 32, 0.0, False),
    ("figure", "literata", "opsz", {"opsz": 48, "wght": 300}, 62, 64, 53, 0.0, True),
    ("name", "commissioner", "wght", {"wght": 600}, 24, 32, 24, 0.0, False),
    ("read", "commissioner", "wght", {"wght": 400}, 24, 32, 24, 0.0, False),
    ("body", "commissioner", "wght", {"wght": 400}, 20, 24, 18, 0.0, False),
    ("strong", "commissioner", "wght", {"wght": 650}, 20, 24, 18, 0.0, False),
    ("label", "commissioner", "wght", {"wght": 600}, 15, 24, 17, 1.8, False),
]
SUBSETS = ("latin", "latin-ext")
FULL = [*range(0x20, 0x7F), *range(0xA0, 0x180), 0x218, 0x219, 0x21A, 0x21B, 0x1E9E, *range(0x2010, 0x2023), 0x2026,
        0x2030, 0x2032, 0x2033, 0x2039, 0x203A, 0x20AC, 0x2122, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x2248,
        0x2260, 0x2264, 0x2265]
SMALL = [*range(0x20, 0x7F), 0xA0, 0xB0, 0x2013, 0x2212, 0x20AC]
STEP = 16


def load(folder, family, axis, axes, subset):
    font = TTFont(folder / family / "files" / f"{family}-{subset}-{axis}-normal.woff2")
    font = instantiateVariableFont(font, {name: axes.get(name) for name in (a.axisTag for a in font["fvar"].axes)})
    font.flavor = None
    file = io.BytesIO()
    font.save(file)
    return file.getvalue(), set(font.getBestCmap())


def draw(face, character, height, baseline, spacing, is_even):
    # Figures stand on the line, and of one width where a clock or a level is written in them.
    options = {"features": ["lnum", *["tnum"] * is_even]} if character.isdigit() else {}
    advance = round(face.getlength(character, **options) + spacing)
    image = Image.new("L", (3 * height, height), 0)
    ImageDraw.Draw(image).text((height, baseline), character, font=face, fill=255, anchor="ls", **options)
    box = image.point(lambda value: 255 if value >= 8 else 0).getbbox()
    if box is None:
        return advance, 0, 0, 0, 0, b""
    left, top, right, bottom = box
    rows = bytearray()
    for y in range(top, bottom):
        nibbles = [(image.getpixel((x, y)) + 8) // 17 for x in range(left, right)]
        nibbles += [0] * (len(nibbles) % 2)
        rows += bytes(high << 4 | low for high, low in zip(nibbles[::2], nibbles[1::2]))
    rows += bytes(-len(rows) % STEP)
    return advance, left - height, top, right - left, bottom - top, bytes(rows)


def main():
    folder, target = Path(sys.argv[1]), Path(sys.argv[2])
    assert features.check("raqm"), "Pillow without raqm draws no figures of one width"
    for name, family, axis, axes, size, height, baseline, spacing, is_small in FACES:
        loaded = [load(folder, family, axis, axes, subset) for subset in SUBSETS]
        fonts = [(ImageFont.truetype(io.BytesIO(data), size), codes) for data, codes in loaded]
        records, coverage = bytearray(), bytearray()
        count = 0
        for code in sorted(SMALL if is_small else FULL):
            face = next((face for face, codes in fonts if code in codes), None)
            if face is None:
                continue
            advance, left, top, width, rows, bits = draw(face, chr(code), height, baseline, spacing, family == "literata")
            records += struct.pack("<IHBbBBBx", code, len(coverage) // STEP, advance, left, top, width, rows)
            coverage += bits
            count += 1
        data = b"TYPE" + struct.pack("<III", height, count, len(coverage)) + records + coverage
        (target / f"{name}.type").write_bytes(data)
        print(name, count, len(data))


main()
