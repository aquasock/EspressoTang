#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare the kernel's FAT32 code with Linux's.

    tests/fat32/run.py

Makes a volume in a file for each cluster size, mounts it through udisks, as a
file manager would, fills it, and unmounts it. Then the reader must find every
file with the right name, size, time and contents, and survive spoiled copies.

Then the kernel's code changes them at random, with the power going at times
(work.rs), and fsck.fat and Linux judge what it leaves.

    tests/fat32/run.py --mutants    show that planted bugs are caught
"""
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "target/x86_64-unknown-linux-gnu/release/fat32-test")
CARGO = os.path.expanduser("~/.cargo/bin/cargo")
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


def mounted(image, start, use):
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
        result = use(mounts[0][1].replace("\\040", " "))
        udisks("unmount", "-b", loop)
        return result
    finally:
        udisks("loop-delete", "-b", loop)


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

    def use(top):
        fill(top, spc * 512, random.Random(spc))
        os.sync()
        return tree(top)

    expected = mounted(image, start, use)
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


def work(job):
    """Random changes; what they leave must be sound, and the same to Linux."""
    image, seed, steps, start = job
    out = f"{image}.{seed}"
    said = ""
    try:
        run = subprocess.run([TOOL, "work", image, str(seed), str(steps), out, *(["full"] if seed == 1 else [])],
                             capture_output=True, text=True, timeout=300)
        said = run.stderr.strip()[-600:]
        good = run.returncode == 0
        if good:
            volume = out
            if start:                   # fsck.fat takes no offset
                volume = out + ".part"
                subprocess.run(["dd", f"if={out}", f"of={volume}", "bs=1M", f"skip={start // 2048}", "conv=sparse"],
                               check=True, capture_output=True)
            check = subprocess.run(["fsck.fat", "-n", volume], capture_output=True, text=True)
            lines = check.stdout.strip().splitlines()
            if check.returncode or len(lines) != 2:
                good, said = False, check.stdout[-600:]
            if start:
                os.remove(volume)
        if good:
            read = subprocess.run([TOOL, "tree", out], capture_output=True, text=True)
            theirs = mounted(out, start, tree)
            if set(read.stdout.splitlines()) != theirs:
                good, said = False, f"Linux sees {sorted(theirs ^ set(read.stdout.splitlines()))[:4]}"
    except subprocess.TimeoutExpired:
        good, said = False, "stuck"
    finally:
        if os.path.exists(out):
            os.remove(out)
    print(f"{'ok  ' if good else 'BAD '} {os.path.basename(image)} seed {seed}: {said}", flush=True)
    return good


def fail(job):
    image, seed = job
    run = subprocess.run([TOOL, "fail", image, str(seed)], capture_output=True, text=True, timeout=120)
    if run.returncode:
        print(f"BAD  seed {seed}, a card that stops taking writes: {run.stderr[-500:]}")
    return run.returncode == 0


def find(image):
    run = subprocess.run([TOOL, "find", image], capture_output=True, text=True, timeout=120)
    print(f"{'BAD ' if run.returncode else 'ok  '} {os.path.basename(image)}: {(run.stdout or run.stderr).strip()[-500:]}")
    return run.returncode == 0


MUTANTS = {
    "a search that knows an old place": ("searches.retain(|(of, _)| *of == generation);", ""),
    "a search that does not go round": ("for end in [MOST_ENTRIES, from]", "for end in [MOST_ENTRIES]"),
    "a search always from the start": ("scan.slot = found.as_ref().map_or(from, |found| found.run);", "scan.slot = 0;"),
    "an entry before its FAT": ("        self.save_fat()?;\n        let (dir, slot) = file.home;", "        let (dir, slot) = file.home;"),
    "a cluster freed too early": ("        volume.erase(dir, &found)?;\n        volume.files.lock().remove(&(dir, found.slot));\n",
                                  "        if found.cluster() != 0 { volume.free(found.cluster())?; volume.save_fat()?; }\n"
                                  "        volume.erase(dir, &found)?;\n        if true { return Ok(()); }\n"),
    "a rename that removes first": ("        volume.save_fat()?;\n        let slot = match replaced {",
                                    "        volume.save_fat()?;\n        volume.erase(dir, &from)?;\n        let slot = match replaced {"),
    "a file open twice as two": ("        if let Some(node) = volume.in_use(home) {\n            return node;\n        }\n", ""),
    "a wrong long name": ("chain([0]).chain([0xffff; 13])", "chain([0xffff; 13])"),
    "an entry before its data": ("            self.save_data(file)?;\n            self.save_entry(file)?;",
                                 "            self.save_entry(file)?;\n            self.save_data(file)?;"),
    "free clusters miscounted": ("free.saturating_sub(1)", "free.saturating_sub(0)"),
    "places one sector off": ("places.push((sector, n.div_ceil(SECTOR) as u32));", "places.push((sector + 1, n.div_ceil(SECTOR) as u32));"),
    "never called clean": ("s[STATE] &= !1", "s[STATE] &= !0"),
}


def mutant(name):
    before, after = MUTANTS[name]
    with tempfile.TemporaryDirectory(dir="/dev/shm") as top:
        here = os.path.join(top, "tests/fat32")
        shutil.copytree(HERE, here, ignore=shutil.ignore_patterns("target"))    # built anew
        shutil.copytree(os.path.join(HERE, "../../kernel/src"), os.path.join(top, "kernel/src"))
        path = os.path.join(top, "kernel/src/fs/fat32.rs")
        with open(path) as f:
            source = f.read()
        assert source.count(before) == 1, name
        with open(path, "w") as f:
            f.write(source.replace(before, after))
        subprocess.run([CARGO, "build", "--release", "-q"], cwd=here, check=True, capture_output=True)
        tool = os.path.join(here, os.path.relpath(TOOL, HERE))
        image, out = os.path.join(top, "image"), os.path.join(top, "out")
        with open(image, "wb") as f:
            f.truncate(40 << 20)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", image], check=True, capture_output=True)
        why = None
        run = subprocess.run([tool, "find", image], capture_output=True, text=True, timeout=120)
        if run.returncode:
            why = re.sub(r"\s+", " ", run.stderr)[-160:]
        for seed in () if why else range(2, 8):
            run = subprocess.run([tool, "work", image, str(seed), "300", out], capture_output=True, text=True, timeout=120)
            if run.returncode:
                why = re.sub(r"\s+", " ", run.stderr)[-160:]
                break
            check = subprocess.run(["fsck.fat", "-n", out], capture_output=True, text=True)
            if check.returncode or len(check.stdout.strip().splitlines()) != 2:
                why = "fsck.fat: " + re.sub(r"\s+", " ", check.stdout)[-140:]
                break
            read = subprocess.run([tool, "tree", out], capture_output=True, text=True)
            if read.returncode:
                why = re.sub(r"\s+", " ", read.stderr)[-160:]
                break
        print(f"{'ok  ' if why else 'BAD '} mutant, {name}: {why or 'not caught'}", flush=True)
        return why is not None


def main():
    if sys.argv[1:] == ["--mutants"]:
        with ThreadPoolExecutor(4) as pool:
            good = [*pool.map(mutant, MUTANTS)]
        print("PASS" if all(good) else "FAIL")
        return not all(good)
    subprocess.run([CARGO, "build", "--release", "-q"], cwd=HERE, check=True)
    # In memory: they are mostly holes, and every write is waited for.
    with tempfile.TemporaryDirectory(dir="/dev/shm") as out, ThreadPoolExecutor(6) as pool:
        made = [*pool.map(lambda volume: make(out, *volume), VOLUMES)]
        images = [image for image, _ in made]
        jobs = [(images[0], seed, 1500, 0) for seed in (1, 2, 3)] + [(images[1], seed, 1500, 2048) for seed in (1, 2)]
        done = [pool.map(judge, made), pool.map(spoil, images[:2]), pool.map(find, images[:2]), pool.map(work, jobs),
                pool.map(fail, [(images[0], seed) for seed in range(1, 13)])]
        good = [ok for part in done for ok in part]
        # The largest alone: it is all held in memory.
        good.append(work((images[2], 5, 300, 2048)))
    print("PASS" if all(good) else "FAIL")
    return not all(good)


if __name__ == "__main__":
    sys.exit(main())
