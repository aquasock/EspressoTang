#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run what `nes` makes of the launcher's nes.json and global.json, userland/c/nes_settings.h, on the PC.

    tests/nes/run.py
"""
import json
import os
import random
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
HEADER = ROOT + "/userland/c/nes_settings.h"
PALETTES = ROOT + "/../TinyNES/tools/gen_fceumm_palettes.py"
PLAYER = ROOT + "/../TinyNES/firmware/apps/nes_bench/main.cpp"
# Pairs of files, each with its length before it, to 20 bytes a pair.
HOST = """
#include <stdio.h>
#include "nes_settings.h"
int main(void)
{
    unsigned size;
    char *json[2];
    for (int i = 0; fread(&size, 4, 1, stdin) == 1; i ^= 1) {
        uint8_t to[NES_SETTINGS_SIZE];
        json[i] = malloc(size + 1);
        if (fread(json[i], 1, size, stdin) != size)
            return 1;
        json[i][size] = 0;
        if (!i)
            continue;
        nes_settings_read(json[0], json[1], to);
        fwrite(to, 1, sizeof to, stdout);
        free(json[0]);
        free(json[1]);
    }
    return 0;
}
"""
DEFAULTS = bytes([0, 1, 6, 7, 2, 3, 4, 5] * 2 + [0, 0, 100, 0])
BUTTONS = ["A", "B", "Select", "Start", "Up", "Down", "Left", "Right"]
PAD = ["B", "Y", "Up", "Down", "Left", "Right", "-", "+", "A", "X", "L", "R", "ZL", "ZR"]
SHAPES = ["8:7", "1:1", "4:3"]


def main():
    text = open(HEADER).read()
    names = re.findall(r'"([^"]+)"', text.split("nes_palettes[NES_PALETTES] = {")[1].split("};")[0])
    if os.path.exists(PALETTES):
        theirs = re.findall(r'"([^"]+)"', open(PALETTES).read().split("NAMES = [")[1].split("]")[0])
        if names != theirs:
            return print("FAIL: the palettes are not TinyNES's") or 1
        theirs = re.findall(r"WII_(\w+)", open(PLAYER).read().split("PAD_BIT[] = {")[1].split("};")[0])
        if [{"SELECT": "-", "START": "+"}.get(name, name) for name in theirs] != [name.upper() for name in PAD]:
            return print("FAIL: the pad's buttons are not TinyNES's") or 1
    else:
        print("the names not compared: no TinyNES beside this repository")

    rng, cases = random.Random(5), []       # (what, nes.json, global.json, the bytes)
    for text in ("", "{}", "\0", "null", "[]", '"', '{"', '{"Volume', '{"Volume"', '{"Volume":', '{"Shape": "', '"\\', "\x7fELF\1\1\1"):
        cases.append((repr(text), text.encode(), text.encode(), DEFAULTS))
    for _ in range(500):
        value, want = {}, bytearray(DEFAULTS)
        for pad in (0, 1):
            for i, button in enumerate(BUTTONS):
                if rng.random() < .5:
                    want[8 * pad + i] = rng.randrange(len(PAD))
                    value[f"Pad{pad + 1}.{button}"] = PAD[want[8 * pad + i]]
        for key, at, name in (("Shape", 16, SHAPES), ("Palette", 17, names)):
            if rng.random() < .7:
                want[at] = rng.randrange(len(name))
                value[key] = name[want[at]]
        # Each file with what counts only in the other, too.
        value["Volume"] = rng.randrange(101)
        every = {"Shape": rng.choice(SHAPES), "Palette": rng.choice(names), "Pad1.A": "X", "Clock": 1, "Timezone": "Volume"}
        if rng.random() < .7:
            want[18] = every["Volume"] = rng.randrange(101)
        if rng.random() < .7:
            value["Mute"] = rng.random() < .5       # a launcher before log 53 wrote it
        value["Other"] = rng.choice(["Volume", 'a "Mute": true', "\\", 7, None, [1, "Volume"]])
        files = []
        for each in (value, every):
            items = list(each.items())
            rng.shuffle(items)
            files.append(json.dumps(dict(items), indent=rng.choice([None, "\t"])).encode() + b"\0")
        cases.append((str(files), *files, bytes(want)))
    for key, value in (("Volume", 101), ("Volume", -1), ("Volume", "50"), ("Volume", None), ("Mute", 0), ("Mute", "true"), ("Shape", "16:9"),
                       ("Shape", 2), ("Palette", "x" * 99), ("Pad1.A", "HOME"), ("Pad3.A", "Y"), ("Pad1.X", "Y"), ("Pad1", "Y"), ("Pad2.", "Y")):
        cases.append((f"{key} {value}", json.dumps({key: value}).encode(), json.dumps({key: value}).encode(), DEFAULTS))
    whole, every = cases[20][1:3]
    cut = [("cut", whole[:n], every[:n], None) for n in range(len(whole))] + [("junk", rng.randbytes(rng.randrange(300)), rng.randbytes(rng.randrange(300)), None) for _ in range(500)]

    with tempfile.TemporaryDirectory() as folder:
        open(folder + "/host.c", "w").write(HOST)
        subprocess.run(["gcc", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-g", "-fsanitize=address,undefined", "-fno-sanitize-recover=all",
                        "-I", ROOT + "/userland/c", folder + "/host.c", "-o", folder + "/host"], check=True)
        ran = subprocess.run([folder + "/host"], input=b"".join(len(f).to_bytes(4, "little") + f for c in cases + cut for f in c[1:3]), capture_output=True)
    if ran.returncode or len(ran.stdout) != 20 * len(cases + cut):
        return print("FAIL:", ran.stderr.decode()) or 1
    for i, (what, _, _, want) in enumerate(cases + cut):
        got = ran.stdout[20 * i:20 * i + 20]
        sound = all(b < len(PAD) for b in got[:16]) and got[16] < 3 and got[17] < len(names) and got[18] <= 100 and got[19] == 0
        if not sound or want is not None and got != want:
            return print(f"FAIL: {what}: {got.hex()}, not {want and want.hex()}") or 1
    print(f"PASS: {len(cases + cut)} pairs of files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
