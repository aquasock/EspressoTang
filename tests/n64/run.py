#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run on the PC what `n64` makes of a game, userland/c/n64_rom.h, against the same made in Python, and
of the launcher's settings, userland/c/n64_settings.h.

    tests/n64/run.py                                     with games made up here
    tests/n64/run.py --support n64.program --games FOLDER  also with each game there
"""
import argparse
import concurrent.futures
import json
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
#include "n64_rom.h"
#include "n64_settings.h"
static uint32_t last;
static void progress(uint32_t done, uint32_t all) { if (done < last || done > all) abort(); last = done; }
int main(int argc, char **argv)
{
    if (argc == 2) {
        static char text[4096];
        uint8_t to[N64_SENT];
        text[fread(text, 1, sizeof text - 1, stdin)] = 0;
        n64_settings_read(text, atoi(argv[1]), to);
        fwrite(to, 1, sizeof to, stdout);
        return 0;
    }
    n64_progress = progress;
    // Twice, as nothing may be left from the last.
    for (int i = 0; i < argc - 2; i++) {
        last = 0;
        const char *why = n64_convert(argv[i == 0 ? 1 : 3], argv[2], argv[4]);
        if (why && i)
            return puts(why), 3;
        if (i)
            printf("%u %u\\n", (unsigned)n64_out.done, n64_out.saves);
        i += i == 1 ? argc : 0;
    }
    return 0;
}
"""
SEEDS = {0x0b050ee0: 0x78, 0x98bc2c86: 0x91, 0xacc8580a: 0x85}
PART = 1 << 16


class Failed(Exception):
    pass


def check(what, good):
    check.count += 1
    if not good:
        raise Failed(what)


check.count = 0


def with_crc(data, crc):
    """The same with its last four bytes changed so that its CRC-32 is this."""
    table = []
    for i in range(256):
        for _ in range(8):
            i = i >> 1 ^ (0xedb88320 if i & 1 else 0)
        table.append(i)
    state = ~crc & 0xffffffff
    for _ in range(4):
        index = next(i for i in range(256) if table[i] >> 24 == state >> 24)
        state = (state ^ table[index]) << 8 & 0xffffffff | index
    start = ~zlib.crc32(data[:-4]) & 0xffffffff
    made = data[:-4] + struct.pack("<I", state ^ start)
    assert zlib.crc32(made) == crc
    return made


def cartridge(size, crc=None, seed=1):
    data = bytearray(random.Random(seed).randbytes(size))
    data[:4] = bytes.fromhex("80371240")
    if crc:
        data[0x40:0x1000] = with_crc(bytes(data[0x40:0x1000]), crc)
    return bytes(data)


LIST = {b"ABC_": 1, b"ABCJ": 4, b"ABCU": 2, b"XYZP": 5, b"ZZZ_": 0}


def support(starter=272, program=80_368, orig=58, seed=226, name=b"ETN2", saves=b"".join(key + bytes([LIST[key]]) for key in sorted(LIST))):
    body = random.Random(7).randbytes(starter + program) + saves
    head = struct.pack("<4s7I", name, len(body), zlib.crc32(body), starter, orig, seed, program, len(saves))
    return head + struct.pack("<I", zlib.crc32(head)) + body


def kind(game, more):
    """What it saves in, by the list."""
    at = 36 + sum(struct.unpack_from("<I", more, place)[0] for place in (12, 24))
    found = {more[i:i + 4]: more[i + 4] for i in range(at, len(more), 5)}
    number = bytes(game[0x3b:0x3f])
    return found.get(number, found.get(number[:3] + b"_", 3))


def up(data):
    return data + bytes(-len(data) % PART)


