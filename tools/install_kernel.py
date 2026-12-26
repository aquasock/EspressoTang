#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Start a kernel from the PC, and have it put itself on the SD card.

    tools/install_kernel.py <kernel ELF>
    BOARD=ADDRESS tools/install_kernel.py <kernel ELF>    over Wi-Fi, see over_ssh.py

The boot ROM starts /sd/kernel.bin, or /sd/kernel.old if that is no good. The
new file is checked before it takes the old one's place, so a power cut at any
point leaves a kernel to start.
"""
import hashlib
import sys

import kernel_file
import one_wire
import over_ssh


def install(elf):
    want = hashlib.sha256(kernel_file.kernel_file(elf)).hexdigest()
    if one_wire.boot([elf, "--run", "true"]):
        return "the kernel does not start"
    with one_wire.open_port(timeout=0.05) as ser:
        sh = one_wire.Shell(ser)

        def works(command):
            return sh.run(command)[0] == 0
        if not works("grep /sd /proc/mounts"):
            return "no SD card at /sd"
        if not works("cp /dev/kernel /sd/kernel.new"):
            return "cannot write /sd/kernel.new"
        # This reads the card: nothing keeps a file's contents in memory.
        if want not in sh.run("sha256sum /sd/kernel.new")[1]:
            return "/sd/kernel.new is not the kernel"
        if works("test -e /sd/kernel.bin") and not works("mv /sd/kernel.bin /sd/kernel.old"):
            return "cannot keep the old kernel"
        if not works("mv /sd/kernel.new /sd/kernel.bin") or not works("sync"):
            return "cannot name it /sd/kernel.bin"
    return None


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    problem = over_ssh.install(one_wire.BOARD, sys.argv[1]) if one_wire.BOARD else install(sys.argv[1])
    print(f"\nFAIL: {problem}" if problem else "\ninstalled: the board starts this kernel from the card")
    sys.exit(problem is not None)
