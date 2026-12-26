#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Draw a system's page of the launcher from the Pixel theme's pictures.

    userland/launcher/pixel.py OUTPUT.png [SYSTEM]

A mockup at 1280x720, which the launcher does not use yet. What is drawn is the
same at the launcher's 640x360 with every dot doubled. Requires Pillow. The
pictures in pixel/ are Eric Hettervik's (THIRD_PARTY.md).
"""
import os
import sys

from PIL import Image

PICTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pixel")
WIDTH, HEIGHT = 1280, 720
TILE, EDGE = 20, 2              # of ours, in pixels
THEIRS, ACROSS, DOWN = 8, 60, 34
SCALE = 4                       # of the console and the logo
MARGIN = 32                     # under the logo


def picture(name):
    return Image.open(f"{PICTURES}/{name}.png")


def mirrored(at, count):
    """The tiles over the edge are those next to it, mirrored."""
    return -1 - at if at < 0 else 2 * count - 1 - at if at >= count else at


def background():
    """The theme's tiles in their places, each a whole number of pixels."""
    theirs = picture("systemback").convert("RGB")
    columns, rows = WIDTH // TILE, HEIGHT // TILE
    left, top = (columns - ACROSS) // 2, (rows - DOWN) // 2
    image = Image.new("RGB", (WIDTH, HEIGHT))
    for row in range(rows):
        for column in range(columns):
            x, y = mirrored(column - left, ACROSS) * THEIRS, mirrored(row - top, DOWN) * THEIRS
            light, middle, dark = (theirs.getpixel((x + i, y + i)) for i in (0, 3, 7))
            tile = Image.new("RGB", (TILE, TILE), middle)
            tile.paste(dark, (TILE - EDGE, EDGE, TILE, TILE))
            tile.paste(dark, (EDGE, TILE - EDGE, TILE, TILE))
            tile.paste(light, (0, 0, TILE - EDGE, EDGE))
            tile.paste(light, (0, 0, EDGE, TILE - EDGE))
            image.paste(tile, (column * TILE, row * TILE))
    return image


def enlarged(name):
    image = picture(name).convert("RGBA")
    return image.resize((image.width * SCALE, image.height * SCALE), Image.NEAREST)


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    system = sys.argv[2] if len(sys.argv) == 3 else "nes"
    page = background()
    console, logo = enlarged(f"console_{system}"), enlarged(f"logo_{system}")
    page.paste(console, ((WIDTH - console.width) // 2, (HEIGHT - console.height) // 2), console)
    page.paste(logo, ((WIDTH - logo.width) // 2, HEIGHT - logo.height - MARGIN), logo)
    page.save(sys.argv[1])


if __name__ == "__main__":
    main()
