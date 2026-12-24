#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test /sd from the board's shell, with the test files on the card.

    tools/card_test.py [--kernel ELF]

Loads the kernel first, so that its mounting of the card is seen. The card is
read only; the attempts to change it here must be refused.
"""
import argparse
import hashlib
import re
import sys

import one_wire
from sd_probe import pattern_sector


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel", default="target/riscv32imc-unknown-none-elf/release/espressotang")
    args = parser.parse_args()
    if one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    results = []
    with one_wire.open_port(timeout=0.05) as ser:
        sh = one_wire.Shell(ser)
        ser.write(b"\x15\r")
        sh.wait(one_wire.PROMPT, 5)

        def expect(command, good, output="", seconds=20):
            """`good`: whether it should succeed. `output`: a pattern in it."""
            status, text = sh.run(command, seconds)
            ok = (status == 0) == good and re.search(output, text.replace("\r\n", "\n"))
            results.append((command, bool(ok), f"status {status}: {text[-200:]!r}"))
            return text

        whole = hashlib.sha256(b"".join(map(pattern_sector, range(16384)))).hexdigest()
        expect("grep sd /proc/mounts", True, "fat32 /sd fat32 ro")
        expect("ls /", True, r"\bsd\b")
        expect("ls -l /sd /sd/test", True, r"8388608[^\n]*pattern\.bin")
        expect("cat /sd/test/hello.txt", True, "Hello from the SD card")
        expect("cat /sd/TEST/HELLO.TXT", True, "Hello from the SD card")
        expect("stat /sd/test/pattern.bin", True, "8388608")
        expect("echo abc | sha256sum", True, hashlib.sha256(b"abc\n").hexdigest())
        for _ in range(2):
            expect("sha256sum /sd/test/pattern.bin", True, whole, 30)
        expect("cat /sd/test/pattern.bin | sha256sum", True, whole, 30)
        expect("cp /sd/test/pattern.bin /tmp/p; sha256sum /tmp/p", True, whole, 30)
        expect("rm /tmp/p", True)
        expect("head -n 1 /sd/test/pattern.bin", True, "ESPTANG sector 00000000")
        # Two readers at once, and the soak's clock-watching beside them.
        expect("sha256sum /sd/test/pattern.bin > /tmp/1 & sha256sum /sd/test/pattern.bin; sleep 2; cat /tmp/1",
               True, f"{whole}.*{whole}".replace(".*", r"[\s\S]*"), 40)
        for command in ("cat /sd/none", "cat /sd/test", "cat /sd/test/hello.txt/x", "echo x > /sd/new",
                        "echo x > /sd/test/hello.txt", "echo x >> /sd/test/hello.txt", "rm /sd/test/hello.txt",
                        "mkdir /sd/d", "rmdir /sd/test", "mv /sd/test/hello.txt /sd/test/h", "mv /sd/test/hello.txt /tmp/h",
                        "touch /sd/t", "cp /bin/ls /sd/ls"):
            expect(command, False)
        expect("cat /sd/test/hello.txt", True, "Hello from the SD card")
        expect("ls /sd /sd/test", True)
    print("\n")
    for command, ok, detail in results:
        print("ok  " if ok else "BAD ", command, "" if ok else detail)
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
