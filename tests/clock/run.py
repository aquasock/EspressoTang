#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test how the kernel reads and sets the DS3231's time, against Python's calendar.

    tests/clock/run.py
    tests/clock/run.py --mutants    show that planted bugs are caught
"""
import ctypes as C
import datetime as dt
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
CALENDAR, CHIP = "kernel/src/calendar.rs", "kernel/src/i2c/ds3231.rs"
MUTANTS = [
    (CALENDAR, "at.month > 2", "at.month > 1"),
    (CALENDAR, "- y / 100 +", "+"),
    (CALENDAR, "day / 36_524 - day / 146_096", "day / 36_524"),
    (CHIP, "bcd & 0xf < 10 && ", ""),
    (CHIP, "hour % 12 + if", "hour + if"),
    (CHIP, "{ 100 } else", "{ 0 } else"),
    (CHIP, "(date(time) == at).then_some(time)", "Some(time)"),
    (CHIP, "time / 86400 + 3", "time / 86400 + 4"),
    (CHIP, "{ CENTURY } else", "{ 0 } else"),
    (CHIP, "|| !(1..=7).contains(&r[3])", ""),
]
UTC = dt.timezone.utc
FIRST, LAST = (int(dt.datetime(y, 1, 1, tzinfo=UTC).timestamp()) for y in (2000, 2200))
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
                    f"{root}/tests/clock/target"], check=True, cwd=f"{root}/tests/clock")
    lib = C.CDLL(f"{root}/tests/clock/target/{host}/release/libends.so")
    lib.time.restype, lib.registers.restype = C.c_int64, C.c_bool
    return lib


def bcd(n):
    return n // 10 << 4 | n % 10


def unbcd(b):
    return None if b & 15 > 9 or b >> 4 > 9 else (b >> 4) * 10 + (b & 15)


def should(r):
    """What the datasheet says seven registers mean."""
    try:
        hour = unbcd(r[2])
        if r[2] & 0x40:
            hour = unbcd(r[2] & 0x1f)
            if not 1 <= hour <= 12:
                return -1
            hour = hour % 12 + (12 if r[2] & 0x20 else 0)
        if not 1 <= r[3] <= 7:
            return -1
        year = 2000 + unbcd(r[6]) + (100 if r[5] & 0x80 else 0)
        return int(dt.datetime(year, unbcd(r[5] & 0x7f), unbcd(r[4]), hour, unbcd(r[1]), unbcd(r[0]),
                               tzinfo=UTC).timestamp())
    except (TypeError, ValueError):
        return -1


def test(lib):
    r = random.Random(1)
    ask = lambda regs: lib.time(bytes(regs))
    out = (C.c_uint8 * 7)()
    days = [FIRST + 86400 * d + r.randrange(86400) for d in range((LAST - FIRST) // 86400)]
    for at in days + [FIRST, LAST - 1] + [FIRST + s for s in range(86400)]:
        d = dt.datetime.fromtimestamp(at, UTC)
        want = [bcd(d.second), bcd(d.minute), bcd(d.hour), d.isoweekday(), bcd(d.day),
                bcd(d.month) | (0x80 if d.year >= 2100 else 0), bcd(d.year % 100)]
        expect(f"registers of {d}", lib.registers(C.c_uint64(at), out) and list(out) == want)
        expect(f"time of {d}", ask(want) == at)
        half = want[:]
        half[2] = 0x40 | bcd(d.hour % 12 or 12) | (0x20 if d.hour >= 12 else 0)
        expect(f"12-hour time of {d}", ask(half) == at)
        half[r.choice(range(7))] = r.randrange(256)
        expect(f"registers {bytes(half).hex()}", ask(half) == should(half))
    for at in (0, FIRST - 1, LAST, 1 << 40, 1 << 63):
        expect(f"{at} refused", not lib.registers(C.c_uint64(at), out))
    for regs in ([0] * 7, [255] * 7):
        expect("nothing there", ask(regs) == -1)


def main():
    if "--one" in sys.argv:
        test(build(sys.argv[2]))
        print(f"{count} checks passed")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT]).returncode
    if "--mutants" in sys.argv:
        running = []
        for name, old, new in MUTANTS:
            work = tempfile.mkdtemp()
            for part in ("kernel/src", "tests/clock"):
                shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}", ignore=shutil.ignore_patterns("target"))
            text = open(f"{work}/{name}").read()
            assert text.count(old) == 1, old
            open(f"{work}/{name}", "w").write(text.replace(old, new))
            running.append((old, work, subprocess.Popen([sys.executable, __file__, "--one", work], text=True,
                                                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
        for old, work, process in running:
            said = process.communicate(timeout=300)[0].strip().splitlines()
            caught = process.returncode == 1 and said and said[-1].startswith("FAIL: ")
            bad |= not caught
            print(f"{'caught' if caught else 'MISSED'}: {old!r}: {said[-1] if said else ''}")
            shutil.rmtree(work)
    return bad


if __name__ == "__main__":
    sys.exit(main())
