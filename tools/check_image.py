#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Fail if a RISC-V ELF contains an atomic instruction.

    tools/check_image.py <elf>...

An AMO, LR or SC on a line outside the A25's D-cache never completes (record
CPU-001). Every executable section is walked an instruction at a time.
"""
import struct
import sys

EM_RISCV, SHT_PROGBITS, SHF_EXECINSTR = 243, 1, 4
OPCODE_AMO = 0x2F


def atomics(code):
    """Offsets of atomic instructions, and the number of instructions."""
    found, at, count = [], 0, 0
    while at + 2 <= len(code):
        half = struct.unpack_from("<H", code, at)[0]
        if half & 3 != 3:
            at += 2
        else:
            if half & 0x7F == OPCODE_AMO:
                found.append(at)
            at += 4
        count += 1
    return found, count


def check(path):
    data = open(path, "rb").read()
    if data[:6] != b"\x7fELF\x01\x01" or struct.unpack_from("<H", data, 18)[0] != EM_RISCV:
        sys.exit(f"{path}: not a 32-bit RISC-V ELF file")
    shoff = struct.unpack_from("<I", data, 32)[0]
    size, number = struct.unpack_from("<2H", data, 46)
    bad = total = 0
    for i in range(number):
        _, kind, flags, addr, offset, length = struct.unpack_from("<6I", data, shoff + i * size)
        if kind == SHT_PROGBITS and flags & SHF_EXECINSTR:
            found, count = atomics(data[offset:offset + length])
            total += count
            bad += len(found)
            for at in found[:10]:
                print(f"{path}: atomic instruction at {addr + at:#x}")
    if not total:
        sys.exit(f"{path}: no code found")
    print(f"{path}: {total} instructions, {bad} atomic")
    return bad == 0


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(0 if all([check(p) for p in sys.argv[1:]]) else 1)
