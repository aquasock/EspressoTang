#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the kernel's SD card driver against the test card, from its shell.

    tools/sd_test.py [--kernel ELF] [--read-only]

The kernel reads sectors; this walks the FAT32 volume with them, checks
/test/pattern.bin, whose contents it can compute, and then has the kernel
overwrite free sectors near the volume's end, check them and put them back.
"""
import argparse
import re
import struct
import sys
import zlib

import one_wire
from sd_probe import Fat32, pattern_sector


class Card:
    """What Fat32 needs, from the running kernel."""

    def __init__(self, shell):
        self.shell = shell

    def ask(self, what, seconds=30):
        # The answer may come before or after the shell's next prompt.
        self.shell.ser.write(f"echo sd {what} > /dev/ktest\r".encode())
        while True:
            line = self.shell.wait(rb"sd: [^\n]*\n", seconds).split("sd: ", 1)[1].strip()
            if not line.startswith("CMD"):
                break
        if line.startswith("failed"):
            raise OSError(f"sd {what}: {line}")
        return line

    def sector(self, number):
        data = bytes.fromhex(self.ask(f"dump {number}").removeprefix("data "))
        if len(data) != 512:
            raise OSError(f"sector {number}: {len(data)} bytes arrived")
        return data


def main():
    one_wire.usb_only("it reads the card a sector at a time")
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel", default="target/riscv32imc-unknown-none-elf/release/espressotang")
    parser.add_argument("--read-only", action="store_true")
    args = parser.parse_args()
    load = one_wire.loader()
    bad = []

    def check(what, good):
        print(f"\n{'ok  ' if good else 'BAD '} {what}")
        if not good:
            bad.append(what)

    with one_wire.open_port(timeout=0.05) as ser:
        board = load.Board(ser)
        base, image, entry = load.read_image(args.kernel)
        try:
            board.wait_line(b"TinyVCMI LOAD", 2.0, echo=False)
        except load.LoadError:
            ser.write(b"\x1c\x1c\x1c")
            board.wait_line(b"TinyVCMI LOAD", 5.0, echo=False)
        load.load(board, base, image, entry, 5)
        shell = one_wire.Shell(ser)
        shell.wait(one_wire.PROMPT, 30)
        try:
            card = Card(shell)
            card.ask("start")
            fs = Fat32(card)
            cluster, size = fs.find(b"TEST       ", b"HELLO   TXT")
            hello = card.sector(next(fs.chain(cluster)))[:size]
            print(f"\n/test/hello.txt: {hello!r}")
            cluster, size = fs.find(b"TEST       ", b"PATTERN BIN")
            sectors = list(fs.chain(cluster))[:size // 512]
            pattern = [pattern_sector(i) for i in range(len(sectors))]
            check("sector 5000 of pattern.bin", card.sector(sectors[5000]) == pattern[5000])
            # Read each unbroken run of the file, twice.
            starts = [i for i in range(len(sectors)) if i == 0 or sectors[i] != sectors[i - 1] + 1]
            for again in range(2):
                for a, b in zip(starts, starts[1:] + [len(sectors)]):
                    took, crc = re.fullmatch(r"read \d+ in (\d+) us, crc (\w+)",
                                             card.ask(f"read {sectors[a]} {b - a}")).groups()
                    rate = (b - a) * 512 / int(took)
                    check(f"{b - a} sectors from {sectors[a]}, {rate:.1f} MB/s",
                          int(crc, 16) == zlib.crc32(b"".join(pattern[a:b])))
            if not args.read_only:
                # Sectors of clusters the FAT says are free.
                count, want = 2048, 2048 // fs.per_cluster + 1
                last = (fs.data - fs.fat) // struct.unpack_from("<B", card.sector(fs.start), 16)[0] * 128
                total, = struct.unpack_from("<I", card.sector(fs.start), 32)
                last = min(last, (total - (fs.data - fs.start)) // fs.per_cluster + 2)
                first = (last - 256) // 128 * 128
                entries = b"".join(card.sector(fs.fat + first // 128 + i) for i in range(-(-want // 128)))
                check(f"clusters {first} to {first + want} are free", not any(entries[:want * 4]))
                if bad:
                    raise OSError("not writing")
                at = fs.data + (first - 2) * fs.per_cluster
                for amount in (1, 16, 17, count):
                    line = card.ask(f"scratch {at} {amount}", 60)
                    took = int(re.search(r"in (\d+) us", line)[1])
                    check(f"{amount} sectors written at {at}, {amount * 512 / took:.1f} MB/s",
                          "us, 0 wrong, 0 not restored" in line)
                check("the volume is still there", Fat32(card).find(b"TEST       ", b"HELLO   TXT")[1] == len(hello))
        except (OSError, load.LoadError, AttributeError) as error:
            check(f"stopped: {error}", False)
    print("\nFAIL" if bad else "\nPASS")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
