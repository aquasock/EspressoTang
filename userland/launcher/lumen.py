#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Make retro-go's fonts "Lumen 10" and "Lumen 20" from the console's font.

    userland/launcher/lumen.py kernel/src/screen/lumen.rs OUT.c

The second has every dot twice as large. What comes out is the font in another
format, so it is under the SIL Open Font License 1.1 as the font is
(THIRD_PARTY.md).
"""
import re
import sys

WIDTH, HEIGHT = 7, 10


def main():
    source, out = sys.argv[1:]
    with open(source, encoding="utf-8") as file:
        rows = re.findall(r"\*/ \[((?:0x[0-9a-f]{2}(?:, )?){%d})\]" % HEIGHT, file.read())
    if len(rows) != 95:
        sys.exit(f"{source}: {len(rows)} glyphs, not 95")
    text = ["// SPDX-License-Identifier: OFL-1.1", "// Lumen, made by userland/launcher/lumen.py. See THIRD_PARTY.md.",
            '#include <rg_gui.h>', ""]
    for scale in (1, 2):
        width, height = WIDTH * scale, HEIGHT * scale
        text += [f"const rg_font_t font_Lumen{height} = {{", f'    .name = "Lumen {height}", .type = 0, .width = {width}, '
                 f".height = {height}, .chars = {len(rows)},", "    .data = {"]
        for code, row in enumerate(rows, 32):
            bits = ""
            for value in row.split(", "):
                line = "".join(bit * scale for bit in f"{int(value, 16):0{WIDTH}b}")
                bits += line * scale
            bits += "0" * (-len(bits) % 8)
            data = [code, 0, 0, width, height, 0, width]
            data += [int(bits[at:at + 8], 2) for at in range(0, len(bits), 8)]
            text.append("        " + ", ".join(map(str, data)) + ",")
        text += ["        0, 0, 0, 0, 0, 0, 0", "    }", "};", ""]
    with open(out, "w", encoding="utf-8") as file:
        file.write("\n".join(text))


if __name__ == "__main__":
    main()
