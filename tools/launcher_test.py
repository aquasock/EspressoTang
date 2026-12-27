#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the launcher on the board, by the keys it takes from the console.

    tools/launcher_test.py [--kernel ELF]

Loads ELF first if given, else uses the kernel that is running. Needs a card
and nobody at the gamepads. It tries only what everything else needs: a start,
Settings, a setting that is kept, a game's program and Quit. The rest is for the
person who changed it to try. The user's settings are put aside meanwhile and
back at the end, also if it is stopped halfway (tools/aside.py). The last lines
are the verdicts. About 15 seconds.
"""
import argparse
import re
import sys
import time

import aside
import one_wire

GAME = "/sd/media/nes/ launcher test.nes"     # the first in the list
CONFIG = "/sd/retro-go/config"
UP, DOWN, RIGHT, LEFT, ENTER, BACK, SETTINGS, X = b"\x1b[A", b"\x1b[B", b"\x1b[C", b"\x1b[D", b"\r", b"\x1b", b"m", b"x"

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel")
    args = parser.parse_args()
    if args.kernel and one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    ser = one_wire.open_port(timeout=0.02)
    sh = one_wire.Shell(ser)
    aside.prompt(sh)

    def keys(*typed, wait=0.6):
        for key in typed:
            ser.write(key)
            end = time.monotonic() + wait
            while time.monotonic() < end:
                sh.read()

    def start():
        sh.start("launcher")
        keys(b"", wait=2)

    with aside.Aside(sh, [CONFIG], [f"rm -f '{GAME}'"]):
        sh.run(f"mkdir -p /sd/media/nes; echo nothing > '{GAME}'")

        start()
        check("starts", not re.search(rb"status=-?\d", sh.pending), sh.pending)
        keys(SETTINGS, DOWN, DOWN, ENTER, LEFT, BACK, BACK)     # Audio: Volume
        keys(SETTINGS, UP)                  # over the top, to Quit at the end
        ser.write(ENTER)
        try:
            status, text = sh.finish(5)
        except OSError as problem:
            status, text = None, str(problem)
            aside.prompt(sh)
        check("Settings opens and closes, and its Quit ends it", status == 0, f"{status} {text}")
        text = sh.run(f"cat {CONFIG}/global.json")[1]
        check("a setting is kept", re.search(r'"Volume":\s*95\b', text), text)

        start()
        keys(ENTER, ENTER, wait=0.8)        # into the first tab, and the game's menu, at New game
        ser.write(ENTER)
        try:
            text = sh.wait(rb"with one\r?\n", 5)
        except OSError as problem:
            text = str(problem)
        check("starts the game's program", f"nes: {GAME}: not a NES game" in text, text)
        ser.write(b"\x03")
        status, text = sh.finish(5)
        check("Ctrl-C ends it", status not in (0, 1), f"{status} {text}")

    print()
    for name, ok, detail in results:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f": {detail!r}"))
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
