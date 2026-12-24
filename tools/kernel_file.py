#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make the file the boot ROM starts the kernel from: fpga/core/boot/card.h.

    tools/kernel_file.py <kernel ELF> <kernel.bin>

The running kernel offers the same bytes at /dev/kernel.
"""
import struct
import sys
import zlib

import one_wire


def kernel_file(elf):
    base, image, entry = one_wire.loader().read_image(elf)
    image += bytes(-len(image) % 4)
    head = struct.pack("<4s4I", b"ETK1", base, len(image), entry, zlib.crc32(image))
    return (head + struct.pack("<I", zlib.crc32(head))).ljust(512, b"\0") + image


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[2], "wb") as out:
        out.write(kernel_file(sys.argv[1]))
