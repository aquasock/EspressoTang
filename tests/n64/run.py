#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run on the PC what `n64` makes of a game, userland/c/n64_rom.h, against the same made in Python.

    tests/n64/run.py                                     with games made up here
    tests/n64/run.py --support n64.program --games FOLDER  also with each game there
"""
import argparse
import concurrent.futures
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
static uint32_t last;
static void progress(uint32_t done, uint32_t all) { if (done < last || done > all) abort(); last = done; }
int main(int argc, char **argv)
{
    n64_progress = progress;
    // Twice, as nothing may be left from the last.
    for (int i = 0; i < argc - 2; i++) {
        last = 0;
        const char *why = n64_convert(argv[i == 0 ? 1 : 3], argv[2], argv[4]);
        if (why && i)
            return puts(why), 3;
        if (i)
            printf("%u\\n", (unsigned)n64_out.done);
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


def support(starter=272, program=80_368, orig=58, seed=226):
    body = random.Random(7).randbytes(starter + program)
    head = struct.pack("<4s6I", b"ETN1", len(body), zlib.crc32(body), starter, orig, seed, program)
    return head + struct.pack("<I", zlib.crc32(head)) + body


def up(data):
    return data + bytes(-len(data) % PART)


def wanted(game, more):
    _, _, _, starter, orig, seed, _, _ = struct.unpack("<4s7I", more[:32])
    begin, program = bytearray(more[32:32 + starter]), more[32 + starter:]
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
            check("its size", int(ran.stdout) == len(data))
            return None, data

        def same(what, path, game, by=more, name="made"):
            why, data = convert(path, by, name)
            check(f"{what}: {why}", data is not None)
            check(what, data == wanted(game, by.read_bytes()))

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
        for starter, program in ((4, 4), (0xfc0, 8), (100, PART - 100), (100, PART - 104), (272, (512 << 10) - 272)):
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
                           ("a place outside", support(orig=271)), ("another outside", support(seed=272)), ("too large", support(program=(512 << 10) - 271)), ("empty", b"")):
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
