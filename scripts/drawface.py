#!/usr/bin/env python3
"""Draws Spline Sans Mono into the cells of the screen's two bitmap fonts.

Takes the folder of Spline Sans Mono's fonts (npm's @fontsource/spline-sans-mono, `files`), the folder of Spleen's
spleen-12x24.psfu and spleen-16x32.psfu, and the folder to write to. A character the face has no letter for keeps
Spleen's. Needs fonttools, brotli and Pillow.
"""
import io
import struct
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

WEIGHT = 500
THRESHOLD = 120
# The cell, the letters' size and their baseline, in pixels.
FACES = [("12x24", 20, 19), ("16x32", 26.667, 25)]
SUBSETS = ("latin", "latin-ext")


def load(folder, subset, size):
    font = TTFont(folder / f"spline-sans-mono-{subset}-{WEIGHT}-normal.woff2")
    font.flavor = None
    file = io.BytesIO()
    font.save(file)
    file.seek(0)
    return ImageFont.truetype(file, size), set(font.getBestCmap())


def draw(face, character, width, height, baseline, glyph_bytes):
    image = Image.new("L", (width, height), 0)
    ImageDraw.Draw(image).text((0, baseline), character, font=face, fill=255, anchor="ls")
    glyph, row_bytes = bytearray(glyph_bytes), (width + 7) // 8
    for y in range(height):
        for x in range(width):
            if image.getpixel((x, y)) >= THRESHOLD:
                glyph[y * row_bytes + x // 8] |= 0x80 >> (x % 8)
    return bytes(glyph)


def main():
    fonts, spleen, out = map(Path, sys.argv[1:4])
    for cell, size, baseline in FACES:
        data = (spleen / f"spleen-{cell}.psfu").read_bytes()
        _, _, head, _, count, glyph_bytes, height, width = struct.unpack("<8I", data[:32])
        end = head + count * glyph_bytes
        glyphs = [data[at : at + glyph_bytes] for at in range(head, end, glyph_bytes)]
        faces = [load(fonts, subset, size) for subset in SUBSETS]
        for index, entry in enumerate(data[end:].split(b"\xff")[:count]):
            characters = entry.split(b"\xfe")[0].decode("utf-8", "ignore")
            code = ord(characters[0]) if characters else 0
            if code <= 0x20 or 0x2500 <= code < 0x2600:
                continue
            for face, held in faces:
                if code in held:
                    glyphs[index] = draw(face, chr(code), width, height, baseline, glyph_bytes)
                    break
        (out / f"spline-{cell}.psfu").write_bytes(data[:head] + b"".join(glyphs) + data[end:])


main()
