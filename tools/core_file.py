#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make the file `core` loads into the FPGA from a core's bitstream.

    tools/core_file.py <core.fs> <file.core>

A head of 512 bytes, as bl616/src/core.c has it, and the bitstream's bits,
eight to a byte.
"""
import struct
import sys
import zlib

IDCODE = 0x0001081B     # GW5AST-138


def core_file(text):
    bits = "".join(line.strip() for line in text.splitlines() if not line.startswith("//"))
    if not bits or len(bits) % 8 or bits.strip("01"):
        raise ValueError("not a bitstream in text, or not a whole one")
    core = int(bits, 2).to_bytes(len(bits) // 8, "big")
    # The bitstream names its FPGA near its start.
    if struct.pack(">BxxxI", 6, IDCODE) not in core[:256]:
        raise ValueError("the bitstream is for another FPGA")
    return wrap(core)


def wrap(core, idcode=IDCODE):
    head = struct.pack("<4s3I", b"ETC1", len(core), zlib.crc32(core), idcode)
    return (head + struct.pack("<I", zlib.crc32(head))).ljust(512, b"\0") + core


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    try:
        with open(sys.argv[1]) as source:
            made = core_file(source.read())
    except ValueError as error:
        sys.exit(f"{sys.argv[1]}: {error}")
    with open(sys.argv[2], "wb") as out:
        out.write(made)
    print(f"{sys.argv[2]}: {len(made)} bytes, CRC-32 {zlib.crc32(made):08x}")
