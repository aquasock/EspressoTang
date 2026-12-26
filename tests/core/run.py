#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run the BL616's core loading, bl616/src/core.c, on the PC.

    tests/core/run.py             with a card and an FPGA that fail when asked
    tests/core/run.py --mutants   show that planted bugs are caught
"""
import ctypes as C
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, os.path.join(ROOT, "tools"))
import core_file  # noqa: E402

MUTANTS = [
    ("sum == head.crc ? NULL", "true ? NULL"),
    ("bridge.linked; ms += 10", "false; ms += 10"),
    ("        card_give();\n        if (gowin_finish())", "        if (gowin_finish())"),
    ("    card_give();\n    if (wrong && gone)", "    if (wrong && gone)"),
    ("if (wrong && gone)", "if (false)"),
    ("if (wrong && !gone) {", "if (wrong) {"),
    ("        wrong = pass(part, true, attempt ? HOLD_SAFE : s_hold);\n        if (wrong)", "        wrong = pass(part, true, attempt ? HOLD_SAFE : s_hold);\n        if (false)"),
    ("n == left", "false"),
    ("at->in_run += n;", "at->in_run += 1;"),
    ("head.about != GOWIN_IDCODE", "false"),
    ("crc32_update(0, part, 16) == word(part + 16)", "true"),
    ("file->count == RUNS", "false"),
    ("*gone = true;", ""),
    ("size > MOST", "false"),
    ("attempt ? HOLD_SAFE : s_hold", "s_hold"),
    ("if (!card_take())\n                return \"the card does not answer again\";", ""),
]


class Failed(Exception):
    pass


def check(what, good):
    if not good:
        raise Failed(what)
    check.count += 1


def build(folder, change=None):
    source = open(os.path.join(ROOT, "bl616/src/core.c")).read()
    if change:
        if source.count(change[0]) != 1:
            sys.exit(f"mutant does not fit: {change[0]}")
        source = source.replace(*change)
    path = os.path.join(folder, "core.c")
    open(path, "w").write(source)
    lib = os.path.join(folder, f"core{build.count}.so")
    build.count += 1
    subprocess.run(["gcc", "-std=gnu11", "-shared", "-fPIC", "-O1", "-Wall", *([] if change else ["-Werror"]), "-fsanitize=bounds",
                    "-fsanitize-undefined-trap-on-error", "-I", ROOT + "/bl616/src", "-I", ROOT + "/bl616/jtag",
                    path, HERE + "/host.c", ROOT + "/bl616/src/play.c", ROOT + "/bl616/src/frame.c", "-o", lib], check=True)
    return C.CDLL(lib)


build.count = 0


class Board:
    def __init__(self, lib):
        self.lib = lib

    def command(self, *words):
        argv = (C.c_char_p * (len(words) + 2))(b"core", *[str(w).encode() for w in words], None)
        return self.lib.core_command(len(words) + 1, argv)

    def text(self, name):
        return (C.c_char * 1024).in_dll(self.lib, name).value.decode()

    def run(self, file, pieces=1, seed=1, **faults):
        """Put the file on a card in so many pieces, and load it."""
        lib, rng = self.lib, random.Random(seed)
        file += bytes(-len(file) % 512)
        sectors = [file[i:i + 512] for i in range(0, len(file), 512)]
        cuts = sorted(rng.sample(range(1, len(sectors)), pieces - 1))
        parts = [sectors[a:b] for a, b in zip([0] + cuts, cuts + [len(sectors)])]
        order = rng.sample(range(pieces), pieces)
        disk, places = b"", {}
        for i in order:
            disk += rng.randbytes(512 * rng.randrange(1, 5))
            places[i] = (len(disk) // 512, len(parts[i]))
            disk += b"".join(parts[i])
        lib.host_reset()
        self.disk = C.create_string_buffer(disk, len(disk))
        C.c_void_p.in_dll(lib, "disk").value = C.addressof(self.disk)
        C.c_uint.in_dll(lib, "disk_sectors").value = len(disk) // 512
        for name, value in faults.items():
            C.c_int.in_dll(lib, name).value = value
        if self.command("begin"):
            return None
        flat = [n for i in range(pieces) for n in places[i]]
        for at in range(0, len(flat), 12):
            if self.command("add", *flat[at:at + 12]):
                return None
        code = self.command("go")
        self.events = self.text("events").split()
        self.said = self.text("said")
        n = C.c_uint.in_dll(lib, "taken_len").value
        self.taken = (C.c_ubyte * n).in_dll(lib, "taken")[:]
        return code


def test(lib):
    board, rng = Board(lib), random.Random(7)
    good = ["take", "open", "erase", "begin", "last", "give", "finish", "close"]
    for size in (1024, 1025, 16384, 16385, 100_003, 262_144):
        core = rng.randbytes(size)
        for pieces in (1, 2, 5, 64) if size > 60_000 else (1, 2):
            check(f"{size} bytes in {pieces}", board.run(core_file.wrap(core), pieces, size + pieces) == 0)
            check("in order", board.events == good)
            check("every byte", bytes(board.taken) == core)
            check("silent", board.said == "")
    core = rng.randbytes(50_000)
    file = core_file.wrap(core)

    def refused(what, file, why, **faults):
        check(what, board.run(file, 3, **faults) == 1)
        check(what + ": untouched", not {"erase", "reload", "finish"} & set(board.events))
        check(what + ": given back", "take" not in board.events or "give" in board.events)
        check(what + ": told", board.said.startswith("core: ") and board.said.endswith("\n") and why in board.said)

    def undone(what, **faults):
        check(what, board.run(file, 3, **faults) == 1)
        check(what + ": the flash's core", board.events[-3:] in (["give", "reload", "close"], ["finish", "reload", "close"], ["take", "give", "reload", "close"]))
        check(what + ": silent", board.said == "")

    for _ in range(20):
        at = rng.randrange(512, len(file))
        refused("a changed byte", file[:at] + bytes([file[at] ^ 1 << rng.randrange(8)]) + file[at + 1:], "damaged")
    for at in range(20):
        refused("a changed head", file[:at] + bytes([file[at] ^ 4]) + file[at + 1:], "not a core")
    refused("cut short", file[:-1024], "cut short")
    refused("another FPGA", core_file.wrap(core, 0x0001481B), "another FPGA")
    big = struct.pack("<4s3I", b"ETC1", (16 << 20) + 1, 0, core_file.IDCODE)
    refused("too big", big + struct.pack("<I", zlib.crc32(big)) + bytes(5000), "not a core")
    refused("no card", file, "answer", no_card=1)
    refused("a read error at first", file, "read", fail_read=1)
    refused("a read error later", file, "read", fail_read=3)
    refused("no FPGA", file, "FPGA", fail_open=1)
    reads = C.c_uint.in_dll(lib, "reads")
    board.run(file, 3)
    half = reads.value // 2
    undone("not erased", fail_erase=1)
    undone("not taken", fail_finish=1)
    undone("a read error while sending", fail_read=half + 2)
    undone("another byte while sending", spoil_after=half + 1)
    check("not started", "finish" not in board.events)
    undone("the card is gone for the second try", fail_finish=1, no_card_again=1)
    check("a second try", board.run(file, 3, fail_finishes=1) == 0 and bytes(board.taken) == core)
    check("slowly", board.events == ["take", "open", "erase", "begin", "last", "give", "finish",
                                     "take", "erase", "begin", "last-slowly", "give", "finish", "close"])
    check("nobody stopped", board.run(file, bye_after=-1) == 1)
    check("the card was left", board.events == [] and "not stopped" in board.text("printed"))
    check("too many pieces", board.run(core_file.wrap(core), 70) is None and "pieces" in board.text("printed"))
    check("not after that", board.command("go") == 1)
    check("no go without begin", board.run(file) == 0 and board.command("go") == 1)
    check("no add without begin", board.command("add", 1, 1) == 1)
    lib.host_reset()
    check("reload", lib.core_reload() & 1 and board.text("events") == "open reload close ")


JTAG_MUTANTS = [
    ("erase() && erase()", "erase()"),
    ("    idle_ms(2);\n", "    return read_register(STATUS) & DONE;\n"),
    ("BIT(b << 3 & TDI, end)", "BIT(b << 3 & TDI, 0)"),
    ("BIT(b >> 2 & TDI, 0)", "BIT(b >> 3 & TDI, 0)"),
    ("i == count - 1, bits", "i == count, bits"),
    ("command(XFER_WRITE);", ""),
    ("== GOWIN_IDCODE", "!= 0"),
    ("idle(gowin_clocks)", "idle(1000)"),
    ("if (NOW_MS() > end)\n            return false;", "if (NOW_MS() > end)\n            return true;"),
]


def jtag(folder, change=None):
    """bl616/jtag/gowin.c and an FPGA that follows its pins."""
    source = open(ROOT + "/bl616/jtag/gowin.c").read()
    if change:
        if source.count(change[0]) != 1:
            sys.exit(f"mutant does not fit: {change[0]}")
        source = source.replace(*change)
    open(os.path.join(folder, "gowin.c"), "w").write(source)
    path = os.path.join(folder, f"jtag{build.count}.so")
    build.count += 1
    subprocess.run(["gcc", "-std=gnu11", "-shared", "-fPIC", "-O1", "-Wall", "-I", folder, "-I", ROOT + "/bl616/jtag",
                    HERE + "/fpga.c", "-o", path], check=True, stderr=subprocess.DEVNULL if change else None)
    return C.CDLL(path)


def test_jtag(lib):
    rng = random.Random(5)

    def number(name, value=None):
        cell = C.c_uint.in_dll(lib, name)
        if value is not None:
            cell.value = value
        return cell.value

    def whole(name, *args):
        return bool(getattr(lib, name)(*args) & 0xff)
    for hold in (0, 8):
        for start in (0, 300, 5000):
            lib.fpga_reset()
            number("start_clocks", start)
            check("open", whole("gowin_open") and number("taken"))
            check("erase", whole("gowin_erase") and number("erases") == 2)
            core = rng.randbytes(20_001)
            lib.gowin_begin()
            for at in range(0, len(core), 4096):
                part = core[at:at + 4096]
                lib.gowin_send(part, len(part), at + 4096 >= len(core), hold)
            check("each bit once", number("bits") == 8 * len(core))
            check("each bit", bytes((C.c_ubyte * len(core)).in_dll(lib, "bytes")) == core)
            check("the start is waited for", whole("gowin_finish"))
            check("in order", number("bad_order") == 0 and number("state") == 1)
            lib.gowin_close()
            check("pins left", not number("taken"))
    lib.fpga_reset()
    number("idcode", 0x0001481B)
    check("another FPGA", not whole("gowin_open"))
    lib.fpga_reset()
    number("never_erased", 1)
    check("never cleared", whole("gowin_open") and not whole("gowin_erase"))
    lib.fpga_reset()
    number("never_done", 1)
    check("cleared", whole("gowin_open") and whole("gowin_erase"))
    lib.gowin_begin()
    lib.gowin_send(b"abcd", 4, True, 0)
    check("never started", not whole("gowin_finish"))
    lib.gowin_reload()
    check("reload", number("reloads") == 1)


def main():
    folder = tempfile.mkdtemp()
    check.count = 0
    try:
        if sys.argv[1:] == ["--mutants"]:
            missed = 0
            for make, run, change in [(build, test, m) for m in MUTANTS] + [(jtag, test_jtag, m) for m in JTAG_MUTANTS]:
                lib = make(folder, change)
                sys.stdout.flush()
                pid = os.fork()     # one may crash
                if pid == 0:
                    code = 2
                    try:
                        run(lib)
                        code = 0
                    except Failed as why:
                        print(f"caught by '{why}': {change[0]!r}", flush=True)
                        code = 1
                    finally:
                        os._exit(code)
                build.count += 1
                status = os.waitpid(pid, 0)[1]
                if os.WIFSIGNALED(status):
                    print(f"caught by a crash: {change[0]!r}")
                elif os.WEXITSTATUS(status) != 1:
                    missed += 1
                    print(f"MISSED: {change[0]!r}")
            print("FAIL" if missed else "PASS", f"{len(MUTANTS + JTAG_MUTANTS) - missed}/{len(MUTANTS + JTAG_MUTANTS)} caught")
            return missed != 0
        try:
            test(build(folder))
            test_jtag(jtag(folder))
        except Failed as why:
            print(f"FAIL: {why}")
            return 1
        print(f"PASS: {check.count} checks")
        return 0
    finally:
        shutil.rmtree(folder)


if __name__ == "__main__":
    sys.exit(main())
