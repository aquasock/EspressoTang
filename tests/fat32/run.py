#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare the kernel's FAT32 reader with Linux's on volumes Linux wrote.

    tests/fat32/run.py

Makes a volume in a file for each cluster size, mounts it through udisks, as a
file manager would, fills it, and unmounts it. Then the reader must find every
file with the right name, size, time and contents, and survive spoiled copies.
"""
import os
import random
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "target/x86_64-unknown-linux-gnu/release/fat32-test")
VOLUMES = [(1, 40, False), (8, 300, True), (64, 2200, True)]    # sectors a cluster, MB, partitioned


def udisks(*args):
    run = subprocess.run(["udisksctl", *args, "--no-user-interaction"], capture_output=True, text=True)
    if run.returncode:
        raise OSError(f"udisksctl {args[0]}: {run.stderr.strip()}")
    return run.stdout


def fnv(data):
    h = 0xcbf29ce484222325
    for b in data:
        h = (h ^ b) * 0x100000001b3 & 0xffffffffffffffff
    return h


def fill(top, cluster, rng):
    def put(path, size):
        with open(os.path.join(top, path), "wb") as f:
            f.write(rng.randbytes(size))

    for size in (0, 1, 511, 512, 513, cluster - 1, cluster, cluster + 1, 3 * cluster + 7):
        put(f"size{size}.bin", size)
    put("README.TXT", 100)
    put("lower.txt", 100)
    put("Mixed Case and spaces.text", 100)
    put("thirteen-char", 13)            # a long name that fills its entry
    put("n" * 255, 20)
    put("na\u00efve \u65e5\u672c \U0001f600.txt", 30)
    put(".hidden", 40)
    put("a.b.c.d", 50)
    os.makedirs(os.path.join(top, "deep/er/and/deeper"))
    put("deep/er/and/deeper/still.dat", 70000)
    os.mkdir(os.path.join(top, "empty"))
    os.mkdir(os.path.join(top, "many"))
    for i in range(400):
        put(f"many/file number {i:04}", i)
    for i in range(0, 400, 3):          # holes among the entries
        os.remove(os.path.join(top, f"many/file number {i:04}"))
    for i in range(0, 60, 2):
        put(f"many/Again {i}", 5)
    # Two files that grow in turns, and one put where others were, are in pieces.
    with open(os.path.join(top, "left"), "wb") as a, open(os.path.join(top, "right"), "wb") as b:
        for _ in range(40):
            for f in (a, b):
                f.write(rng.randbytes(cluster + rng.randrange(cluster)))
                f.flush()
                os.fsync(f.fileno())
    os.utime(os.path.join(top, "lower.txt"), (951827696, 951827696))    # 29 February 2000
    os.utime(os.path.join(top, "README.TXT"), (1751328000, 1751328000))


def tree(top):
    """What the reader should print, in any order. udisks has Linux keep UTC."""
    lines = set()
    for where, dirs, files in os.walk(top):
        for name in dirs + files:
            path = os.path.join(where, name)
            st = os.stat(path)
            shown = "/" + os.path.relpath(path, top)
            if name in dirs:
                lines.add(f"{shown}\tdir\t{int(st.st_mtime)}")
            else:
                with open(path, "rb") as f:
                    lines.add(f"{shown}\t{st.st_size}\t{int(st.st_mtime)}\t{fnv(f.read()):016x}")
    return lines


def make(out, spc, megabytes, partitioned):
    image = os.path.join(out, f"fat-{spc}.img")
    start = 2048 if partitioned else 0
    with open(image, "wb") as f:
        f.truncate(megabytes << 20)
        if partitioned:
            entry = bytes([0, 0, 0, 0, 0x0c, 0, 0, 0]) + start.to_bytes(4, "little")
            entry += ((megabytes << 11) - start).to_bytes(4, "little")
            f.seek(446)
            f.write(entry)
            f.seek(510)
            f.write(b"\x55\xaa")
    subprocess.run(["mkfs.fat", "-F", "32", "-s", str(spc), "-n", f"TEST{spc}", *(["--offset", str(start)] if start else []),
                    image, str(((megabytes << 11) - start) // 2)], check=True, capture_output=True)
    said = udisks("loop-setup", "-f", image, "-o", str(start * 512))
    loop = re.search(r"/dev/loop\d+", said)[0]
    try:
        for _ in range(50):             # a desktop may mount it first
            mounts = [m.split() for m in open("/proc/mounts") if m.startswith(loop + " ")]
            if mounts:
                break
            try:
                udisks("mount", "-b", loop)
            except OSError:
                time.sleep(0.1)
        top = mounts[0][1]
        fill(top, spc * 512, random.Random(spc))
        os.sync()
        expected = tree(top)
        udisks("unmount", "-b", loop)
    finally:
        udisks("loop-delete", "-b", loop)
    return image, expected


def judge(made):
    image, expected = made
    run = subprocess.run([TOOL, "tree", image], capture_output=True, text=True)
    got = set(run.stdout.splitlines())
    good = run.returncode == 0 and got == expected and len(expected) > 300
    print(f"{'ok  ' if good else 'BAD '} {os.path.basename(image)}: {len(got & expected)} of {len(expected)} files and directories; {run.stderr.strip()[-300:]}")
    for line in sorted(got ^ expected)[:10]:
        print("   ", "extra  " if line in got else "missing", line[:150])
    return good


def spoil(image):
    try:
        run = subprocess.run([TOOL, "damage", image, "150"], capture_output=True, text=True, timeout=300)
        good, said = run.returncode == 0, run.stdout.strip() or run.stderr[-500:]
    except subprocess.TimeoutExpired:
        good, said = False, "stuck"
    print(f"{'ok  ' if good else 'BAD '} {os.path.basename(image)}: {said}")
    return good


def main():
    subprocess.run([os.path.expanduser("~/.cargo/bin/cargo"), "build", "--release", "-q"], cwd=HERE, check=True)
    # In memory: they are mostly holes, and every write is waited for.
    with tempfile.TemporaryDirectory(dir="/dev/shm") as out, ThreadPoolExecutor() as pool:
        made = [*pool.map(lambda volume: make(out, *volume), VOLUMES)]
        good = [*pool.map(judge, made), *pool.map(spoil, [made[0][0], made[1][0]])]
    print("PASS" if all(good) else "FAIL")
    return not all(good)


if __name__ == "__main__":
    sys.exit(main())
