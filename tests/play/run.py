#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run what the BL616 does to play a game, bl616/src/play.c, on the PC, against
a TinyNES that takes programs as its boot ROM does.

    tests/play/run.py             with a link, a card and a user that do as asked
    tests/play/run.py --mutants   show that planted bugs are caught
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
import player_file  # noqa: E402

MUTANTS = [
    ("play.c", "if (crc != s_program.crc)", "if (false)"),
    ("play.c", "game_size > PLAY_GAME_MOST", "false"),
    ("play.c", "attempt == TRIES", "true"),
    ("play.c", "attempt == TRIES", "false"),
    ("play.c", "return NAK; // and this was why", "return 0;"),
    ("play.c", "return reply(CHECK_MS) ? ", "return false ? "),
    ("play.c", "    // After RECONFIG, EspressoOS needs the card.\n    card_give();\n", ""),
    ("play.c", "gone && now - s_heard.frame_ms > gone", "false"),
    ("play.c", "now - s_heard.frame_ms > gone", "now - start > gone"),
    ("play.c", "strtoul(room, NULL, 16) < GAME_HEAD + s_game_size", "false"),
    ("play.c", "if (!frame_likely(byte, len))", "if (false)"),
    ("play.c", "if (byte == 0x20)", "if (false)"),
    ("play.c", "case 0x20: return len >= 2 && len <= 129;", ""),
    ("play.c", "*flash = !gone;", "*flash = true;"),
    ("play.c", "*flash = !gone;", "*flash = false;"),
    ("play.c", "    play_uart(false);\n", ""),
    ("play.c", "    card_give();\n    play_uart(false);", "    play_uart(false);"),
    ("play.c", "put(s->first + 4, s_game_size);", ""),
    ("play.c", "if (ms && now - start > ms)", "if (false)"),
    ("play.c", "s->used += n;", "s->used += n + 1;"),
    ("core.c", "s_file = FILE_GAME;", ""),
    ("core.c", "!s_files[FILE_PROGRAM].count != !s_files[FILE_GAME].count", "false"),
    ("core.c", "        s_files[i].count = 0;", "        s_files[0].count = 0;"),
    ("core.c", "        s_busy = false;\n        bool flash;", "        bool flash;"),
]
PROGRAM_AT = 0x40000000
GAME_AT = 0x40300010
ATONCE = 12
LIMIT = 200_000     # of virtual ms: whoever waits longer hangs


class Failed(Exception):
    pass




def check(what, good):
    if not good:
        raise Failed(what)
    check.count += 1


def build(folder, change=None):
    sources = []
    for name in ("core.c", "play.c"):
        text = open(f"{ROOT}/bl616/src/{name}").read()
        if change and change[0] == name:
            if text.count(change[1]) != 1:
                sys.exit(f"mutant does not fit: {change[1]}")
            text = text.replace(*change[1:])
        sources.append(os.path.join(folder, name))
        open(sources[-1], "w").write(text)
    lib = os.path.join(folder, f"play{build.count}.so")
    build.count += 1
    subprocess.run(["gcc", "-std=gnu11", "-shared", "-fPIC", "-O1", "-Wall", *(["-w"] if change else ["-Werror"]),
                    "-fsanitize=bounds", "-fsanitize-undefined-trap-on-error",
                    "-I", ROOT + "/bl616/src", "-I", ROOT + "/bl616/jtag",
                    *sources, ROOT + "/tests/core/host.c", ROOT + "/bl616/src/frame.c", "-o", lib], check=True)
    return C.CDLL(lib)


build.count = 0




