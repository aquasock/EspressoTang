#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test /dev/fb, the screen for programs, and the C library on the board.

    tools/fb_test.py [--kernel ELF]

Loads ELF first if given, else uses the kernel that is running, with a card in:
in memory files cannot be renamed. What is on the
screen is for a person to see: `fbtest` alone shows a picture until HOME or
Ctrl-C. The last lines are the verdicts. Under half a minute.
"""
import argparse
import re
import sys
import time

import one_wire

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel")
    args = parser.parse_args()
    if args.kernel and one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    status, text = sh.run("fbtest libc", 15)
    check("the C library", status == 0 and text.count(" ok") == 22 and "FAILED" not in text, text)
    status, text = sh.run("fbtest 4 x")
    check("refuses what it does not know", status == 2, text)

    def shows(name, seconds=3):
        status, text = sh.run(f"fbtest {seconds}", seconds + 10)
        found = re.search(r"(\d+) frames, ([\d.]+) a second, longest ([\d.]+) ms", text)
        check(name, status == 0 and found and 59 < float(found[2]) < 61, text)

    shows("a picture a frame")
    sh.run("fbtest 4 > /tmp/first &")
    time.sleep(1)
    status, text = sh.run("fbtest 1")
    check("one program at a time", status == 1 and "busy" in text.lower(), text)
    time.sleep(4)
    status, text = sh.run("cat /tmp/first")
    check("which the second did not disturb", " frames, " in text, text)

    status, text = sh.run("fbtest crash", 10)
    check("a crash is reported", status not in (0, 1), f"{status} {text}")
    shows("and leaves the screen free", 1)

    sh.start("fbtest")
    time.sleep(1)
    ser.write(b"\x03")
    status, text = sh.finish(5)
    check("Ctrl-C ends it", status not in (0, 1), f"{status} {text}")
    shows("and leaves the screen free again", 1)

    sh.run("misbehave spin &")
    status, text = sh.run("fbtest 2", 15)
    check("beside a program that never pauses", status == 0 and " frames, " in text, text)
    spinning = re.findall(r"^ *(\d+) .*misbehave", sh.run("ps")[1], re.M)
    for pid in spinning:
        sh.run(f"kill -9 {pid}")
    before = re.search(r"\d.*", sh.run("free")[1])
    for _ in range(5):
        sh.run("fbtest 0.2")
    sh.run("rm /tmp/first")
    print("\nfree before and after five more:", before and before[0], sh.run("free")[1])

    print()
    for name, ok, detail in results:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f": {detail!r}"))
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
