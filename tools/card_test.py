#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test /sd from the board's shell, with the test files on the card.

    tools/card_test.py [--kernel ELF]

Loads the kernel first, so that its mounting of the card is seen, and again
after writing. Writes only in /sd/test/written, which it empties first and
leaves for a PC to check:

    fsck.fat -n /dev/sdX1; cd .../test/written; sha256sum -c SUMS
"""
import argparse
import hashlib
import re
import struct
import sys
import time

import one_wire
from sd_probe import pattern_sector
from sd_test import Card


def lost(ser):
    """How many clusters the FAT has in use that no file or directory has."""
    card = Card(one_wire.Shell(ser))
    boot = card.sector(0)
    start = 0 if boot[82:90] == b"FAT32   " else struct.unpack_from("<I", boot, 454)[0]
    boot = card.sector(start)
    each, reserved, fats = struct.unpack_from("<BHB", boot, 13)
    fat_size, = struct.unpack_from("<I", boot, 36)
    root, info = struct.unpack_from("<IH", boot, 44)
    hint, = struct.unpack_from("<I", card.sector(start + info), 492)
    # Clusters are given out in order, so those in use are below the next.
    fat = b"".join(card.sector(start + reserved + i) for i in range(hint // 128 + 1))
    link = [n & 0x0fffffff for n, in struct.iter_unpack("<I", fat)]
    owned, directories = set(), [root]

    def chain(cluster):
        while 2 <= cluster < 0x0ffffff8:
            if cluster in owned:
                raise OSError(f"cluster {cluster} is in two chains")
            owned.add(cluster)
            yield cluster
            cluster = link[cluster]

    def entries(directory):
        for cluster in list(chain(directory)):
            for i in range(each):
                sector = card.sector(start + reserved + fats * fat_size + (cluster - 2) * each + i)
                for e in (sector[at:at + 32] for at in range(0, 512, 32)):
                    if e[0] == 0:
                        return
                    yield e

    while directories:
        for e in entries(directories.pop()):
            if e[0] not in b"\xe5." and not e[11] & 0x08:
                high, low = struct.unpack_from("<H4xH", e, 20)
                if e[11] & 0x10:
                    directories.append(high << 16 | low)
                else:
                    list(chain(high << 16 | low))
    return sum(n != 0 for n in link[2:]) - len(owned)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel", default="target/riscv32imc-unknown-none-elf/release/espressotang")
    args = parser.parse_args()
    if one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    results = []
    with one_wire.open_port(timeout=0.05) as ser:
        sh = one_wire.Shell(ser)
        ser.write(b"\x15\r")
        sh.wait(one_wire.PROMPT, 5)

        def expect(command, good, output="", seconds=20):
            """`good`: whether it should succeed. `output`: a pattern in it."""
            status, text = sh.run(command, seconds)
            ok = (status == 0) == good and re.search(output, text.replace("\r\n", "\n"))
            results.append((command, bool(ok), f"status {status}: {text[-200:]!r}"))
            return text

        lost_before = lost(ser)
        whole = hashlib.sha256(b"".join(map(pattern_sector, range(16384)))).hexdigest()
        expect("grep sd /proc/mounts", True, "fat32 /sd fat32 rw")
        expect("ls /", True, r"\bsd\b")
        expect("ls -l /sd /sd/test", True, r"8388608[^\n]*pattern\.bin")
        expect("cat /sd/test/hello.txt", True, "Hello from the SD card")
        expect("cat /sd/TEST/HELLO.TXT", True, "Hello from the SD card")
        expect("stat /sd/test/pattern.bin", True, "8388608")
        expect("echo abc | sha256sum", True, hashlib.sha256(b"abc\n").hexdigest())
        for _ in range(2):
            expect("sha256sum /sd/test/pattern.bin", True, whole, 30)
        expect("cat /sd/test/pattern.bin | sha256sum", True, whole, 30)
        expect("cp /sd/test/pattern.bin /tmp/p; sha256sum /tmp/p", True, whole, 30)
        expect("head -n 1 /sd/test/pattern.bin", True, "ESPTANG sector 00000000")
        # Two readers at once.
        def beside(first, second, seconds=40):
            """`first` in the background: the time each took alone may not add up."""
            sh.run(f"{first} &")
            running = sh.run("ps")[1]
            status, text = sh.run(second, seconds)
            overlap = first.split()[0] in running
            end = time.monotonic() + seconds
            while re.search(rf"\b{first.split()[0]}\b", sh.run("ps")[1]) and time.monotonic() < end:
                time.sleep(0.2)
            results.append((f"{first} & {second}", overlap and status == 0, f"together {overlap}, status {status}"))
            return text

        text = beside("sha256sum /sd/test/pattern.bin > /tmp/1", "sha256sum /sd/test/pattern.bin")
        results.append(("both right", whole in text, text[-200:]))
        expect("cat /tmp/1", True, whole)

        for command in ("cat /sd/none", "cat /sd/test", "cat /sd/test/hello.txt/x", "echo x > '/sd/a:b'",
                        "rm /sd/none", "rmdir /sd/test", "mkdir /sd/test", "mv /sd/none /sd/other"):
            expect(command, False)

        w = "/sd/test/written"
        sh.run(f"rm -r {w}")
        expect(f"mkdir {w}", True)
        expect(f"cd {w}", True)
        expect("echo one > small.txt; echo two >> small.txt; cat small.txt", True, "one\ntwo")
        expect("echo x > small.txt; echo three >> SMALL.TXT; cat small.txt", True, "x\nthree")
        expect("echo long > 'A long name, with spaces.text'; ls", True, r"A long name, with spaces\.text")
        expect("touch empty; wc -c empty", True, r"\b0 empty")
        start = time.monotonic()
        expect("cp /sd/test/pattern.bin copy.bin", True, "", 40)
        took = time.monotonic() - start
        expect("sha256sum copy.bin", True, whole, 30)
        start = time.monotonic()
        expect("cp /tmp/p ram.bin", True, "", 40)
        from_ram = time.monotonic() - start
        expect("sha256sum ram.bin; rm ram.bin /tmp/p", True, whole, 30)
        expect("seq 1 100000 > numbers; wc numbers", True, r"100000\s+100000\s+588895")
        # Two writers at once.
        beside("seq 1 50000 > left", "seq 50001 100000 > right")
        expect("cat left right | sha256sum; sha256sum numbers", True, r"(\w{64})  -\n\1  numbers")
        expect("rm left; mv right moved; mv moved small.txt; head -n 1 small.txt; ls", True, "50001")
        expect("ls right", False)
        expect("mkdir sub; cp small.txt sub/inner; rmdir sub", False, "not empty")
        expect("mv sub renamed; cat renamed/inner | wc -l", True, "50000")
        expect("cp /bin/ls ls; ./ls renamed", True, "inner")
        expect("mkdir many", True)
        for i in range(1, 10):
            expect(f"echo {i} > many/file-number-{i}", True)
        expect("cat many/file-number-7; ls many | wc -l", True, r"7\n\s*9")
        expect("rm -r many; ls many", False)
        expect("misbehave replace replaced; cat replaced; rm replaced", True, "kept")
        # The shell takes its output back at once: many short commands, each
        # perhaps ended by then.
        for i in range(4):
            sh.run("; ".join(f"echo {i}{j} >> short" for j in range(10)), 20)
        expect("wc short; rm short", True, r"40\s+40\s+120 short")
        names = "small.txt 'A long name, with spaces.text' empty copy.bin numbers renamed/inner ls"
        sums = expect(f"sha256sum {names} > SUMS; cat SUMS", True, whole, 30)
        expect("cd /; sync", True)
    # Nothing but the card keeps what was written.
    if one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    with one_wire.open_port(timeout=0.05) as ser:
        sh = one_wire.Shell(ser)
        ser.write(b"\x15\r")
        sh.wait(one_wire.PROMPT, 5)
        status, text = sh.run(f"cd {w}; sha256sum {names}", 30)
        lines = lambda t: re.findall(r"[0-9a-f]{64}  .+", t.replace("\r", ""))
        results.append(("the same after a restart", lines(text) == lines(sums) and len(lines(sums)) == 7, text[-300:]))
        sh.run("cd /")
        lost_after = lost(ser)
        results.append((f"clusters without a file: {lost_before} before, {lost_after} after",
                        lost_after == lost_before, ""))
    print("\n")
    for command, ok, detail in results:
        print("ok  " if ok else "BAD ", command, "" if ok else detail)
    good = sum(ok for _, ok, _ in results)
    print(f"8 MiB copied on the card in {took:.1f} s, from memory in {from_ram:.1f} s")
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
