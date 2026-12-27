#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run what `gbc` makes of the launcher's gbc.json and global.json, userland/c/gbc_settings.h, on the PC,
and compare its names with TinyGBC's.

    tests/gbc/run.py
"""
import json
import os
import random
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
HEADER = ROOT + "/userland/c/gbc_settings.h"
THEIRS = ROOT + "/../TinyGBC/firmware/include/"
# Two files, each with its length before it, to 24 bytes.
HOST = """
#include <stdio.h>
#include "gbc_settings.h"
int main(void)
{
    unsigned size;
    char *json[2];
    for (int i = 0; fread(&size, 4, 1, stdin) == 1; i ^= 1) {
        uint8_t to[GBC_SETTINGS_SIZE];
        json[i] = malloc(size + 1);
        if (fread(json[i], 1, size, stdin) != size)
            return 1;
        json[i][size] = 0;
        if (!i)
            continue;
        gbc_settings_read(json[0], json[1], 0x0102030405060708, to);
        fwrite(to, 1, sizeof to, stdout);
        free(json[0]);
        free(json[1]);
    }
    return 0;
}
"""
TIME = bytes(range(8, 0, -1))
DEFAULTS = bytes([100, 0, 0, 0, 0, 0, 0, 0]) + TIME + bytes([1, 0, 3, 2, 4, 5, 6, 7])


def names(text, of):
    return re.findall(r'"([^"]+)"', re.search(re.escape(of) + r"\[\w+\] = \{(.*?)\};", text, re.S)[1])


def main():
    text = open(HEADER).read()
    buttons, pad, palettes, colours = (names(text, "gbc_" + of) for of in ("buttons", "pad_buttons", "palettes", "colours"))
    if os.path.exists(THEIRS):
        video, theirs = open(THEIRS + "tinygbc_video.h").read(), open(THEIRS + "tinygbc_pad.h").read()
        wrong = palettes != names(video, "gb_palette_names") or colours != names(video, "gb_colour_names")
        order = re.findall(r"PAD_(\w+)", theirs.split("pad_source[PAD_SRC_COUNT] = {")[1].split("};")[0])
        wrong |= [{"MINUS": "-", "PLUS": "+"}.get(name, name) for name in order] != [name.upper() for name in pad]
        order = re.findall(r"PAD_JOY_(\w+)", theirs.split("pad_joypad[8] = {")[1].split("};")[0])
        wrong |= order != [name.upper() for name in buttons]
        if wrong:
            return print("FAIL: the names are not TinyGBC's") or 1
    else:
        print("the names not compared: no TinyGBC beside this repository")

    rng, cases = random.Random(6), []       # (gbc.json, global.json, the bytes)
    for junk in (b"", b"{}", b"null", b'{"', b'{"Volume":', b'{"Palette": "', b'"\\'):
        cases.append((junk, junk, DEFAULTS))
    for key, value in (("Volume", 101), ("Volume", "50"), ("Palette", "green"), ("Palette", 2), ("Colours", "x" * 99), ("Pad.A", "HOME"),
                       ("Pad.X", "Y"), ("Pad", "Y"), ("Pad1.A", "Y")):
        both = json.dumps({key: value}).encode()
        cases.append((both, both, DEFAULTS))
    for _ in range(500):
        value, want = {"Volume": rng.randrange(101)}, bytearray(DEFAULTS)
        every = {"Palette": rng.choice(palettes), "Pad.A": "X", "Clock": 1}
        for i, button in enumerate(buttons):
            if rng.random() < .5:
                want[16 + i] = rng.randrange(len(pad))
                value["Pad." + button] = pad[want[16 + i]]
        for key, at, name in (("Palette", 6, palettes), ("Colours", 7, colours)):
            if rng.random() < .7:
                want[at] = rng.randrange(len(name))
                value[key] = name[want[at]]
        if rng.random() < .7:
            want[0] = every["Volume"] = rng.randrange(101)
        cases.append((*(json.dumps(each, indent=rng.choice([None, "\t"])).encode() for each in (value, every)), bytes(want)))

    with tempfile.TemporaryDirectory() as folder:
        open(folder + "/host.c", "w").write(HOST)
        subprocess.run(["gcc", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-g", "-fsanitize=address,undefined", "-fno-sanitize-recover=all",
                        "-I", ROOT + "/userland/c", folder + "/host.c", "-o", folder + "/host"], check=True)
        ran = subprocess.run([folder + "/host"], input=b"".join(len(f).to_bytes(4, "little") + f for c in cases for f in c[:2]), capture_output=True)
    if ran.returncode or len(ran.stdout) != 24 * len(cases):
        return print("FAIL:", ran.stderr.decode()) or 1
    for i, (own, every, want) in enumerate(cases):
        got = ran.stdout[24 * i:24 * i + 24]
        if got != want:
            return print(f"FAIL: {own} {every}: {got.hex()}, not {want.hex()}") or 1
    print(f"PASS: {len(cases)} pairs of files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