class TinyNES:
    """Its core, from the load on: the boot ROM, then the player. What it says
    is a list of (time, bytes)."""

    def __init__(self, now, **ways):
        self.now, self.ways = now, dict(ways)
        self.out, self.box = [], {}
        self.input, self.expects, self.block = b"", "header", None
        self.running = self.linked = False
        self.dead_at = None
        self.last_in = now
        self.said = now
        self.next_line = now + 300
        self.spoiled = self.noise = 0
        self.plays_at = 1 << 32

    def way(self, name, default=0):
        return self.ways.get(name, default)

    def say(self, data, after=0):
        self.said = max(self.said, self.now + after)
        self.out.append((self.said, data))

    def text(self, line, after=0):
        data = line.encode() + b"\r\n"
        self.say(b"\xaa" + struct.pack(">HB", len(data) + 1, 0x20) + data if self.linked else data, after)

    def nak(self, why):
        self.input = b""
        self.say(b"\x15" + why, 10)

    # ---- the load protocol, as firmware/boot/load.c has it
    def take(self, data):
        if self.dead_at is not None or self.way("deaf"):
            return
        self.input += data
        while True:
            if self.expects == "header":
                at = self.input.find(b"TNL1")
                if at < 0 or len(self.input) < at + 24:
                    return
                head, self.input = self.input[at:at + 24], self.input[at + 24:]
                _, self.address, self.size, entry, self.crc, crc = struct.unpack("<6I", head)
                if crc != zlib.crc32(head[:20]):
                    self.nak(b"H")
                    continue
                if entry != self.address:
                    self.nak(b"A")
                    continue
                self.say(b"\x06")
                self.image, self.expects = b"", "block"
            else:
                n = min(8192, self.size - len(self.image))
                if len(self.input) < n + 4:
                    return
                block, self.input = self.input[:n + 4], self.input[n + 4:]
                bad = self.way("spoil_all") or self.spoiled < self.way("spoil") and len(self.image) >= 8192
                if bad or struct.unpack("<I", block[n:])[0] != zlib.crc32(block[:n]):
                    self.spoiled += 1
                    self.nak(b"C")
                    continue
                self.image += block[:n]
                self.say(b"\x06")
                if len(self.image) == self.size:
                    self.expects = "header"
                    if zlib.crc32(self.image) != self.crc or self.way("spoil_image"):
                        self.say(b"\x15I", 500)
                        continue
                    self.box[self.address] = self.image
                    self.say(b"\x06", 500)
                    self.loaded()

    def loaded(self):
        self.text(f"TinyNES RUN {self.address:08x}")
        if not self.running:
            self.running = True
            if self.way("crash"):
                self.text("BAD TRAP C=00000002 P=40000000 V=00000000")
                return self.rom(500)
            if self.way("mute"):
                return
            self.text(f"TinyNES WANT {GAME_AT:08x} {self.way('room', (2 << 20) + 8):08x}", 100)
            return
        if self.way("refuse"):
            self.text("TinyNES NES BAD CART")
            self.text("TinyNES EXIT 1")
            return self.rom(400)
        self.text("TinyNES NES ZIP Game.nes 40976")
        self.text("TinyNES SETTINGS WANT 40200000 00000010", 200)
        self.text("TinyNES STATE WANT 40210000 00006000", 1000)
        self.text("TinyNES LINK", 1000)
        self.linked, self.plays_at = True, self.said
        # Frames of the core's own, and the player's now and then.
        end = self.said + self.way("minutes", 1) * 60_000
        at, count = self.said, 0
        while at < end:
            if self.way("no_pad"):
                at += 500
                self.out.append((at, bytes.fromhex("aa000903") + bytes(8)))
            else:
                at += 20
                count += 1
                self.out.append((at, bytes.fromhex("aa000721") + (b"aAzZ~ " if count % 3 else b"\xaa\x00\x07\x21\xaa\xaa")))
        self.said = end
        if self.way("reconfig"):
            return
        self.text("TinyNES NES FRAMES=3600 AVG=8000")
        self.text("TinyNES EXIT 0")
        self.linked = False
        self.rom(0)

    def rom(self, after):
        self.running = False
        self.say(b"\r\nTinyNES AE350 boot ROM\r\n", after)
        self.next_line = self.said + 100

    def read(self, most):
        if self.way("reconfig") and self.linked and self.now > self.said + 500:
            # EspressoOS, at another speed.
            if self.noise == self.now:
                return b""
            self.noise = self.now
            return random.Random(self.now).randbytes(min(most, 40))
        if self.dead_at is None and not self.running and self.expects == "header" and self.now >= self.next_line:
            self.next_line = self.now + 1000
            if not self.way("no_rom") and not self.input:
                self.text("TinyNES AE350 C OK UNC=0491d418 CAC=001f696a")
                self.text("TinyNES SDRAM OK 32M")
                self.text("TinyNES LOAD")
        data = b""
        while self.out and self.out[0][0] <= self.now and len(data) + len(self.out[0][1]) <= most:
            data += self.out.pop(0)[1]
        return data


