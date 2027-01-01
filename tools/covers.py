#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Put covers for the launcher on the SD card, which is in this PC.

    tools/covers.py CARD [--system nes] [--replace] [--full]

For each game in CARD/media/nes, gb, gbc, snes and n64 without a cover its box is taken
from the collection github.com/libretro-thumbnails, by its name, made to fit the
launcher's panel and stored in CARD/launcher_media/artwork. --replace makes those
that are there again; --full keeps all colours, at three times the size. What was
downloaded stays in build/covers. The boxes belong to the games' publishers and the
collection names no licence: they are for the user's own card, not for this
repository. GitHub is only asked for the lists and for the covers. Requires Pillow.
"""
import argparse
import concurrent.futures
import hashlib
import io
import json
import os
import pathlib
import re
import sys
import urllib.parse
import urllib.request

from PIL import Image

CACHE = pathlib.Path(__file__).resolve().parent.parent / "build/covers"
SYSTEMS = {"nes": "Nintendo_-_Nintendo_Entertainment_System",
           "gb": "Nintendo_-_Game_Boy",
           "gbc": "Nintendo_-_Game_Boy_Color",
           "snes": "Nintendo_-_Super_Nintendo_Entertainment_System",
           "n64": "Nintendo_-_Nintendo_64"}
WIDTH, HEIGHT = 250, 190        # COVER_WIDTH and COVER_HEIGHT in port/list.c
AT_ONCE = 12

# Games that the collection has under another name, or whose original's it has.
OTHERS = {
    "(Hack) Super Mario Bros. 3 - Mario Adventure": ("nes", "Super Mario Bros. 3 (USA)"),
    "(Hack) Super Mario Bros. 3Mix v2B-prg0": ("nes", "Super Mario Bros. 3 (USA)"),
    "(Hack) The Legend of Zelda - Redux": ("nes", "Legend of Zelda, The - Redux (USA)"),
    "(Hack) Zelda II - The Adventure of Link - Redux": ("nes", "Zelda II - The Adventure of Link - Redux (USA)"),
    "Attack Animal Gakuen (Japan) (En) (Famicom 3D System)": ("nes", "Attack Animal Gakuen (Japan)"),
    "Felix the Cat (USA) (Hudson)": ("nes", "Felix the Cat (USA)"),
    "Golf (USA, Asia) (En)": ("nes", "Golf (USA)"),
    "JJ (Japan) (En) (Famicom 3D System)": ("nes", "JJ (Japan)"),
    "Tetris (Bulletproof) (Japan) (En) (Rev 2)": ("nes", "Tetris (Bulletproof) (Japan) (Rev 2)"),
    "Game Boy Gallery - 5 Games in 1 (Europe) (SGB Enhanced)":
        ("gb", "Game Boy Gallery - 5 Games in 1 (Europe, Australia) (SGB Enhanced)"),
    "Paperboy 2 (USA, Europe)": ("gb", "Paperboy 2 (World)"),
    "(Hack) Link's Awakening Redux": ("gbc", "Legend of Zelda, The - Link's Awakening DX - Redux (USA)"),
    # A new edition of it.
    "Ninja JaJaMaru - The Great World Adventure DX (USA, Europe) (Ninja JaJaMaru Retro Collection) (Switch)":
        ("gb", "Oira Jajamaru! Sekai Daibouken (Japan)"),
    "(Hack) Chrono Trigger Plus": ("snes", "Chrono Trigger (USA)"),
    "(Hack) Dragon Quest 3": ("snes", "Dragon Quest III - Soshite Densetsu e... (Japan)"),
    "(Hack) Dragon Quest I & II (Japan) [En by RPGOne v2.0] (Dragon Warrior Version)": ("snes", "Dragon Quest I _ II (Japan)"),
    "(Hack) Dragon Quest V - Tenkuu no Hanayome (Japan) (Translated)": ("snes", "Dragon Quest V - Tenkuu no Hanayome (Japan)"),
    "(Hack) Dragon Quest VI - Maboroshi no Daichi (Japan) (Translated)": ("snes", "Dragon Quest VI - Maboroshi no Daichi (Japan)"),
    "(Hack) MaternalBound Redux": ("snes", "EarthBound (USA)"),
    "(Hack) New Super Mario World": ("snes", "Super Mario World (USA)"),
    "(Hack) New Super Mario World 2 - Around The World": ("snes", "Super Mario World (USA)"),
    "(Hack) Super Mario RPG Revolution v5.0": ("snes", "Super Mario RPG - Legend of the Seven Stars (USA)"),
    "(Hack) Super Mario World - Return to Dinosaur Land": ("snes", "Super Mario World (USA)"),
    "(Hack) Super Metroid Redux": ("snes", "Super Metroid - Redux (USA)"),
    "(Hack) The Legend of Zelda - A Link to the Past - Parallel Worlds v1.23": ("snes", "Legend of Zelda, The - A Link to the Past (USA)"),
    "(Hack) The Legend of Zelda - A Link to the Past DX": ("snes", "Legend of Zelda, The - A Link to the Past - Redux (USA)"),
    "(Hack) Yoshis Strange Quest v1.3": ("snes", "Super Mario World (USA)"),
    "River City Girls Zero (World) (Switch) (RCG Translation)": ("snes", "River City Girls Zero (USA) (RCG Translation, Switch)"),
    "Star Fox 2 (USA, Europe) (Classic Mini, Switch Online)": ("snes", "Star Fox 2 (USA, Europe)"),
    "eb_msu1": ("snes", "EarthBound (USA)"),
    "loz3-dx": ("snes", "Legend of Zelda, The - A Link to the Past - Redux (USA)"),
    "(Hack) 40 Winks (Europe)": ("n64", "40 Winks (Europe) (En,Es,It) (Proto)"),
    "(Hack) BK - The Jiggies of Time v1.3": ("n64", "Banjo-Kazooie (USA)"),
    "(Hack) Custom Robo Final v1": ("n64", "Custom Robo (Japan)"),
    "(Hack) Dinosaur Planet v2025_01_01_Cosmetic": ("n64", "Dinosaur Planet (USA) (Proto)"),
    "(Hack) Donkey Kong 64 - Tag Anywhere v5.U": ("n64", "Donkey Kong 64 (USA)"),
    "(Hack) Mario Kart 64 - Amped Up v3.21": ("n64", "Mario Kart 64 (USA)"),
    "(Hack) Mario Party 3 - StarStruck v1.0": ("n64", "Mario Party 3 (USA)"),
    "(Hack) Paper Mario - TTYD64": ("n64", "Paper Mario (USA)"),
    "(Hack) Smash Remix v2.0.1": ("n64", "Super Smash Bros. (USA)"),
    "(Hack) Super Mario Star Road (Classic N64 Port) (v1.02)": ("n64", "Super Mario 64 (USA)"),
    "(Hack) The Legend of Zelda - Majora's Mask Redux (USA)": ("n64", "Legend of Zelda, The - Majora's Mask - Redux (USA)"),
    "(Hack) The Legend of Zelda - Ocarina of Time - Master Quest Redux (USA)": ("n64", "Legend of Zelda, The - Ocarina of Time - Master Quest (USA) (GameCube)"),
    "(Hack) The Legend of Zelda - Ocarina of Time Redux (USA)": ("n64", "Legend of Zelda, The - Ocarina of Time - Redux (USA)"),
    "(Hack) The Legend of Zelda - The Missing Link": ("n64", "Legend of Zelda, The - Ocarina of Time (USA)"),
}


def get(url):
    for attempt in range(3):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "covers"}), timeout=60) as answer:
                return answer.read()
        except OSError:
            if attempt == 2:
                raise


class Collection:
    def __init__(self, repository):
        self.repository = repository
        path = CACHE / f"{repository}.json"
        if not path.exists():
            whole = get(f"https://api.github.com/repos/libretro-thumbnails/{repository}/git/trees/master?recursive=1")
            if json.loads(whole)["truncated"]:
                raise OSError(f"{repository}: the list is not whole")
            path.write_bytes(whole)
        folder = "Named_Boxarts/"
        self.files = {entry["path"].removeprefix(folder): entry for entry in json.loads(path.read_text())["tree"]
                      if entry["path"].startswith(folder) and entry["path"].endswith(".png")}

    def file(self, name):
        """The contents, checked against the list; a link is followed."""
        for _ in range(5):
            entry = self.files[name]
            kept = CACHE / entry["sha"]
            data = kept.read_bytes() if kept.exists() else get(
                f"https://raw.githubusercontent.com/libretro-thumbnails/{self.repository}/master/"
                + urllib.parse.quote(entry["path"]))
            if hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest() != entry["sha"]:
                raise OSError(f"{name}: not what the list says; delete build/covers if that is old")
            if not kept.exists():
                part = kept.with_suffix(f".{os.getpid()}-{hash(name)}")
                part.write_bytes(data)
                part.replace(kept)
            if entry["mode"] != "120000":
                return data
            name = data.decode()
        raise OSError(f"{name}: links in a circle")


def fitted(data, full):
    picture = Image.open(io.BytesIO(data), formats=["PNG", "JPEG"]).convert("RGBA")
    picture = Image.alpha_composite(Image.new("RGBA", picture.size, "black"), picture).convert("RGB")
    scale = min(WIDTH / picture.width, HEIGHT / picture.height, 1)
    size = max(1, round(picture.width * scale)), max(1, round(picture.height * scale))
    picture = picture.resize(size, Image.Resampling.LANCZOS)
    if not full:
        picture = picture.quantize(256, Image.Quantize.MEDIANCUT, dither=Image.Dither.FLOYDSTEINBERG)
    out = io.BytesIO()
    picture.save(out, "PNG", optimize=True)
    return out.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("card", type=pathlib.Path)
    parser.add_argument("--system", choices=SYSTEMS, action="append")
    parser.add_argument("--replace", action="store_true")
    parser.add_argument("--full", action="store_true")
    args = parser.parse_args()
    if not (args.card / "media").is_dir():
        sys.exit(f"{args.card}: no card of EspressoOS's, it has no media folder")
    CACHE.mkdir(parents=True, exist_ok=True)
    collections = {system: Collection(repository) for system, repository in SYSTEMS.items()}
    bad = False

    def make(system, game):
        other = OTHERS.get(game)
        where, name = other or (system, re.sub(r'[&*/:`<>?\\|"]', "_", game))
        if name + ".png" not in collections[where].files:
            return game, None, "none in the collection"
        try:
            return game, fitted(collections[where].file(name + ".png"), args.full), None
        except (OSError, ValueError) as error:
            return game, None, str(error)

    for system in args.system or SYSTEMS:
        endings = {".zip", f".{system}"} | {"gbc": {".gb"}, "snes": {".sfc", ".smc"}, "n64": {".z64", ".v64"}}.get(system, set())
        # The launcher looks for a cover by the file's name, whatever folder it is in.
        games = sorted({path.stem for path in (args.card / "media" / system).rglob("*")
                        if path.suffix.lower() in endings and not path.name.startswith(".")})
        covers = args.card / "launcher_media/artwork" / system
        covers.mkdir(parents=True, exist_ok=True)
        wanted = [game for game in games if args.replace or not (covers / f"{game}.png").exists()]
        written = {}
        with concurrent.futures.ThreadPoolExecutor(AT_ONCE) as pool:
            for game, cover, wrong in pool.map(lambda game: make(system, game), wanted):
                if wrong:
                    print(f"{system}: {game}: {wrong}")
                    bad |= not wrong.startswith("none")
                    continue
                with open(covers / f"{game}.png", "wb") as file:
                    file.write(cover)
                written[game] = hashlib.sha256(cover).digest()
        os.sync()
        for game, digest in written.items():
            with open(covers / f"{game}.png", "rb") as file:
                os.posix_fadvise(file.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)    # from the card
                if hashlib.sha256(file.read()).digest() != digest:
                    print(f"{system}: {game}: not on the card as it was made")
                    bad = True
        size = sum(path.stat().st_size for path in covers.glob("*.png"))
        print(f"{system}: {len(games)} games, {len(written)} covers written and read back, "
              f"{sum((covers / f'{game}.png').exists() for game in games)} there, {size / 1e6:.0f} MB")
    return bad


if __name__ == "__main__":
    sys.exit(main())
