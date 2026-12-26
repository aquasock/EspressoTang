#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make the file of the program that the BL616 gives TinyNES's boot ROM.

    tools/player_file.py <tinynes-play.elf> <file.play>

A head of 512 bytes, as bl616/src/files.h has it, and the program as it lies in
memory. The boot ROM's protocol names its start; the BL616 has it at the first
byte.
"""
import struct
import sys
import zlib

SDRAM = 0x40000000, 0x42000000


def image(elf):
    if elf[:6] != b"\x7fELF\x01\x01":
        raise ValueError("not a little-endian 32-bit ELF file")
    entry, phoff = struct.unpack_from("<2I", elf, 24)
    size, count = struct.unpack_from("<2H", elf, 42)
    parts = []
    for i in range(count):
        kind, offset, _, address, length = struct.unpack_from("<5I", elf, phoff + i * size)
        if kind == 1 and length:
            parts.append((address, elf[offset:offset + length]))
    if not parts:
        raise ValueError("nothing in it to load")
    base = min(address for address, _ in parts)
    out = bytearray(max(address + len(part) for address, part in parts) - base)
    for address, part in parts:
        out[address - base:address - base + len(part)] = part
    if base < SDRAM[0] or base + len(out) > SDRAM[1]:
        raise ValueError(f"{base:#x} is not in TinyNES's SDRAM")
    if entry != base:
        raise ValueError(f"it starts at {entry:#x} and not at its first byte, {base:#x}")
    return base, bytes(out)


def wrap(base, program):
    head = struct.pack("<4s3I", b"ETP1", len(program), zlib.crc32(program), base)
    return (head + struct.pack("<I", zlib.crc32(head))).ljust(512, b"\0") + program


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    try:
        with open(sys.argv[1], "rb") as source:
            made = wrap(*image(source.read()))
    except (ValueError, struct.error) as error:
        sys.exit(f"{sys.argv[1]}: {error}")
    with open(sys.argv[2], "wb") as out:
        out.write(made)
    print(f"{sys.argv[2]}: {len(made)} bytes")
