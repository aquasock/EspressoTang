#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Make the launcher's fonts, port/lumen.c, from the Lumen typeface.

    userland/launcher/lumen.py lumen-variable.ttf

The file is from https://fontstudio.podzi.app/fonts/lumen/. Only for a change:
port/lumen.c is kept, and the build does not need this. Requires Pillow and
fontTools. The letters are made as the console's were, kernel/src/screen/lumen.rs,
and those that are in it have to come out the same. "Lumen 20" has every dot twice
as large. What comes out is the font in another format, under the SIL Open Font
License 1.1 as the font is (THIRD_PARTY.md).
"""
import hashlib
import os
import re
import sys

SHA256 = "91b8bc1327b7b0b060a520c0c6debcc14dd47227a2a160a28301f1829947dd4c"
HERE = os.path.dirname(os.path.abspath(__file__))
WIDTH, HEIGHT, BASELINE = 7, 10, 8
ABOVE = 2                       # rows of a capital's accent over the cell


def glyphs(path):
    """{code: rows of bits, the leftmost the highest}"""
    from fontTools.ttLib import TTFont
    from PIL import Image, ImageDraw, ImageFont

    # A dot of the font is a pixel at this size and weight.
    font = ImageFont.truetype(path, 10)
    font.set_variation_by_axes([900, 0])
    made = {}
    for code in sorted(TTFont(path).getBestCmap()):
        if 0x300 <= code < 0x370:       # accents by themselves
            continue
        image = Image.new("L", (WIDTH, HEIGHT + ABOVE), 0)
        ImageDraw.Draw(image).text((0, BASELINE + ABOVE), chr(code), font=font, fill=255, anchor="ls")
        rows = [sum((image.getpixel((x, y)) > 127) << (WIDTH - 1 - x) for x in range(WIDTH))
                for y in range(HEIGHT + ABOVE)]
        above, rows = rows[:ABOVE], rows[ABOVE:]
        if above[-1] and not rows[0]:   # the dots of a capital, all of them over the cell
            rows[0] = above[-1]
        made[code] = rows
    return made


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    with open(sys.argv[1], "rb") as file:
        if hashlib.sha256(file.read()).hexdigest() != SHA256:
            sys.exit("not version 1.000 of lumen-variable.ttf")
    made = glyphs(sys.argv[1])
    with open(f"{HERE}/../../kernel/src/screen/lumen.rs", encoding="utf-8") as file:
        console = re.findall(r"\*/ \[((?:0x[0-9a-f]{2}(?:, )?){%d})\]" % HEIGHT, file.read())
    if [[int(value, 16) for value in row.split(", ")] for row in console] != [made.get(c) for c in range(32, 127)]:
        sys.exit("not the console's letters")

    text = ["// SPDX-License-Identifier: OFL-1.1",
            "// Copyright 2026 The Lumen Project Authors. In THIRD_PARTY.md.",
            "// Made by userland/launcher/lumen.py: do not change it by hand.",
            "#include <rg_gui.h>", ""]
    for scale in (1, 2):
        width, height = WIDTH * scale, HEIGHT * scale
        text += [f"const rg_font_t font_Lumen{height} = {{",
                 f'    .name = "Lumen {height}", .type = 0, .width = {width}, .height = {height}, .chars = {len(made)},',
                 "    .data = {"]
        for code, rows in made.items():
            bits = "".join("".join(bit * scale for bit in f"{row:0{WIDTH}b}") * scale for row in rows)
            bits += "0" * (-len(bits) % 8)
            data = [code & 255, code >> 8, 0, width, height, 0, width]
            data += [int(bits[at:at + 8], 2) for at in range(0, len(bits), 8)]
            text.append(f"        /* U+{code:04X} */ " + ", ".join(map(str, data)) + ",")
        text += ["        0, 0, 0, 0, 0, 0, 0,", "    },", "};", ""]
    with open(f"{HERE}/port/lumen.c", "w", encoding="utf-8") as file:
        file.write("\n".join(text))


if __name__ == "__main__":
    main()
