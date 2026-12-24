#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Read or write the flash the FPGA loads its core from at power-up.

    tools/flash_core.py save <file>       save the whole 16 MB (about 15 minutes)
    tools/flash_core.py check <core.fs>   compare the flash with a core
    tools/flash_core.py write <core.fs>   write a core at the start, then check it
    tools/flash_core.py restore <file>    write a saved copy back, then check it

The board must be in one-wire mode. Each of these stops the core that is running;
it is not started again until the board's power is cut or a core is loaded. A save
never replaces a file. Needs Tang-Build beside this repository, or OSS_CAD_SUITE.
"""

import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent.parent
SUITE = pathlib.Path(os.environ.get("OSS_CAD_SUITE", HERE / "../Tang-Build/toolchain/oss-cad-suite"))
SIZE = 16 << 20
IDCODE = bytes.fromhex("060000000001081b")      # the GW5AST-138's, as its cores carry it


def loader(*args):
    subprocess.run([SUITE / "bin/openFPGALoader", "-c", "ft2232", *map(str, args)], check=True)


def core_bytes(path):
    """The bytes of a .fs, as they lie in the flash."""
    lines = [s for s in map(str.strip, open(path)) if s and not s.startswith("//")]
    if any(len(s) % 8 or set(s) - {"0", "1"} for s in lines):
        sys.exit(f"{path}: not a .fs file")
    data = b"".join(int(s, 2).to_bytes(len(s) // 8, "big") for s in lines)
    at = data.find(b"\xa5\xc3")
    if not 0 <= at < 64 or data[at + 2:at + 10] != IDCODE or len(data) > SIZE // 2:
        sys.exit(f"{path}: not a core for this FPGA")
    return data


def read(path, size):
    loader("--dump-flash", "--file-size", size, path)
    if os.path.getsize(path) != size:
        sys.exit(f"read {os.path.getsize(path)} of {size} bytes")


def check(want):
    with tempfile.TemporaryDirectory() as d:
        got = os.path.join(d, "flash.bin")
        read(got, len(want))
        have = pathlib.Path(got).read_bytes()
    bad = [i for i in range(len(want)) if want[i] != have[i]] if have != want else []
    if bad:
        sys.exit(f"DIFFERENT: {len(bad)} of {len(want)} bytes, the first at {bad[0]:#x}")
    print(f"the flash holds it: {len(want)} bytes compared")


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("save", "check", "write", "restore"):
        sys.exit(__doc__)
    what, path = sys.argv[1], pathlib.Path(sys.argv[2])
    if what == "save":
        if path.exists():
            sys.exit(f"{path} exists already")
        part = path.with_name(path.name + ".part")
        read(part, SIZE)
        part.rename(path)
        print(f"saved {path}")
    elif what == "restore":
        want = path.read_bytes()
        if len(want) != SIZE:
            sys.exit(f"{path}: not a copy of the whole flash")
        # a .bin name, or openFPGALoader would not take it as plain bytes
        with tempfile.TemporaryDirectory() as d:
            raw = pathlib.Path(d) / "flash.bin"
            raw.write_bytes(want)
            loader("--external-flash", "--write-flash", "--skip-reset", raw)
        check(want)
    else:
        want = core_bytes(path)
        if what == "write":
            loader("--external-flash", "--write-flash", "--skip-reset", path)
        check(want)


if __name__ == "__main__":
    main()