class Board:
    def __init__(self, lib):
        self.lib, self.nes, self.ways, self.speeds = lib, None, {}, []
        self.now = C.c_uint.in_dll(lib, "now_ms")

        @C.CFUNCTYPE(None, C.c_int)
        def uart(tinynes):
            self.speeds.append(tinynes)
            if tinynes:
                self.nes = TinyNES(self.now.value, **self.ways)

        @C.CFUNCTYPE(C.c_uint, C.POINTER(C.c_ubyte), C.c_uint)
        def read(to, most):
            if self.now.value > self.end:
                os._exit(7)     # it hangs; there is no way out through C
            self.nes.now = self.now.value
            data = self.nes.read(most)
            if self.nes.plays_at <= self.now.value and not self.nes.out == [] and C.c_int.in_dll(lib, "card_mine").value:
                self.card_kept = True
            if data:
                C.memmove(to, data, len(data))
            return len(data)

        @C.CFUNCTYPE(None, C.POINTER(C.c_ubyte), C.c_uint)
        def write(data, count):
            self.nes.now = self.now.value
            self.nes.take(C.string_at(data, count))
        self.keep = uart, read, write
        for name, function in zip(("on_uart", "on_read", "on_write"), self.keep):
            C.c_void_p.in_dll(lib, name).value = C.cast(function, C.c_void_p).value

    def command(self, *words):
        argv = (C.c_char_p * (len(words) + 2))(b"core", *[str(w).encode() for w in words], None)
        return self.lib.core_command(len(words) + 1, argv)

    def text(self, name):
        return (C.c_char * 1024).in_dll(self.lib, name).value.decode()

    def run(self, core, program, game, seed=1, size=None, cut=0, faults={}, skip=(), **ways):
        lib, rng = self.lib, random.Random(seed)
        disk, places = b"", []
        for content in (core, program, game):
            content += bytes(-len(content) % 512)
            sectors, runs = len(content) // 512, []
            cuts = sorted(rng.sample(range(1, sectors), min(sectors - 1, rng.randrange(6))))
            for a, b in zip([0] + cuts, cuts + [sectors]):
                disk += rng.randbytes(512 * rng.randrange(1, 4))
                runs += [len(disk) // 512, b - a]
                disk += content[512 * a:512 * b]
            places.append(runs)
        if cut:
            places[2] = [places[2][0], 1]
        lib.host_reset()
        self.speeds.clear()
        self.card_kept = False
        self.nes, self.ways, self.end = None, ways, self.now.value + LIMIT + 60_000 * ways.get("minutes", 1)
        self.disk = C.create_string_buffer(disk, len(disk))
        C.c_void_p.in_dll(lib, "disk").value = C.addressof(self.disk)
        C.c_uint.in_dll(lib, "disk_sectors").value = len(disk) // 512
        for name, value in faults.items():
            C.c_int.in_dll(lib, name).value = value
        self.command("begin")
        for name, runs in zip(("core", "program", "game"), places):
            if name in skip:
                continue
            if name != "core":
                check(name, self.command(*([name] + [len(game) if size is None else size] * (name == "game"))) == 0)
            check("add " + name, self.command("add", *runs) == 0)
        started = self.now.value
        code = self.command("go")
        self.took = self.now.value - started
        self.events = self.text("events").split()
        self.said, self.lines = self.text("said"), (C.c_char * 4096).in_dll(lib, "lines").value.decode()
        return code

    def last(self):
        C.c_char.in_dll(self.lib, "printed").value = b"\0"
        self.command()
        return self.text("printed").splitlines()[0]


def test(lib):
    rng = random.Random(11)
    board = Board(lib)
    core = core_file.wrap(rng.randbytes(30_000))
    body = rng.randbytes(100_003)
    program = player_file.wrap(PROGRAM_AT, body)
    loaded = ["take", "open", "erase", "begin", "last", "give", "finish", "close", "tinynes"]
    there = loaded + ["take", "give", "espresso"]
    back = ["open", "reload", "close"]

    for size in (1, 511, 512, 8184, 8185, 40_976, 2 << 20):
        game = rng.randbytes(size)
        check(f"a game of {size}", board.run(core, program, game, seed=size) == 0)
        check("the player, whole", board.nes.box[PROGRAM_AT] == body)
        check("the game, whole", board.nes.box[GAME_AT] == b"TNR1" + struct.pack("<I", size) + game)
        check("in order, and back", board.events == there + back)
        check("silent to EspressoOS", board.said == "")
        check("the card is free while it plays", not board.card_kept)
        check("the end is noted", "was left" in board.last())
        check("not kept waiting", board.took < 70_000)
        check("a PC sees it", "\nTinyNES EXIT 0\n" in board.lines and "\nTinyNES NES FRAMES=3600" in board.lines and "TinyNES WANT" in board.lines)
    game = rng.randbytes(50_000)
    check("four minutes", board.run(core, program, game, minutes=4) == 0 and board.took > 240_000)
    check("without a pad", board.run(core, program, game, no_pad=1, minutes=2) == 0 and board.took > 120_000)

    check("RECONFIG", board.run(core, program, game, reconfig=1) == 0)
    check("RECONFIG: no reload", board.events == there and "cut off" in board.last())
    check("RECONFIG: in time", board.took < 60_000 + 10_000 and board.speeds == [1, 0])
    check("RECONFIG without a pad", board.run(core, program, game, reconfig=1, no_pad=1) == 0 and board.events == there)

    check("damaged blocks", board.run(core, program, game, spoil=5) == 0 and board.nes.box[PROGRAM_AT] == body)

    def undone(what, why, **ways):
        check(what, board.run(core, program, game, **ways) == 1)
        check(what + ": back", board.events[-4:] == ["espresso"] + back and board.speeds == [1, 0])
        check(what + ": the card is given back", board.events.count("take") <= board.events.count("give"))
        check(what + ": noted", why in board.last())
        check(what + ": soon", board.took < 40_000)
    undone("no boot ROM", "not started", no_rom=1)
    undone("a deaf one", "does not take", deaf=1)
    undone("nothing arrives whole", "link", spoil_all=1)
    undone("not whole in memory", "whole", spoil_image=1)
    undone("the player crashes", "not asked", crash=1)
    undone("the player says nothing", "not asked", mute=1)
    undone("no room", "too large for", room=50_007)
    check("just room", board.run(core, program, game, room=50_008) == 0)
    undone("not a game", "does not take the game", refuse=1)
    reads = C.c_uint.in_dll(lib, "reads")
    board.run(core, program, game)
    total = reads.value
    undone("a read error at the end", "cannot be read", faults={"fail_read": total})

    def refused(what, why, core=core, program=program, game=game, **more):
        check(what, board.run(core, program, game, **more) == 1)
        check(what + ": untouched", not {"erase", "reload", "tinynes"} & set(board.events))
        check(what + ": told", why in board.said)
    for at in (0, 5, 9, 13, 17):
        refused("a changed head", "not one", program=program[:at] + bytes([program[at] ^ 1]) + program[at + 1:])
    refused("a changed player", "damaged", program=program[:-1] + bytes([program[-1] ^ 1]))
    refused("a player cut short", "cut short", program=program[:-5000])
    refused("a core for a player", "not one", program=core)
    refused("no game", "empty", size=0)
    refused("a large game", "too large", size=(2 << 20) + 1)
    refused("a game cut short", "cannot be read", cut=1)
    check("a player without a game", board.run(core, program, game, skip=("game",)) == 1 and board.events == [])
    check("only a core after a game", board.run(core, program, game) == 0 and
          board.run(core, program, game, skip=("program", "game")) == 0 and board.events == loaded[:-1])


def main():
    folder = tempfile.mkdtemp()
    check.count = 0
    try:
        if sys.argv[1:] != ["--mutants"]:
            try:
                test(build(folder))
            except Failed as why:
                print(f"FAIL: {why}")
                return 1
            print(f"PASS: {check.count} checks")
            return 0
        missed, running = 0, {}
        for change in MUTANTS + [None] * ATONCE:
            if change:
                lib = build(folder, change)
                sys.stdout.flush()
                pid = os.fork()     # one may crash or hang
                if pid == 0:
                    code = 2
                    try:
                        test(lib)
                        code = 0
                    except Failed as why:
                        print(f"caught by '{why}': {change[1]!r}", flush=True)
                        code = 1
                    finally:
                        os._exit(code)
                running[pid] = change
            if not running or change and len(running) < ATONCE:
                continue
            pid, status = os.wait()
            change = running.pop(pid)
            if os.WIFSIGNALED(status) or os.WEXITSTATUS(status) == 7:
                print(f"caught by a crash or a hang: {change[1]!r}")
            elif os.WEXITSTATUS(status) != 1:
                missed += 1
                print(f"MISSED: {change[1]!r}")
        print("FAIL" if missed else "PASS", f"{len(MUTANTS) - missed}/{len(MUTANTS)} caught")
        return missed != 0
    finally:
        shutil.rmtree(folder)


if __name__ == "__main__":
    sys.exit(main())
