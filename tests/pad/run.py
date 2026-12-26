#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test how the kernel makes a gamepad of a Wii Classic Controller.

    tests/pad/run.py
    tests/pad/run.py --mutants    show that planted bugs are caught
"""
import ctypes as C
import itertools
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
CODE = "kernel/src/i2c/classic.rs"
MUTANTS = [
    ("1 << 14, 1 << 12, 1 << 13, 1 << 11", "1 << 12, 1 << 14, 1 << 13, 1 << 11"),
    ("1 << 5, 1 << 1, 1 << 15", "1 << 1, 1 << 5, 1 << 15"),
    ("1 << 2, 0, 0, 1 << 3", "1 << 2, 0, 1 << 3, 0"),
    ("const RIGHT: u16 = 1 << 7", "const RIGHT: u16 = 1 << 6"),
    ("(1, 1) => 3", "(1, 1) => 5"),
    ("- (held & less != 0) as i32", "- (held & less != 0) as i32 * 2"),
    ("self.stick(i, report[i], -1)", "self.stick(i, report[i], 1)"),
    ("[1, low, high, hat, lx[0], lx[1], ly[0], ly[1], rx", "[1, low, high, hat, rx[0], rx[1], ly[0], ly[1], lx"),
    ("v @ 88..=168 => v as i32", "v @ 88..=168 => v as i32 / 128 * 128"),
    ("self.reach[i] * 15 / 16", "self.reach[i] / 2"),
    ("part * 32768 / full", "part * 32769 / full"),
    ("- REST).clamp(0, full)", ").clamp(0, full)"),
]
# The report's last two bytes, each from its lowest bit; the bits are 0 while held.
# After TinyTang's WII-004.
WIRE = ["", "R", "+", "HOME", "-", "L", "down", "right", "up", "left", "ZR", "X", "A", "Y", "B", "ZL"]
# /dev/gamepad's bits, from the lowest.
NAMES = ["B", "A", "Y", "X", "L", "R", "ZL", "ZR", "-", "+", "L3", "R3", "HOME", "CAPTURE"]
HATS = {(0, -1): 0, (1, -1): 1, (1, 0): 2, (1, 1): 3, (0, 1): 4, (-1, 1): 5, (-1, 0): 6, (-1, -1): 7, (0, 0): 8}
count = 0


def expect(what, good):
    global count
    if not good:
        print(f"FAIL: {what}")
        sys.exit(1)
    count += 1


def build(root):
    host = re.search(r"^host: (.+)$", subprocess.check_output(["rustc", "-vV"], text=True), re.M)[1]
    subprocess.run(["cargo", "build", "--release", "--quiet", "--target", host, "--target-dir",
                    f"{root}/tests/pad/target"], check=True, cwd=f"{root}/tests/pad")
    return C.CDLL(f"{root}/tests/pad/target/{host}/release/libpad.so")


def report(held=(), lx=128, rx=128, ly=128, ry=128):
    bits = 0xffff
    for name in held:
        bits &= ~(1 << WIRE.index(name))
    return bytes([lx, rx, ly, ry, 0, 0]) + struct.pack("<H", bits)


def test(lib):
    def pads(reports):
        out = C.create_string_buffer(12 * len(reports))
        lib.pads(b"".join(reports), out, C.c_size_t(len(reports)))
        return [struct.unpack("<BHB4H", out.raw[i:i + 12]) for i in range(0, len(out.raw), 12)]

    # Every set of buttons: each is its own, and the ways make the hat.
    keys = WIRE[1:]
    sets = [[k for i, k in enumerate(keys) if n >> i & 1] for n in range(1 << len(keys))]
    for held, got in zip(sets, pads([report(h) for h in sets])):
        way = lambda more, less: (more in held) - (less in held)
        want = sum(1 << NAMES.index(k) for k in held if k in NAMES)
        expect(f"{held}: {got}", got == (1, want, HATS[way("right", "left"), way("down", "up")]) + (32768,) * 4)

    # Each stick alone, with its middle and its travel as real ones have them.
    # Which of the four, by its place in the result, and which way is more.
    for (name, place, sign), middle, travel in itertools.product(
            (("lx", 3, 1), ("ly", 4, -1), ("rx", 5, 1), ("ry", 6, -1)), range(104, 153), (92, 100, 110, 127)):
        low, high = max(0, middle - travel), min(255, middle + travel)
        there = [*range(middle, high + 1), *range(high, low - 1, -1), *range(low, high + 1)]
        got = pads([report(**{name: v}) for v in there])
        what = f"{name}, middle {middle}, travel {travel}"
        for v, at in zip(there, got):
            off = (v - middle) * sign
            expect(f"{what}: only it moves: {at}", all(at[i] == 32768 for i in range(3, 7) if i != place))
            expect(f"{what}: {v} gives {at[place]}",
                   at[place] == 32768 if abs(off) <= 3 else (at[place] > 32768) == (off > 0) and at[place] != 32768)
        up = [at[place] for at in got[-(high - low + 1):]]
        expect(f"{what}: goes one way", all((b - a) * sign >= 0 for a, b in zip(up, up[1:])))
        for v, at in ((low, up[0]), (high, up[-1])):
            if abs(v - middle) >= 0.95 * max(90, middle - low, high - middle):
                expect(f"{what}: reaches the edge at {v}: {at}", at == (65535 if (v > middle) == (sign > 0) else 0))
        # Half of the way is about half; the travel is known by now.
        half = up[middle + travel // 2 - low]
        expect(f"{what}: half of the way gives {half}", abs(abs(half - 32768) / 32768 - 0.5) < 0.09)

    # Held to one side as it is plugged in: not taken for the middle.
    for v in (0, 20, 87, 169, 230, 255):
        expect(f"held at {v}", pads([report(lx=v), report()])[1][3] == 32768)
    r = random.Random(1)
    for _ in range(300):
        for at in pads([bytes(r.randrange(256) for _ in range(8)) for _ in range(300)]):
            expect(f"anything at all: {at}", at[0] == 1 and at[1] < 1 << 13 and not at[1] & 0xc00 and at[2] <= 8)


def main():
    if "--one" in sys.argv:
        test(build(sys.argv[2]))
        print(f"{count} checks passed")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT]).returncode
    if "--mutants" in sys.argv:
        running = []
        for old, new in MUTANTS:
            work = tempfile.mkdtemp()
            for part in ("kernel/src", "tests/pad"):
                shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}", ignore=shutil.ignore_patterns("target"))
            text = open(f"{work}/{CODE}").read()
            assert text.count(old) == 1, old
            open(f"{work}/{CODE}", "w").write(text.replace(old, new))
            running.append((old, work, subprocess.Popen([sys.executable, __file__, "--one", work], text=True,
                                                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
        for old, work, process in running:
            said = process.communicate(timeout=300)[0].strip().splitlines()
            caught = process.returncode == 1 and said and said[-1].startswith("FAIL: ")
            bad |= not caught
            print(f"{'caught' if caught else 'MISSED'}: {old!r}: {said[-1][:110] if said else ''}")
            shutil.rmtree(work)
    return bad


if __name__ == "__main__":
    sys.exit(main())
