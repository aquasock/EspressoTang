#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the launcher on the board, by the keys it takes from the console.

    tools/launcher_test.py [--kernel ELF]

Loads ELF first if given, else uses the kernel that is running. Needs a card
and nobody at the gamepads. It puts a game of its own on the card and takes it,
and what the launcher noted about it, away again. What is on the screen is for a
person to see. The last lines are the verdicts. Under a minute.
"""
import argparse
import re
import sys
import time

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
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def keys(*typed, wait=0.4):
        for key in typed:
            ser.write(key)
            end = time.monotonic() + wait
            while time.monotonic() < end:
                sh.read()

    def start():
        sh.start("launcher")
        keys(b"", wait=2)

    def used():
        return int(re.search(r"heap +\d+ +(\d+)", sh.run("free")[1])[1])

    # A card without what the launcher keeps, but for what is put back at the end.
    kept = sh.run(f"test -e {CONFIG}")[0] == 0
    if kept:
        sh.run(f"mv {CONFIG} {CONFIG}.kept")
    try:
        sh.run(f"mkdir -p /sd/media/nes; echo nothing > '{GAME}'")

        start()
        keys(ENTER)                         # into the first tab
        keys(ENTER, wait=0.8)               # the game's menu, at New game
        ser.write(ENTER)
        try:
            text = sh.wait(rb"with one\r?\n", 5)
        except OSError as problem:
            text = str(problem)
        check("starts the game's program", f"nes: {GAME}: not a NES game" in text, text)
        keys(b"", wait=11)                   # it ends by itself
        keys(ENTER, wait=0.8)               # the same game's menu again
        ser.write(ENTER)
        try:
            text = sh.wait(rb"with one\r?\n", 5)
        except OSError as problem:
            text = str(problem)
        check("comes back to the same game", f"nes: {GAME}: not a NES game" in text, text)
        keys(b"", wait=11)

        # Closed by HOME and by Esc, and not opened by X, with what is behind it as it was.
        sh.pending = b""
        keys(SETTINGS, SETTINGS, X, b"o", SETTINGS, BACK, wait=0.6)
        keys(SETTINGS, wait=0.6)
        for _ in range(10):                 # into each menu in it, and back
            keys(ENTER, BACK, DOWN, wait=0.4)
        keys(BACK, wait=0.6)
        check("Settings and its menus open and close", b"nes:" not in sh.pending and b"status=" not in sh.pending, sh.pending)
        keys(ENTER, wait=0.8)
        ser.write(ENTER)
        try:
            text = sh.wait(rb"with one\r?\n", 5)
        except OSError as problem:
            text = str(problem)
        check("and the game is still chosen", f"nes: {GAME}: not a NES game" in text, text)
        keys(b"", wait=11)

        # With a save state and a battery save. What it runs is an echo meanwhile.
        name = GAME.rsplit("/", 1)[1][:-4]
        state, battery = f"/sd/states/nes/{name}.state", f"/sd/saves/nes/{name}.sav"
        ser.write(b"\x03")
        sh.finish(5)
        sh.run(f"mkdir -p /sd/states/nes /sd/saves/nes; printf 'NES\\x1a' > '{GAME}'")
        check("nes says that there is no state", "no save state" in sh.run(f"nes --resume '{GAME}'", 15)[1])
        sh.run(f"echo nothing > '{GAME}'")
        sh.run(f"echo state > '{state}'; echo battery > '{battery}'; cp /bin/nes /tmp/nes; cp /bin/echo /bin/nes")
        sh.start("launcher back")
        keys(b"", wait=2)
        sh.pending = b""
        keys(ENTER, ENTER, wait=1)          # Resume game comes first
        check("resumes the save state", f"--resume {GAME}".encode() in sh.pending, sh.pending)
        keys(ENTER, DOWN, DOWN, DOWN, ENTER, ENTER, wait=0.8)   # Delete save, and No
        sh.pending = b""
        keys(ENTER, DOWN, ENTER, wait=1)
        check("starts a new game with one", GAME.encode() in sh.pending and b"--resume" not in sh.pending, sh.pending)
        keys(ENTER, DOWN, DOWN, DOWN, ENTER, UP, wait=0.8)      # and now Yes
        ser.write(b"\x03")
        sh.finish(5)
        kept_files = [sh.run(f"test -e '{path}'")[0] == 0 for path in (state, battery)]
        sh.start("launcher back")
        keys(b"", wait=2)
        keys(ENTER, DOWN, DOWN, DOWN, ENTER, UP, ENTER, wait=0.8)
        ser.write(b"\x03")
        sh.finish(5)
        kept_files += [sh.run(f"test -e '{path}'")[0] == 0 for path in (state, battery)]
        check("deletes the battery save alone, if told Yes", kept_files == [True, True, True, False], kept_files)
        sh.run(f"rm '{state}'; cp /tmp/nes /bin/nes; rm /tmp/nes")
        sh.start("launcher back")
        keys(b"", wait=2)

        keys(SETTINGS, wait=0.8)
        keys(UP)                            # over the top, to Quit at the end
        ser.write(ENTER)
        try:
            status, text = sh.finish(5)
        except OSError as problem:
            status, text = None, str(problem)
            ser.write(b"\x03")
        check("quits", status == 0, f"{status} {text}")
        text = sh.run(f"cat {CONFIG}/recent.txt")[1]
        check("notes what was played, once", text.count(GAME) == 1, text)

        start()
        keys(SETTINGS, ENTER, ENTER, DOWN, RIGHT, wait=0.6)  # General: the clock on, an hour east
        keys(BACK, BACK, wait=0.8)
        ser.write(b"\x03")
        sh.finish(5)
        text = sh.run(f"cat {CONFIG}/global.json")[1]
        check("the clock's settings are kept", re.search(r'"Clock":\s*(1|true)\b', text) and
              re.search(r'"Timezone":\s*"UTC-01:00"', text), text)     # the sign is the other way round

        start()
        keys(SETTINGS, DOWN, DOWN, DOWN, DOWN, ENTER, RIGHT, wait=0.6)     # NES: Aspect ratio
        keys(DOWN, ENTER, DOWN, ENTER, wait=0.6)     # Palette, from its list
        keys(DOWN, ENTER, ENTER, DOWN, ENTER, wait=0.6)             # player 1's A and B change places
        keys(DOWN, DOWN, ENTER, DOWN, DOWN, ENTER, BACK, wait=0.6)  # and its Select is A, which no other has
        keys(DOWN, ENTER, ENTER, DOWN, ENTER, UP, ENTER, wait=0.6)  # player 2's too, then Defaults
        keys(BACK, BACK, UP, UP, ENTER, LEFT, BACK, BACK, wait=0.8)     # Audio: Volume
        ser.write(b"\x03")
        sh.finish(5)
        text = sh.run(f"cat {CONFIG}/nes.json")[1]
        check("the NES's settings are kept", dict(re.findall(r'"([\w.]+)":\s*"?([^",\r\n]+)', text)) == {
            "Shape": "1:1", "Palette": "asqrealc", "Pad1.A": "Y", "Pad1.B": "B",
            "Pad1.Select": "A"}, text)
        text = sh.run(f"cat {CONFIG}/global.json")[1]
        check("the volume is kept for all programs", re.search(r'"Volume":\s*95\b', text), text)

        before = used()
        for _ in range(2):
            start()
            ser.write(b"\x03")
            status, text = sh.finish(5)
        check("Ctrl-C ends it", status not in (0, 1), f"{status} {text}")
        after = used()
        check("and nothing is left in memory", after - before < 64, f"{before} {after}")

        start()
        keys(SETTINGS, ENTER, DOWN, DOWN, ENTER, wait=0.6)   # General, Language
        keys(DOWN, ENTER, wait=0.6)                 # French, and yes to a restart
        sh.pending = b""
        keys(ENTER, wait=3)
        check("another language: it starts again", b"status=" not in sh.pending, sh.pending)
        keys(SETTINGS, ENTER, DOWN, DOWN, DOWN, RIGHT, BACK, DOWN, wait=0.6)     # General: Autostart
        # Video: gb for the Start screen, the first of Hide screens, no covers, and pages.
        keys(ENTER, ENTER, DOWN, DOWN, DOWN, ENTER, DOWN, ENTER, ENTER, BACK, wait=0.6)
        keys(DOWN, ENTER, DOWN, ENTER, BACK, BACK, wait=0.6)
        ser.write(b"\x03")
        status, text = sh.finish(5)
        check("and Ctrl-C ends both", status not in (0, 1) and "launcher" not in sh.run("ps")[1], f"{status} {text}")
        text = sh.run(f"cat {CONFIG}/global.json {CONFIG}/launcher.json")[1]
        check("the settings are kept", re.search(r'"Language":\s*1\b', text) and
              re.search(r'"StartWithBoard":\s*1\b', text) and re.search(r'"StartTab":\s*"gb"', text) and
              re.search(r'"ShowPreview":\s*0\b', text) and re.search(r'"ScrollMode":\s*1\b', text) and
              len(re.findall(r'"HideTab\.\w+":\s*1\b', text)) == 1, text)

        # gb is 2, and the next 3. Which one it is on is noted as a menu is closed.
        on = []
        for command in ("launcher", "launcher back"):
            sh.start(command)
            keys(b"", wait=2)
            keys(SETTINGS, BACK, wait=0.8)
            if command == "launcher":
                keys(DOWN, SETTINGS, BACK, wait=0.8)    # to the next, which "back" must keep
            ser.write(b"\x03")
            sh.finish(5)
            on.append(re.search(r'"SelectedTab":\s*(\d+)', sh.run(f"cat {CONFIG}/launcher.json")[1])[1])
        check("starts on the screen chosen, but not after a game", on == ["3", "3"], on)

        # Reset settings, at General's end: No, and then Yes, which starts it again.
        sh.run(f"echo '{{}}' > {CONFIG}/nes.json; echo '{GAME}' > {CONFIG}/favorite.txt")
        start()
        sh.pending = b""
        keys(SETTINGS, ENTER, UP, ENTER, ENTER, BACK, BACK, wait=0.6)
        there = sh.pending
        keys(SETTINGS, ENTER, UP, ENTER, UP, wait=0.6)
        keys(ENTER, wait=3)
        there += sh.pending
        ser.write(b"\x03")
        sh.finish(5)
        text = sh.run(f"ls {CONFIG}; cat {CONFIG}/*.json; cat {CONFIG}/favorite.txt")[1]
        check("resets the settings alone, if told Yes", b"status=" not in there and "nes.json" not in text and GAME in text and
              "recent.txt" in text and not re.search(r'"(Language|StartWithBoard|HideTab\.\w+)":\s*1\b|"StartTab":\s*"gb"', text), text)

        sh.run(f"cp /bin/ls {CONFIG}/launcher.json; echo '{{\"FontType\": ' > {CONFIG}/global.json")
        start()
        keys(SETTINGS, wait=0.8)
        keys(UP)
        ser.write(ENTER)
        try:
            status, text = sh.finish(5)
        except OSError as problem:
            status, text = None, str(problem)
            ser.write(b"\x03")
        check("starts with damaged settings", status == 0, f"{status} {text}")

        sh.run("fbtest 5 > /tmp/first &")
        time.sleep(1)
        status, text = sh.run("launcher", 10)
        check("says when the screen is taken", status == 1 and "busy" in text.lower(), f"{status} {text}")
        time.sleep(5)
        sh.run("rm /tmp/first")
        check("nes without a game", sh.run("nes /none")[0] == 1 and sh.run("nes")[0] == 2)
    finally:
        ser.write(b"\x03")                  # a launcher that a failure left open
        keys(b"", wait=1)
        sh.run(f"rm '{GAME}'")
        sh.run("rm -f '/sd/states/nes/ launcher test.state' '/sd/saves/nes/ launcher test.sav'")
        sh.run("test -e /tmp/nes && cp /tmp/nes /bin/nes && rm /tmp/nes")
        sh.run(f"rm -r {CONFIG}")
        if kept:
            sh.run(f"mv {CONFIG}.kept {CONFIG}")
        sh.run("sync")

    print()
    for name, ok, detail in results:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f": {detail!r}"))
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
