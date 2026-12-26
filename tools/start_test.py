#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test how the board starts by itself: tools/start_test.py <core.fs>

Loads the core five times, about two minutes, with the kernel on the card
good, damaged and missing. Run `make install` first; the card's kernel files
are put back.
"""
import re
import subprocess
import sys
import time

import one_wire

ELF = "target/riscv32imc-unknown-none-elf/release/espressotang"
KEEP = "/sd/test/kernels"


def main():
    one_wire.usb_only("it loads the FPGA")
    core = sys.argv[1]
    results = []

    def check(what, ok, detail=""):
        results.append((what, bool(ok), detail))

    def load(what, wanted, unwanted="BAD ", hold=False):
        start = time.monotonic()
        done = subprocess.run(["bash", "tools/load_core.sh", *(["--hold"] if hold else []), core],
                              capture_output=True, text=True, timeout=90)
        text = done.stdout[done.stdout.rfind("TinyVCMI AE350 boot"):]
        print(f"--- {what}, {time.monotonic() - start:.0f} s\n{text}")
        ok = done.returncode == 0 and re.search(wanted, text, re.S) and not re.search(unwanted, text)
        check(what, ok, text[-500:] + done.stderr[-300:])

    def shell(*commands):
        """On the kernel that is running, which nobody loaded from here."""
        with one_wire.open_port(timeout=0.05) as ser:
            sh = one_wire.Shell(ser)
            time.sleep(2)
            ser.write(b"\x03\r")        # the launcher may be there first
            sh.wait(one_wire.PROMPT, 10)
            return [sh.run(command) for command in commands]

    def from_pc(*commands):
        runs = [part for command in commands for part in ("--run", command)]
        return one_wire.boot([ELF, *runs, "--run", "sync"]) == 0

    kernel, old = "loading kernel.bin.*RUN 40000000", "loading kernel.old.*RUN 40000000"
    load("the card's kernel", kernel)
    answers = shell("cat /etc/hostname", "sha256sum /dev/kernel /sd/kernel.bin", f"mkdir {KEEP}",
                    f"cp /sd/kernel.bin {KEEP}/bin", "cp /sd/kernel.bin /sd/kernel.old", "sync")
    check("its shell works", answers[0][0] == 0)
    sums = re.findall(r"[0-9a-f]{64}", answers[1][1])
    check("it is the file", len(sums) == 2 and sums[0] == sums[1], sums)
    check("a copy is kept", answers[3][0] == 0 and answers[4][0] == 0 and answers[5][0] == 0)

    # Back in the ROM after a kernel ran: it must stay there.
    with one_wire.open_port(timeout=0.05) as ser:
        ser.write(one_wire.CLAIM)
        end, text = time.monotonic() + 6, b""
        while time.monotonic() < end:
            text += ser.read(4096)
    check("no start after Ctrl-\\", text.count(b"TinyVCMI LOAD") >= 4 and b"RUN" not in text, text[-300:])

    load("held for the PC", "LOAD", "RUN|card:", hold=True)
    check("another file in its place", from_pc("cp /bin/sh /sd/kernel.bin"))
    load("the old kernel instead", "no kernel in it.*" + old)
    check("no files", from_pc("rm /sd/kernel.bin /sd/kernel.old"))
    load("no kernel on the card", "no kernel.bin.*no kernel.old.*LOAD", "RUN")
    check("the PC can still load", from_pc(f"cp {KEEP}/bin /sd/kernel.bin", f"rm -r {KEEP}"))
    load("the card's kernel again", kernel)
    check("and it works", shell("ls /sd")[0][0] == 0)

    print()
    for what, ok, detail in results:
        print("ok  " if ok else "BAD ", what, "" if ok else detail)
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main())
