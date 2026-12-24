#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the record of starts, /sd/starts.txt: tools/starts_test.py [--kernel ELF]

Starts the kernel eight times from the PC, with the file good, missing, damaged,
too long and a directory. The card's own file is put back at the end.
"""
import argparse
import re
import sys

import one_wire

FILE, KEEP = "/sd/starts.txt", "/sd/test/starts.keep"
LINE = r"start (\d+): \d+\.\d s after the core was loaded"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel", default="target/riscv32imc-unknown-none-elf/release/espressotang")
    kernel = parser.parse_args().kernel
    results = []

    def start(*commands):
        """Start the kernel; the file's lines, and then what the commands say."""
        if one_wire.boot([kernel, "--run", "true"]):
            raise OSError("no shell")
        with one_wire.open_port(timeout=0.05) as ser:
            sh = one_wire.Shell(ser)
            lines = sh.run(f"cat {FILE}")[1].replace("\r", "").strip().split("\n")
            said = [sh.run(command) for command in commands]
            sh.run("sync")
        return lines, said

    def check(what, ok, detail):
        results.append((what, bool(ok), detail))

    def number(line):
        match = re.fullmatch(LINE, line)
        return int(match[1]) if match else None

    kept = False
    try:
        first, said = start(f"cp {FILE} {KEEP}")
        kept = said[0][0] == 0
        check("a start is noted", number(first[-1]) and kept, first[-2:])
        if not kept:
            raise OSError("the card's file could not be kept")
        second, _ = start()
        check("the next one follows", second[:-1] == first[-99:] and number(second[-1]) == number(first[-1]) + 1,
              second[-3:])
        third, said = start(f"rm {FILE}", "ls /sd")
        check("nothing else is left", "starts.new" not in said[1][1], said[1][1])
        lines, _ = start(f"cp /bin/ls {FILE}")
        check("missing", len(lines) == 1 and number(lines[0]) == 1, lines)
        lines, _ = start(f"yes 'start 41: x' | head -n 2000 > {FILE}", f"echo start 500: y >> {FILE}")
        check("damaged", len(lines) == 1 and number(lines[0]) == 1, lines[-3:])
        lines, _ = start(f"rm {FILE}", f"mkdir {FILE}")
        check("too long", len(lines) == 100 and lines[0] == "start 41: x" and lines[-2] == "start 500: y"
              and number(lines[-1]) == 501, (len(lines), lines[:1], lines[-3:]))
        _, said = start(f"ls /sd/test", f"rmdir {FILE}")
        check("a directory in its place", said[0][0] == 0 and said[1][0] == 0, said)
    except OSError as error:
        check("stopped", False, str(error)[-300:])
    finally:
        if kept:
            _, said = start(f"cp {KEEP} {FILE}", f"rm {KEEP}", f"cat {FILE}")
            check("put back", said[0][0] == 0 and said[1][0] == 0, said)
    print("\n")
    for what, ok, detail in results:
        print("ok  " if ok else "BAD ", what, "" if ok else detail)
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
