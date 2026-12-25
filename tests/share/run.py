#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test what /dev/share keeps of the console's output, and /dev/random's numbers.

    tests/share/run.py             against models of both in Python
    tests/share/run.py --mutants   show that planted bugs are caught
"""
import ctypes as C
import hashlib
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
RING, SEEDS = 256, 6
RING_RS, POOL_RS = "kernel/src/ring.rs", "kernel/src/random/pool.rs"
MUTANTS = [
    (RING_RS, "self.total - *place > N as u64", "self.total - *place >= N as u64"),
    (RING_RS, "self.total - *place > N as u64", "self.total - *place > N as u64 + 1"),
    (RING_RS, "until.saturating_sub(*place)", "self.total.saturating_sub(*place)"),
    (RING_RS, "place + 1)", "place)"),
    (RING_RS, "most.min(N)", "most"),
    (RING_RS, "if from == 0 {", "if false {"),
    (RING_RS, "*place = self.recent(N / 2);", "*place = self.total;"),
    (POOL_RS, "self.seeds >= SEEDS", "self.seeds + 1 >= SEEDS"),
    (POOL_RS, "seed != [0; 8] && ", ""),
    (POOL_RS, " && seed != self.last", ""),
    (POOL_RS, "[&self.state, &seed, &time.to_le_bytes()]", "[&seed, &seed, &time.to_le_bytes()]"),
    (POOL_RS, "&time.to_le_bytes()]", "&[]]"),
    (POOL_RS, "&(i as u64).to_le_bytes()", "&[]"),
    (POOL_RS, '        self.state = hash(b"next", [&self.state, &[], &[]]);\n', ""),
    (POOL_RS, 'hash(b"next"', 'hash(b"give"'),
    (POOL_RS, "if !self.ready() {", "if false {"),
]


class Failed(Exception):
    pass


def expect(what, good):
    if not good:
        raise Failed(what)
    expect.count += 1


expect.count = 0


def build(root):
    host = re.search(r"^host: (.+)$", subprocess.check_output(["rustc", "-vV"], text=True), re.M)[1]
    target = f"{root}/tests/share/target"
    subprocess.run(["cargo", "build", "--release", "--locked", "--quiet", "--target", host, "--target-dir", target],
                   check=True, cwd=f"{root}/tests/share")
    lib = C.CDLL(f"{target}/{host}/release/libends.so")
    lib.r_new.restype = lib.p_new.restype = C.c_void_p
    lib.r_recent.restype = C.c_uint64
    lib.r_read.restype = C.c_ssize_t
    lib.p_read.restype = C.c_bool
    return lib


def recent(said, most):
    start = max(0, len(said) - min(most, RING))
    if start == 0:
        return 0
    end = said.find(b"\n", start)
    return len(said) if end < 0 else end + 1


def ring(lib, rounds):
    r = random.Random(1)
    for _ in range(rounds):
        it, said = C.c_void_p(lib.r_new()), b""
        ends = r.choice([1, 20, 200])
        places = [C.c_uint64(0) for _ in range(3)]
        for _ in range(60):
            new = bytes(10 if r.randrange(ends) == 0 else r.randrange(32, 127)
                        for _ in range(r.choice([0, 1, 7, 100, RING - 1, RING, RING + 1, 700])))
            lib.r_write(it, new, C.c_size_t(len(new)))
            said += new
            for most in (0, 1, 100, RING, 1000):
                expect("where the last lines start", lib.r_recent(it, C.c_size_t(most)) == recent(said, most))
            for place in places[:r.randrange(4)]:
                was, size = place.value, r.choice([1, 50, 1000])
                until = r.choice([len(said), r.randrange(len(said) + 1)])
                out = C.create_string_buffer(size)
                n = lib.r_read(it, C.byref(place), C.c_uint64(until), out, C.c_size_t(size))
                if len(said) - was > RING:
                    expect("told that some is gone", n == -1 and place.value == recent(said, RING // 2))
                else:
                    want = said[was:max(was, until)][:size]
                    expect("what was said", n == len(want) and out.raw[:n] == want and place.value == was + n)


def pool(lib, rounds):
    r = random.Random(2)
    sha = lambda *parts: hashlib.sha256(b"".join(parts)).digest()
    word = lambda n: n.to_bytes(8, "little")
    for _ in range(rounds):
        it, state, seeds, last = C.c_void_p(lib.p_new()), bytes(32), 0, 0
        for _ in range(40):
            if r.randrange(2):
                seed, time = r.choice([0, last, r.randrange(1 << 64), r.randrange(1 << 64)]), r.randrange(1 << 64)
                lib.p_add(it, C.c_uint64(seed), C.c_uint64(time))
                state = sha(b"seed", state, word(seed), word(time))
                seeds += seed not in (0, last)
                last = seed
            size = r.choice([1, 31, 32, 33, 64, 256])
            out = C.create_string_buffer(size)
            good = lib.p_read(it, out, C.c_size_t(size))
            expect("only after enough seeds", good == (seeds >= SEEDS))
            if good:
                want = b"".join(sha(b"give", state, word(i)) for i in range(8))[:size]
                state = sha(b"next", state)
                expect("its numbers", out.raw == want)
            else:
                expect("nothing before", out.raw == bytes(size))


def main():
    if "--one" in sys.argv:
        try:
            lib = build(sys.argv[2])
            ring(lib, 200)
            pool(lib, 200)
        except Failed as error:
            print(f"FAIL: {error}")
            return 1
        print(f"{expect.count} checks passed")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT]).returncode
    if "--mutants" in sys.argv:
        running = []
        for name, old, new in MUTANTS:
            work = tempfile.mkdtemp()
            for part in ("kernel/src", "tests/share"):
                shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}", ignore=shutil.ignore_patterns("target"))
            text = open(f"{work}/{name}").read()
            assert text.count(old) == 1, old
            open(f"{work}/{name}", "w").write(text.replace(old, new))
            running.append((old, work, subprocess.Popen([sys.executable, __file__, "--one", work], text=True,
                                                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
        for old, work, process in running:
            said = process.communicate(timeout=300)[0].strip().splitlines()
            # A build that fails is no bug found.
            caught = bool(said) and said[-1].startswith("FAIL")
            print(f"{'caught' if caught else 'MISSED'}: {old.strip()}  ({said[-1][:70] if said else ''})")
            bad += not caught
            shutil.rmtree(work)
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
