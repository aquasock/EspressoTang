#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test on the PC how the boot ROM finds and loads the kernel on a card.

    tests/boot/run.py

Needs gcc and dosfstools. The volumes are made by mkfs.fat and, once filled,
checked by fsck.fat; the damaged ones must start the right kernel or none.
"""
import concurrent.futures
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "build/boot-test")
BOOT = os.path.join(ROOT, "fpga/core/boot")
BASE = 0x40000000


def build():
    shutil.rmtree(OUT, ignore_errors=True)
    os.makedirs(OUT)
    for name in ("card.c", "card.h", "load.c", "load.h", "uart.h"):
        shutil.copy(os.path.join(BOOT, name), OUT)
    text = open(os.path.join(BOOT, "tinyvcmi.h")).read()
    keep = re.findall(r"^#define TV_(?:LOAD|DDR3|BRAM|CORE)_\w+ .*$", text, re.M)
    keep += re.findall(r"^#define TV_UART_RX_\w+ .*$", text, re.M)
    keep = [re.sub(r"/\*.*", "", line) for line in keep]
    with open(os.path.join(OUT, "tinyvcmi.h"), "w") as f:
        f.write("#pragma once\n#include <stdint.h>\n" + "\n".join(keep) + """
extern volatile uint32_t uart_rx, uart_status;
#define TV_UART_RX uart_rx
#define TV_UART_STATUS uart_status
uint32_t tv_cycles(void);
void tv_dcache_wbinval(void);
""")
    subprocess.run(["gcc", "-O1", "-g", "-Wall", "-Wextra", "-fsanitize=undefined,address",
                    "-fno-sanitize-recover=all", "-I", OUT, "-o", OUT + "/host",
                    os.path.join(ROOT, "tests/boot/host.c"), OUT + "/card.c", OUT + "/load.c"], check=True)


def kernel(size, seed, base=BASE, entry=None, length=None):
    body = random.Random(seed).randbytes(size)
    head = struct.pack("<4s4I", b"ETK1", base, size if length is None else length,
                       base if entry is None else entry, zlib.crc32(body))
    return (head + struct.pack("<I", zlib.crc32(head))).ljust(512, b"\0") + body


def volume(name, files, partition=True, mib=40, cluster=1, holes=False):
    """An image with these files, each in pieces if `holes`."""
    path = os.path.join(OUT, name)
    start = 2048 if partition else 0
    size = mib * 2048
    fs = path + ".fs"
    with open(fs, "wb") as f:
        f.truncate(size * 512)
    subprocess.run(["mkfs.fat", "-F", "32", "-s", str(cluster), "-h", str(start), fs],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    # The files, straight into the volume: with holes, every other cluster and
    # the links backwards, so no two clusters follow each other.
    image = bytearray(open(fs, "rb").read())
    reserved, fats, fat_size, root = (struct.unpack_from(f, image, at)[0] for f, at in
                                      (("<H", 14), ("B", 16), ("<I", 36), ("<I", 44)))
    unit, data_at = cluster * 512, (reserved + fats * fat_size) * 512
    free = 3
    for slot, (file, data) in enumerate(files):
        count = -(-len(data) // unit)
        chain = list(range(free, free + count * (2 if holes else 1), 2 if holes else 1))
        free += 2 * count + 2
        if holes:
            chain.reverse()
        for n, at in enumerate(chain):
            piece = data[n * unit:(n + 1) * unit]
            begin = data_at + (at - 2) * unit
            image[begin:begin + len(piece)] = piece
            link = chain[n + 1] if n + 1 < count else 0x0FFFFFFF
            for copy in range(fats):
                struct.pack_into("<I", image, (reserved + copy * fat_size) * 512 + 4 * at, link)
        base, extension = file.upper().split(".")
        first = chain[0] if chain else 0
        # A deleted entry first, as an edited directory has.
        entry = struct.pack("<11sB8xHHHHI", f"{base:8}{extension:3}".encode(), 0x20, first >> 16, 0, 0,
                            first & 0xFFFF, len(data))
        at = data_at + (root - 2) * unit + 64 * slot
        image[at:at + 64] = b"\xe5" + entry[1:] + entry
    struct.pack_into("<I", image, 512 + 488, 0xFFFFFFFF)     # free clusters: not known
    with open(fs, "wb") as f:
        f.write(image)
    check = subprocess.run(["fsck.fat", "-n", fs], capture_output=True, text=True)
    if check.returncode:
        sys.exit(f"FAIL: the test's own volume {name} is wrong: {check.stdout}")
    with open(fs, "rb") as f:
        data = f.read()
    os.unlink(fs)
    mbr = bytearray(start * 512)
    if partition:
        mbr[446:462] = struct.pack("<BBBBBBBBII", 0, 0, 0, 0, 0x0C, 0, 0, 0, start, size)
        mbr[510:512] = b"\x55\xaa"
    with open(path, "wb") as f:
        f.write(mbr + data)
    return path


def host(*paths):
    done = subprocess.run([OUT + "/host", *paths], capture_output=True, text=True,
                          env={**os.environ, "ASAN_OPTIONS": "detect_leaks=0"})
    if done.returncode:
        sys.exit(f"FAIL: the loader stopped on {paths}:\n{done.stdout[-600:]}{done.stderr[-3000:]}")
    # What it said for each image, its entry and the first word loaded.
    return [(said, int(entry, 16), int(first, 16)) for said, entry, first in
            re.findall(r"(.*?)entry (\w+) first (\w+) reads \d+\n", done.stdout, re.S)]


def main():
    build()
    good, old = kernel(670_004, 1), kernel(120_000, 2)
    word = lambda file: struct.unpack_from("<I", file, 512)[0]
    spoiled = bytearray(good)
    spoiled[300_000] ^= 4
    header = bytearray(good)
    header[9] ^= 1
    checks = [      # what, volume, the kernel expected, what must be said
        ("a partition", volume("a", [("kernel.bin", good)]), good, "loading kernel.bin"),
        ("no partition", volume("b", [("kernel.bin", good)], partition=False), good, ""),
        ("32 KiB clusters", volume("c", [("kernel.bin", good)], mib=2200, cluster=64), good, ""),
        ("in pieces", volume("d", [("kernel.bin", good)], holes=True, cluster=4, mib=140), good, ""),
        ("one word", volume("e", [("kernel.bin", kernel(4, 3))]), kernel(4, 3), ""),
        ("whole sectors", volume("f", [("kernel.bin", kernel(1024, 4))]), kernel(1024, 4), ""),
        ("only the old one", volume("g", [("kernel.old", old)]), old, "no kernel.bin"),
        ("both", volume("h", [("kernel.old", old), ("kernel.bin", good)]), good, ""),
        ("a wrong bit", volume("i", [("kernel.bin", bytes(spoiled)), ("kernel.old", old)]), old, "wrong checksum"),
        ("a wrong header", volume("j", [("kernel.bin", bytes(header)), ("kernel.old", old)]), old, "no kernel in it"),
        ("cut short", volume("k", [("kernel.bin", good[:300_000]), ("kernel.old", old)]), old, "cut short"),
        ("empty", volume("l", [("kernel.bin", b"")]), None, "no kernel in it"),
        ("another file", volume("m", [("kernel.bin", bytes(9000))]), None, "no kernel in it"),
        ("below the DDR3", volume("n", [("kernel.bin", kernel(4096, 5, base=0x3FFFF000))]), None, "another place"),
        ("into the ROM's RAM", volume("o", [("kernel.bin", kernel(8192, 5, base=0x7FFEF000))]), None, "another place"),
        ("an entry outside", volume("p", [("kernel.bin", kernel(4096, 5, entry=BASE + 4096))]), None, "another place"),
        ("4 GB long", volume("q", [("kernel.bin", kernel(4096, 5, length=0xFFFFF000))]), None, "another place"),
        ("no kernel", volume("r", [("hello.txt", b"hello")]), None, "no kernel.old"),
        ("an empty card", OUT + "/zeros", None, "no partition table"),
        ("no card", OUT + "/none", None, "does not answer"),
    ]
    open(OUT + "/zeros", "wb").write(bytes(1 << 20))
    open(OUT + "/none", "wb").close()
    bad = 0
    for what, path, want, says in checks:
        [(said, entry, first)] = host(path)
        ok = says in said and (entry == 0 if want is None else entry == BASE and first == word(want))
        bad += not ok
        print("ok  " if ok else "BAD ", what, "" if ok else (said, hex(entry), hex(first)))
        if os.path.getsize(path) > 200 << 20:
            os.unlink(path)

    # Damage where it counts: the boot sector, the FAT, the directory, the header.
    small = volume("s", [("kernel.old", old), ("kernel.bin", kernel(60_000, 6))], mib=34)
    sound = open(small, "rb").read()
    fat_size = struct.unpack_from("<I", sound, 2048 * 512 + 36)[0]
    fat = 2048 * 512 + 32 * 512
    root = fat + 2 * fat_size * 512
    starts = {0: 0, word(old): 0, word(kernel(60_000, 6)): 0}
    rounds, batch = 3000, 100

    def damaged(number):
        r, data = random.Random(number), bytearray(sound)
        paths = []
        for i in range(batch):
            undo = []
            for _ in range(r.randint(1, 4)):
                at = r.choice([446 + r.randrange(66), 2048 * 512 + r.randrange(96), fat + r.randrange(1600),
                               root + r.randrange(160), root + 512 + r.randrange(24)])
                undo.append((at, data[at]))
                data[at] = r.choice([0, 255, r.randrange(256), data[at] ^ 1 << r.randrange(8)])
            path = f"{OUT}/x{number}-{i}"
            # The rest is never reached in a sound volume, so leave it out.
            with open(path, "wb") as f:
                f.write(data[:root + 512 * 1200])
                f.truncate(len(data))
            for at, value in reversed(undo):
                data[at] = value
            paths.append(path)
        results = host(*paths)
        for path in paths:
            os.unlink(path)
        return results

    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for results in pool.map(damaged, range(rounds // batch)):
            for said, entry, first in results:
                if entry and first not in starts:
                    bad += 1
                    print("BAD  a damaged kernel starts:", said)
                starts[first if entry else 0] = starts.get(first if entry else 0, 0) + 1
    print(f"{rounds} damaged cards: kernel.bin {starts[word(kernel(60_000, 6))]}, kernel.old {starts[word(old)]}, "
          f"none {starts[0]}; never a damaged one")
    shutil.rmtree(OUT)
    print("FAIL" if bad else "PASS")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
