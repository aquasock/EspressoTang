#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run on the PC what `snes` makes of a game, userland/c/snes_rom.h, and of the launcher's settings,
userland/c/snes_settings.h.

    tests/snes/run.py                 with games and settings made up here
    tests/snes/run.py --games FOLDER  also with each game there, against Python's own unzipping
"""
import argparse
import concurrent.futures
import json
import os
import pathlib
import random
import struct
import subprocess
import sys
import tempfile
import zipfile
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
MINIZ = ROOT / "build/launcher/retro-go/components/retro-go/libs/miniz"
HOST = """
#include <stdio.h>
#include "snes_rom.h"
#include "snes_settings.h"
int main(int argc, char **argv)
{
    if (argc == 2) {
        unsigned size;
        char *json[2];
        for (int i = 0; fread(&size, 4, 1, stdin) == 1; i ^= 1) {
            uint8_t to[SNES_SENT];
            json[i] = malloc(size + 1);
            if (fread(json[i], 1, size, stdin) != size)
                return 1;
            json[i][size] = 0;
            if (!i)
                continue;
            snes_settings_read(json[0], json[1], 32, to);
            fwrite(to, 1, sizeof to, stdout);
            free(json[0]);
            free(json[1]);
        }
        return 0;
    }
    // Twice, as nothing may be left from the last.
    for (int i = 0; i < 2; i++) {
        struct snes_rom rom = { 0 };
        const char *why = snes_convert(argv[1], argv[2], &rom);
        if (why && i)
            return puts(why), 3;
        if (i)
            printf("%u %u\\n", (unsigned)rom.size, rom.save_kb);
    }
    return 0;
}
"""
PLACES = 0x7fc0, 0xffc0, 0x40ffc0
BUTTONS = ["B", "Y", "Select", "Start", "Up", "Down", "Left", "Right", "A", "X", "L", "R"]
PAD = ["B", "Y", "-", "+"] + BUTTONS[4:]
SHAPES, LINES = ["4:3", "8:7", "1:1"], ["Off", "On"]
DEFAULTS = bytes.fromhex("ba9876543210" "04" "0001" "20")


class Failed(Exception):
    pass


def check(what, good):
    check.count += 1
    if not good:
        raise Failed(what)


check.count = 0


def cartridge(size, place=0, map=0x20, type=2, rom=None, ram=3, expansion=0, region=1, title=b"A GAME               ", seed=1):
    """A game with a right header at one of the places, and no other."""
    data = bytearray(random.Random(seed).randbytes(size))
    for at in PLACES:
        if size >= at + 64:
            data[at:at + 64] = bytes(0x10) + b"\0" * 5 + b"\x0f" + bytes(42)
    at = PLACES[place]
    head = bytearray(title[:21]) + bytes([map, type, 10 if rom is None else rom, ram, region, 0x33, 0])
    head += bytes([0x34, 0x12, 0xcb, 0xed]) + bytes(range(32))
    data[at:at + 64] = head
    data[at - 3] = expansion
    return bytes(data)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--games", type=pathlib.Path)
    asked = parser.parse_args()
    if not MINIZ.exists():
        sys.exit("run make first, which gets miniz")
    with tempfile.TemporaryDirectory() as folder:
        folder = pathlib.Path(folder)
        (folder / "host.c").write_text(HOST)
        zips = [f"-DMINIZ_NO_{what}" for what in ("STDIO", "TIME", "DEFLATE_APIS", "ARCHIVE_APIS", "ZLIB_APIS")]
        common = ["gcc", "-std=gnu11", "-D_GNU_SOURCE", "-O1", "-g", "-fsanitize=address,undefined", "-fno-sanitize-recover=all", f"-I{MINIZ}", *zips]
        subprocess.run([*common, "-w", "-fno-sanitize=alignment", "-c", MINIZ / "miniz.c", "-o", folder / "miniz.o"], check=True)
        subprocess.run([*common, "-Wall", "-Wextra", "-Werror", "-I", ROOT / "userland/c", folder / "host.c", folder / "miniz.o", "-o", folder / "host"], check=True)

        def convert(path, name="made"):
            made = folder / name
            ran = subprocess.run([folder / "host", path, made], capture_output=True, text=True)
            if ran.returncode not in (0, 3):
                raise Failed(f"{path}: {ran.stderr[:2000]}")
            if ran.returncode:
                check("nothing is left of it", not made.exists())
                return ran.stdout.strip(), None, None
            size, save = map(int, ran.stdout.split())
            data = made.read_bytes()
            made.unlink()
            check("its size", size == len(data))
            return None, data, save

        def one(data, name="game.sfc"):
            (folder / name).write_bytes(data)
            return convert(folder / name)

        def zipped(files, method=zipfile.ZIP_DEFLATED, comment=b""):
            with zipfile.ZipFile(folder / "game.zip", "w", method) as made:
                for name, data in files:
                    made.writestr(name, data)
                made.comment = comment
            return (folder / "game.zip").read_bytes()

        try:
            tests(one, zipped)
            settings(folder)
            if asked.games:
                games(asked.games, convert)
        except Failed as why:
            print(f"FAIL: {why}")
            return 1
    print(f"PASS: {check.count} checks")
    return 0


def tests(one, zipped):
    def good(what, given, game, save, **header):
        why, data, kept = one(given, "game.zip" if given[:2] == b"PK" else "game.sfc")
        check(f"{what}: {why}", why is None)
        check(f"{what}: the game", data[64:] == game)
        place = header.pop("place", 0)
        want = bytearray(game[PLACES[place]:PLACES[place] + 64])
        for at, value in header.items():
            want[{"map": 0x15, "rom": 0x17, "ram": 0x18}[at]] = value
        check(f"{what}: the header", data[:64] == want)
        check(f"{what}: the save, {kept} KB", kept == save)

    plain = cartridge(1 << 20)
    good("plain", plain, plain, 8)
    good("a copier's", b"\x01" * 512 + plain, plain, 8)
    good("a zip", zipped([("read.me", b"no"), ("folder/", b""), ("folder/" + "x" * 300 + ".SMC", plain)], comment=b"PK\5\6" * 9), plain, 8)
    good("stored", zipped([("a.sfc", plain)], zipfile.ZIP_STORED), plain, 8)
    good("a copier's in a zip", zipped([("a.sfc", b"\x01" * 512 + plain)]), plain, 8)
    zeros = plain[:40_000] + bytes((8 << 20) - 40_000)
    good("8 MB", zipped([("a.sfc", zeros)]), zeros, 8, rom=13)
    for size, rom in ((32 << 10, 7), (128 << 10, 7), (256 << 10, 8), (1536 << 10, 11), (3 << 20, 12)):
        game = cartridge(size, rom=0)
        good(f"{size >> 10} KB", game, game, 8, rom=rom)
    hirom = cartridge(1 << 20, 1, map=0x31)
    good("HiROM", hirom, hirom, 8, place=1)
    both = bytearray(cartridge(6 << 20, 1, map=0x35, rom=13))
    both[PLACES[2] - 16:PLACES[2] + 64] = both[PLACES[1] - 16:PLACES[1] + 64]
    good("ExHiROM", bytes(both), bytes(both), 8, place=2, map=0x36)
    for place, given, want in ((0, 0x46, 0x20), (0, 0x44, 0x44), (0, 0x31, 0x30), (1, 0x20, 0x21), (1, 0x30, 0x31)):
        game = cartridge(1 << 20, place, map=given)
        good(f"map {given:#x}", game, game, 8, place=place, map=want)
    for type, ram, expansion, save, sent in ((0, 3, 0, 0, 3), (1, 3, 0, 0, 3), (2, 0, 7, 0, 0), (2, 7, 0, 128, 7), (2, 9, 0, 0, 0),
                                             (5, 3, 0, 8, 3), (3, 0, 0, 0, 0), (0x15, 0, 6, 64, 0), (0x15, 0, 255, 32, 0), (0x1a, 0, 5, 32, 0), (0x13, 0, 5, 0, 0)):
        game = cartridge(1 << 20, type=type, ram=ram, expansion=expansion)
        good(f"type {type:#x}, RAM {ram}, {expansion}", game, game, save, ram=sent)

    def refused(what, why, data):
        said = one(data, "game.zip" if data[:2] == b"PK" else "game.sfc")[0]
        check(f"{what}: {said}", said and why in said and (" has " not in said or said.endswith("which TinySNES does not")))
    for type, map, chip in ((0x25, 0x30, "OBC1"), (0x35, 0x23, "SA-1"), (0x45, 0x32, "S-DD1"), (0x55, 0x20, "S-RTC"), (0xf3, 0x20, "Cx4"), (0xf5, 0x3a, "SPC7110")):
        refused(chip, chip, cartridge(1 << 20, type=type, map=map))
    refused("nothing", "not a Super", b"")
    refused("little", "not a Super", b"PK")
    refused("noise", "not a Super", b"\xff" * 100_000)
    refused("too large", "8 MB", bytes((8 << 20) + 513))
    refused("too large in a zip", "8 MB", zipped([("a.sfc", bytes((8 << 20) + 513))]))
    refused("no game in it", "no .sfc", zipped([("a.nes", plain), (".sfc", b"")]))
    whole = zipped([("a.sfc", plain)])
    refused("a zip cut short", "damaged", whole[:-30])
    refused("one without its start", "damaged", whole[:4] + whole[100:])
    rng = random.Random(5)
    for _ in range(40):
        at = rng.randrange(60, len(whole) - 200)
        refused(f"changed at {at}", "damaged", whole[:at] + bytes([whole[at] ^ 1 << rng.randrange(8)]) + whole[at + 1:])
    for _ in range(40):     # its directory: anything but a crash, and never another game
        at = rng.randrange(len(whole) - 80, len(whole))
        why, data, _ = one(whole[:at] + bytes([rng.randrange(256)]) + whole[at + 1:], "game.zip")
        check("a changed directory", why or data[64:] == plain)


def settings(folder):
    rng, cases = random.Random(6), []       # (snes.json, global.json, the bytes)
    for junk in (b"", b"{}", b"null", b'{"', b'{"Shape": "', b'"\\'):
        cases.append((junk, junk, DEFAULTS))
    for key, value in (("Volume", 101), ("Shape", "16:9"), ("Shape", 1), ("Lines", 0), ("Pad.A", "ZL"), ("Pad.Q", "Y"), ("Pad1.A", "Y")):
        both = json.dumps({key: value}).encode()
        cases.append((both, both, DEFAULTS))
    for volume, gain in ((0, 0), (1, 0), (5, 1), (50, 64), (71, 129), (99, 251), (100, 256)):
        cases.append((b"", json.dumps({"Volume": volume}).encode(), DEFAULTS[:7] + struct.pack("<H", gain) + b"\x20"))
    for _ in range(500):
        value, pad = {"Volume": rng.randrange(101)}, list(range(12))
        shape, lines = rng.randrange(3), rng.randrange(2)
        value["Shape"], value["Lines"] = SHAPES[shape], LINES[lines]
        for i, button in enumerate(BUTTONS):
            if rng.random() < .5:
                pad[i] = rng.randrange(12)
                value["Pad." + button] = PAD[pad[i]]
        word = sum(source << 4 * i for i, source in enumerate(pad))
        cases.append((json.dumps(value, indent=rng.choice([None, "\t"])).encode(), b'{"Shape": "8:7", "Pad.A": "X"}',
                      word.to_bytes(6, "big") + bytes([lines << 2 | shape, 0, 1, 32])))
    ran = subprocess.run([folder / "host", "settings"], input=b"".join(struct.pack("<I", len(f)) + f for c in cases for f in c[:2]), capture_output=True)
    check(f"settings: {ran.stderr[:500]}", ran.returncode == 0 and len(ran.stdout) == 10 * len(cases))
    for i, (own, every, want) in enumerate(cases):
        got = ran.stdout[10 * i:10 * i + 10]
        check(f"{own} {every}: {got.hex()}, not {want.hex()}", got == want)


def games(folder, convert):
    def one(numbered):
        number, path = numbered
        data = path.read_bytes()
        if data[:2] == b"PK":
            with zipfile.ZipFile(path) as packed:
                data = next(packed.read(name) for name in packed.namelist() if name.lower().endswith((".sfc", ".smc")))
        data = data[len(data) % 1024 == 512 and 512:]
        why, made, save = convert(path, f"made{number}")
        if made and made[64:] != data:
            raise Failed(f"{path.name}: not the game")
        if made:
            places = [at for at in PLACES if made[:16] == data[at:at + 16] and made[0x19:64] == data[at + 0x19:at + 64]]
            if not places:
                raise Failed(f"{path.name}: not its header")
            theirs = data[places[-1]:places[-1] + 64]
            changed = [f"{what} {theirs[at]:#x} -> {made[at]:#x}" for at, what in ((0x15, "map"), (0x17, "size"), (0x18, "RAM")) if theirs[at] != made[at]]
            return path.name, None, save, changed
        return path.name, why, None, []
    paths = sorted(path for path in folder.rglob("*") if path.suffix.lower() in (".zip", ".sfc", ".smc"))
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for name, why, save, changed in pool.map(one, enumerate(paths)):
            check(name, True)
            if why or changed or save and save > 64:
                print(f"{name}: {why or ', '.join(changed)}{f', saves {save} KB' if save else ''}")


if __name__ == "__main__":
    sys.exit(main())