def wanted(game, more):
    _, _, _, starter, orig, seed, length, _, _ = struct.unpack("<4s8I", more[:36])
    begin, program = bytearray(more[36:36 + starter]), more[36 + starter:36 + starter + length]
    data, number = bytearray(up(game) + program), SEEDS.get(zlib.crc32(game[0x40:0x1000]))
    if number:
        data = bytearray(up(data))
        begin[orig:orig + 2] = struct.pack(">H", 0xb000 + (len(data) >> 16))
        begin[seed:seed + 2] = struct.pack(">H", number)
        data += game[0x40:0x1000]
        data[0x40:0x40 + starter] = begin
    data += bytes(-len(data) % 8)
    return b"N64R" + struct.pack("<II", len(data), sum(data) & 0xffffffff) + data


def swapped(data, order):
    out = bytearray(len(data))
    for i in range(4):
        out[i::4] = data[i ^ order::4]
    return bytes(out)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--games", type=pathlib.Path)
    parser.add_argument("--support", type=pathlib.Path)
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
        more = folder / "more"
        more.write_bytes(support())
        other = folder / "other.v64"
        other.write_bytes(swapped(cartridge(5000, 0x98bc2c86, 99), 1))

        def convert(path, by=more, name="made"):
            made = folder / name
            ran = subprocess.run([folder / "host", other, by, path, made], capture_output=True, text=True)
            if ran.returncode not in (0, 3):
                raise Failed(f"{path}: {ran.stderr[:2000]}")
            if ran.returncode:
                check("nothing is left of it", not made.exists())
                return ran.stdout.strip(), None
            data = made.read_bytes()
            made.unlink()
            size, convert.saves = map(int, ran.stdout.split())
            check("its size", size == len(data))
            return None, data

        def same(what, path, game, by=more, name="made"):
            why, data = convert(path, by, name)
            check(f"{what}: {why}", data is not None)
            check(what, data == wanted(game, by.read_bytes()))
            check(f"{what}: what it saves in", asked.games or convert.saves == kind(game, by.read_bytes()))

        def refused(what, data, why, by=more):
            path = folder / "bad.z64"
            path.write_bytes(data)
            said, _ = convert(path, by)
            check(f"{what}: {said}", said is not None and why in said)

        path = folder / "game.z64"
        for size in (4096, 4100, PART - 12, PART - 8, PART, PART + 4, 2 * PART - 12, 1 << 20, (3 << 20) + 36):
            for crc in (None, *SEEDS):
                game = cartridge(size, crc, size)
                for order in (0, 1, 3):
                    path.write_bytes(swapped(game, order))
                    same(f"{size} bytes, {crc}, order {order}", path, game)
        for number, saves in ((b"ABCE", 1), (b"ABCJ", 4), (b"ABCU", 2), (b"XYZP", 5), (b"XYZE", 3), (b"ZZZE", 0), (b"ABDE", 3), (b"ZZZZ", 0), (bytes(4), 3)):
            game = bytearray(cartridge(5000))
            game[0x3b:0x3f] = number
            path.write_bytes(swapped(game, 1))
            same(f"the list: {number}", path, bytes(game))
            check(f"the list: {number}", convert.saves == saves)
        by = folder / "others"
        by.write_bytes(support(saves=b""))
        same("an empty list", path, bytes(game), by)
        for starter, program in ((4, 4), (0xfc0, 8), (100, PART - 100), (100, PART - 104), (272, (512 << 10) - 297)):
            by = folder / "others"
            by.write_bytes(support(starter, program, 0, 2))
            same(f"a program of {program}", path, game, by)
        game = cartridge(300_000, 0x0b050ee0)
        for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            for name in ("A GAME.z64", "a folder/game.N64", "x" * 250 + ".v64"):
                with zipfile.ZipFile(path, "w", method) as file:
                    file.writestr("readme.txt", "no game")
                    file.writestr(name, game)
                same(f"zipped as {name[:20]}", path, game)
        whole = path.read_bytes()
        refused("a zip cut short", whole[:-1], "damaged")
        at = whole.index(game[1000:1100]) if method == zipfile.ZIP_STORED else len(whole) // 2
        refused("a changed zip", whole[:at] + bytes([whole[at] ^ 1]) + whole[at + 1:], "damaged")
        with zipfile.ZipFile(path, "w") as file:
            file.writestr("game.sfc", game)
        refused("a zip of another system's", path.read_bytes(), "no .z64")
        refused("no game", b"", "not a Nintendo 64 game")
        refused("a short one", game[:4092], "not a Nintendo 64 game")
        refused("an odd one", game[:5001], "not a Nintendo 64 game")
        refused("another start", bytes(4) + game[4:], "not a Nintendo 64 game")
        refused("another start, short", bytes(4) + game[4:5000], "not a Nintendo 64 game")
        for what, data in (("cut short", support()[:-1]), ("changed", support()[:-1] + b"x"), ("a changed head", support()[:13] + b"x" + support()[14:]),
                           ("a place outside", support(orig=271)), ("another outside", support(seed=272)), ("too large", support(program=(512 << 10) - 296)), ("empty", b""), ("of the first version", support(name=b"ETN1")), ("an odd list", support(saves=b"ABC_"))):
            by = folder / "others"
            by.write_bytes(data)
            refused("its program: " + what, game, "n64.program", by)
        refused("no program", game, "n64.program", folder / "none")
        # The largest there are, with and without a starter, and one more.
        for crc in (None, 0x98bc2c86):
            game = cartridge(64 << 20, crc)
            path.write_bytes(game)
            same(f"64 MB, {crc}", path, game)
        refused("more than 64 MB", game + bytes(4), "larger")

        # wii_pad.v starts with the same map.
        bits = {"R": 1, "+": 2, "-": 4, "L": 5, "Down": 6, "Right": 7, "Up": 8, "Left": 9, "ZR": 10, "X": 11, "A": 12, "Y": 13, "B": 14, "ZL": 15}
        buttons = "A", "B", "Z", "Start", "Up", "Down", "Left", "Right", "L", "R", "C Up", "C Down", "C Left", "C Right"
        usual = "A", "B", "L", "+", "Up", "Down", "Left", "Right", "ZL", "R", "Right stick", "-", "Y", "X"

        def settings(saves, text):
            return subprocess.run([folder / "host", str(saves)], input=text.encode(), capture_output=True, check=True).stdout

        def mapped(saves, chosen):
            digits = [15] * 16
            for place, button in enumerate(chosen):
                if button in bits:
                    digits[bits[button]] = place
            digits[10] = 2 if digits[10] == 15 else digits[10]
            return bytes([saves]) + sum(digit << 4 * i for i, digit in enumerate(digits)).to_bytes(8, "little")
        check("the usual map", settings(3, "") == mapped(3, usual) == bytes([3]) + 0x81C0D264752BF39F.to_bytes(8, "little"))
        for text in ("{}", "{", '{"Pad.A":"none such","Pad.Q":"B","Pad.B":5}', "x" * 4000):
            check(f"settings of no use: {text[:20]}", settings(0, text) == mapped(0, usual))
        for i in range(200):
            chosen = random.Random(i).sample([*bits, "Right stick"], len(buttons))
            check(f"buttons {chosen}", settings(i % 6, json.dumps({"Pad." + name: button for name, button in zip(buttons, chosen)})) == mapped(i % 6, chosen))

        if asked.games:
            def one(at, path):
                with zipfile.ZipFile(path) as file:
                    name = next(name for name in file.namelist() if name.lower().endswith((".z64", ".n64", ".v64")))
                    game = file.read(name)
                order = {b"\x80": 0, b"\x37": 1, b"\x40": 3}[game[:1]]
                same(path.name, path, swapped(game, order) if order else game, asked.support or more, f"made{at}")
            games = sorted(asked.games.glob("*.zip"))
            with concurrent.futures.ThreadPoolExecutor(6) as pool:
                list(pool.map(one, range(len(games)), games))
            print(f"{len(games)} games")
    print(f"PASS: {check.count} checks")


if __name__ == "__main__":
    try:
        main()
    except Failed as why:
        sys.exit(f"FAIL: {why}")
