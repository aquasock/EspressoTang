#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Make the launcher's pages, port/pixel/, from the Pixel theme's pictures.

    userland/launcher/pixel.py

For each system page_*.png, its main page with the console and the logo, and
list_*.png, the frame its list of games is in; and colours.h, what the chosen
game is shown on. Only for a change: they are kept, and the build does not need
this. Requires Pillow. The pictures in pixel/ are Eric Hettervik's
(THIRD_PARTY.md). A new system is a line in SYSTEMS and in port/pixel.c, and its
console_*.png and logo_*.png; one without these has background_*.png for a page.
"""
import colorsys
import os

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
WIDTH, HEIGHT = 640, 360
TILE = 10                       # of ours, in pixels
THEIRS, ACROSS, DOWN = 8, 60, 34
SCALE = 2                       # of the console and the logo
MARGIN = 16                     # under the logo
SPACE = 8                       # between the two, at least
LOGO = (10, 10, 340, 70)        # where the frame has room for it

# The frame's tiles that ours are: more of the insides of its panels.
COLUMNS = [*range(16), 16, 16, *range(16, 46), 46, 46, *range(46, 60)]
ROWS = [*range(14), 14, 14, *range(14, 34)]

# Hue in degrees, saturation, and brightness against the theme's greys.
SYSTEMS = {
    "nes": (355, 0.75, 1.25),       # dark red
    "snes": (268, 0.5, 1.35),       # purple
    "n64": (18, 0.5, 1.15),         # copper
    "gb": (140, 0.6, 1.1),          # green
    "gbc": (322, 0.6, 1.25),        # berry
    "gba": (220, 0.65, 1.35),       # dark blue
    "gw": (48, 0.7, 1.15),          # gold
    "sms": (208, 0.35, 1.35),       # steel blue
    "gg": (185, 0.65, 1.15),        # teal
    "md": (242, 0.5, 1.45),         # indigo
    "col": (80, 0.55, 1.1),         # olive
    "pce": (162, 0.55, 1.1),        # sea green
    "lnx": (32, 0.7, 1.25),         # amber
    "doom": (12, 0.85, 1.25),       # ember
    "msx": (200, 0.75, 1.3),        # azure
    "favorite": (340, 0.6, 1.3),    # rose
    "recent": (0, 0, 1),            # the theme's own grey
}


def picture(name):
    return Image.open(f"{HERE}/pixel/{name}.png")


def mirrored(at, count):
    """The tiles over the edge are those next to it, mirrored."""
    return -1 - at if at < 0 else 2 * count - 1 - at if at >= count else at


def tiles():
    """The theme's tiles in their places, each a whole number of pixels."""
    theirs = picture("systemback").convert("RGB").convert("L")
    columns, rows = WIDTH // TILE, HEIGHT // TILE
    left, top = (columns - ACROSS) // 2, (rows - DOWN) // 2
    image = Image.new("L", (WIDTH, HEIGHT))
    for row in range(rows):
        for column in range(columns):
            x, y = mirrored(column - left, ACROSS) * THEIRS, mirrored(row - top, DOWN) * THEIRS
            light, middle, dark = (theirs.getpixel((x + i, y + i)) for i in (0, 3, 7))
            tile = Image.new("L", (TILE, TILE), middle)
            tile.paste(dark, (TILE - 1, 1, TILE, TILE))
            tile.paste(dark, (1, TILE - 1, TILE, TILE))
            tile.paste(light, (0, 0, TILE - 1, 1))
            tile.paste(light, (0, 0, 1, TILE - 1))
            image.paste(tile, (column * TILE, row * TILE))
    return image


def frame(name):
    """One of the two pictures of the frame, its tiles as large as ours."""
    theirs = picture(name).convert("RGBA")
    dots = [0] + [1 + at * 6 // 8 for at in range(TILE - 2)] + [THEIRS - 1]
    across = [column * THEIRS + dot for column in COLUMNS for dot in dots]
    down = [row * THEIRS + dot for row in ROWS for dot in dots]
    image = Image.new("RGBA", (WIDTH, HEIGHT))
    image.putdata([theirs.getpixel((x, y)) for y in down for x in across])
    return image


def coloured(grey, hue, saturation, gain):
    table = [colorsys.hsv_to_rgb(hue / 360, saturation, min(1, value * gain / 255)) for value in range(256)]
    return Image.merge("RGB", [grey.point([round(entry[i] * 255) for entry in table]) for i in range(3)])


def enlarged(name):
    image = picture(name).convert("RGBA")
    image = image.crop(image.getbbox())
    return image.resize((image.width * SCALE, image.height * SCALE), Image.NEAREST)


def save(image, name):
    # The launcher takes this colour for transparent.
    if any(r >> 3 == 31 and g >> 2 == 0 and b >> 3 == 31 for _, (r, g, b) in image.getcolors(1 << 20)):
        raise SystemExit(f"{name} has magenta in it")
    small = image.quantize(256, dither=Image.Dither.NONE)
    if small.convert("RGB").tobytes() == image.tobytes():
        image = small
    image.save(f"{HERE}/port/pixel/{name}.png", optimize=True)


def main():
    os.makedirs(f"{HERE}/port/pixel", exist_ok=True)
    grey, inside, border = tiles(), frame("background"), frame("border")
    chosen = []
    for system, colour in SYSTEMS.items():
        hue, saturation, _ = colour
        red, green, blue = colorsys.hsv_to_rgb(hue / 360, min(1, saturation * 1.1), 1)
        # White has to be read on it.
        bright = min(200, 95 / (0.3 * red + 0.59 * green + 0.11 * blue))
        red, green, blue = (round(value * bright) for value in (red, green, blue))
        chosen.append(f'    {{"{system}", 0x{red >> 3 << 11 | green >> 2 << 5 | blue >> 3:04X}}},')

        with_logo = os.path.exists(f"{HERE}/pixel/logo_{system}.png")
        games = coloured(inside.convert("L"), *colour)
        games.paste(coloured(border.convert("L"), hue, min(1, saturation * 1.1), 0.85 if saturation else 0.6), (0, 0), border.getchannel("A"))
        if with_logo:
            logo = picture(f"logo_{system}").convert("RGBA")
            logo = logo.crop(logo.getbbox())
            left, top, right, bottom = LOGO
            games.paste(logo, ((left + right - logo.width) // 2, (top + bottom - logo.height) // 2), logo)
        save(games, f"list_{system}")

        page = coloured(grey, *colour)
        if not with_logo:
            save(page, f"background_{system}")
            continue
        console, logo = enlarged(f"console_{system}"), enlarged(f"logo_{system}")
        under = HEIGHT - logo.height - MARGIN
        page.paste(logo, ((WIDTH - logo.width) // 2, under), logo)
        top = min((HEIGHT - console.height) // 2, under - SPACE - console.height)
        page.paste(console, ((WIDTH - console.width) // 2, top), console)
        save(page, f"page_{system}")
    with open(f"{HERE}/port/pixel/colours.h", "w", encoding="utf-8") as file:
        file.write("// Made by userland/launcher/pixel.py: do not change it by hand.\n" + "\n".join(chosen) + "\n")


if __name__ == "__main__":
    main()
