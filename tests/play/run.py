#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run what the BL616 does to play a game, bl616/src/play.c, on the PC, against
a TinyNES or TinyGBC that takes programs as its boot ROM does, a TinySNES that takes frames, and an
EspressoN64 that takes its game as n64_sys.v does.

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
    ("play.c", "answer != NAK || attempt == TRIES", "true"),
    ("play.c", "answer != NAK || attempt == TRIES", "answer != NAK"),
    ("play.c", "return NAK; // and this was why", "return 0;"),
    ("play.c", "return reply(CHECK_MS) ? ", "return false ? "),
    ("play.c", "    card_give();\n    const bool resumed", "    const bool resumed"),
    ("play.c", '"TinyGBC "', '"TinyXXX "'),
    ("play.c", '{ "WANT ", "SETTINGS WANT ", "LOAD", NULL }', '{ "WANT ", "LOAD", NULL }'),
    ("play.c", "FILE_STATE, FILE_CLOCK }", "FILE_CLOCK, FILE_STATE }"),
    ("play.c", 'which != KEPT_STATE;', 'which == KEPT_BATTERY;'),
    ("play.c", ' || said("RTC DONE")', ''),
    ("play.c", "        drop(&s_kept[which]);\n        had = room(&s_saving.kept, size);", "        drop(&s_kept[which]);"),
    ("play.c", "if (s_give_size[i] > PLAY_SAVE_MOST)", "if (false)"),
    ("play.c", "which != KEPT_STATE && s_kept[KEPT_STATE].piece[0]", "false"),
    ("play.c", "    s_lost[which] = !had;\n", ""),
    ("play.c", "    memset(s_lost, 0, sizeof(s_lost));\n", ""),
    ("play.c", '"GB STATE LOAD ", ', ''),
    ("core.c", " : *argv[1] == 's' ? FILE_STATE : FILE_CLOCK", " : FILE_STATE"),
    ("play.c", "gone && now - s_heard.frame_ms > gone", "false"),
    ("play.c", "now - s_heard.frame_ms > gone", "now - start > gone"),
    ("play.c", "strtoul(room, NULL, 16) < GAME_HEAD + s_game_size", "false"),
    ("play.c", "if (frame_likely(byte, len))", "if (true)"),
    ("play.c", "case 0x20: return len >= 2 && len <= 129;", ""),
    ("play.c", "*flash = !gone;", "*flash = true;"),
    ("play.c", "*flash = !gone;", "*flash = false;"),
    ("play.c", "    play_uart(false);\n", ""),
    ("play.c", "    card_give();\n    play_uart(false);", "    play_uart(false);"),
    ("play.c", "put(s->first + 4, s_game_size);", ""),
    ("play.c", "if (ms && now - start > ms)", "if (false)"),
    ("play.c", "s->used += n;", "s->used += n + 1;"),
    ("core.c", "s_file = FILE_GAME;", ""),
    ("core.c", "s_tag = strtoul(argv[3], NULL, 16);", ""),
    ("core.c", "*argv[1] == 'b' ? FILE_BATTERY :", "*argv[1] == 'x' ? FILE_BATTERY :"),
    ("core.c", "        play_forget();\n", ""),
    ("core.c", "        s_wrong = NULL;\n", ""),
    ("core.c", "s_files[i].count = s_sizes[i] = 0;", "s_files[i].count = 0;"),
    ("play.c", "    play_forget();\n    for (unsigned", "    for (unsigned"),
    ("play.c", 'return i == KEPT_BATTERY ? "the save on the card is not this game\'s" : NULL;', "return NULL;"),
    ("play.c", "if (size != room)", "if (false)"),
    ("play.c", ' || strstr(end, "BLANK")', ""),
    ("play.c", "size > PLAY_SAVE_MOST || strstr", "strstr"),
    ("play.c", "s_saving.have == s_saving.kept.size &&", "true &&"),
    ("play.c", "kept_crc(&s_saving.kept) == s_saving.kept.crc", "true"),
    ("play.c", "if (s_saving.have >= s_saving.kept.size)", "if (s_saving.have > s_saving.kept.size)"),
    ("play.c", "s_heard.head[3] == 0x20 && hear_text(byte)", "hear_text(byte)"),
    ("play.c", "    saving_stop();\n    memset(s_lost", "    memset(s_lost"),
    ("play.c", "    s_settings_size = 0;\n", ""),
    ("core.c", "s_files[i].count = s_sizes[i] = 0;", "s_files[0].count = 0;"),
    ("core.c", "        s_busy = false;\n        bool flash;", "        bool flash;"),
    ("core.c", "    s_resume = false;\n", ""),
    ("core.c", "    play_settings(NULL);\n", ""),
    ("core.c", '"settings") && argc == 3 && s_open', '"settings") && argc == 3'),
    ("core.c", "return !play_settings(argv[2]);", "return play_settings(argv[2]), 0;"),
    ("play.c", "digits > 2 * sizeof(s_settings) || ", ""),
    ("play.c", " || strspn(hex, \"0123456789abcdef\") != digits", ""),
    ("play.c", "{ hex[2 * s_settings_size], hex[2 * s_settings_size + 1], 0 }", "{ hex[2 * s_settings_size + 1], hex[2 * s_settings_size], 0 }"),
    ("core.c", " && s_files[FILE_STATE].count) {", ") {"),
    ("play.c", "!s_resume || resume()", "true"),
    ("play.c", "!s_resume || resume()", "resume()"),
    ("play.c", "0x09, 0x18, 0, 0, 0", "0x09, 0x08, 0, 0, 0"),
    ("play.c", "    play_write(none, sizeof(none));\n", ""),
    ("play.c", "while (!answered && play_ms() - start < RESUME_MS) {", "while (!answered) {"),
    ("play.c", "while (!answered && play_ms() - start < RESUME_MS) {", "while (play_ms() - start < RESUME_MS) {"),
    ("play.c", 'answered && strstr(s_heard.line, "LOAD OK")', "answered"),
    ("play.c", "answer, PRESS_MS, 0)", "answer, 10 * PRESS_MS, 0)"),
    ("play.c", "s_game_size > PLAY_WHOLE_MOST", "false"),
    ("play.c", "if (s_settings_size != CHOSEN)", "if (false)"),
    ("play.c", "sizes[FILE_BATTERY] != save", "false"),
    ("play.c", "return save && !room(&s_room, save) ?", "return !room(&s_room, save) && false ?"),
    ("play.c", "len == 4 : byte == 0x21", "true : byte == 0x21"),
    ("play.c", "if (attempt == TRIES)\n                return false;", "if (attempt == 1)\n                return false;"),
    ("play.c", "                while (hear_frame())\n                    ;\n", ""),
    ("play.c", "if (crc == (s_reply[n] << 8 | s_reply[n + 1]))", "if (true)"),
    ("play.c", "memset(data + 3, 0xff, n);", "memset(data + 3, 0, n);"),
    ("play.c", "if (read_save(size) && kept_crc(&s_room) == crc) {", "if (read_save(size)) {"),
    ("play.c", "    frame(FRAME_MAP, s_settings, 6);\n", ""),
    ("play.c", "    frame(FRAME_VOLUME, s_settings + 7, 2);\n", ""),
    ("play.c", "    core_wait(DRAIN_MS);\n", ""),
    ("play.c", "    card_give();\n    hold_core(false);", "    hold_core(false);"),
    ("play.c", 'play_say("TinySNES is left");\n            hold_core(true);', 'play_say("TinySNES is left");'),
    ("play.c", "if (s_room.crc != s_give_crc[KEPT_BATTERY]) {", "if (true) {"),
    ("play.c", "if (play_ms() - s_heard.frame_ms > GONE_MS) {\n            *gone = true;", "if (play_ms() - s_heard.frame_ms > GONE_MS) {"),
    ("play.c", "!(s_reply[0] & 0x80)", "!(s_reply[1] & 0x80)"),
    ("core.c", "(s_files[FILE_PROGRAM].count && !s_files[FILE_GAME].count)", "false"),
    ("play.c", "s_game_size > PLAY_N64_MOST || ", ""),
    ("play.c", "word(head + 4) != s_game_size - N64_HEAD", "false"),
    ("play.c", "    s_n64 = false;\n", ""),
    ("play.c", "play_uart(!s_n64);", "play_uart(true);"),
    ("play.c", "stopped = left && hear() >= 0;", "stopped = false;"),
    ("play.c", "attempt < N64_TRIES", "attempt < 1"),
    ("play.c", "if (got == 1 && !stopped)", "if (got >= 0)"),
    ("play.c", "*gone = stopped;", "*gone = false;"),
    ("play.c", "    card_give();\n    if (wrong || *gone)", "    if (wrong || *gone)"),
    ("play.c", "s_settings_size != N64_CHOSEN || ", ""),
    ("play.c", " || s_settings[0] >= sizeof(n64_saves) / sizeof(*n64_saves)", ""),
    ("play.c", "set[4 + N64_CHOSEN] -= s_settings[i];", ""),
    ("play.c", "if (taken == 1)", "if (false)"),
    ("play.c", "n64_set() == 0 && n64_card(gone)", "false"),
    ("play.c", "if (alone && !strstr(s_heard.line, \"N64\"))", "if (false)"),
    ("play.c", "            tell[12] -= tell[i];", "            ;"),
    ("play.c", "put(tell + 4, first);", "put(tell + 4, first + 1);"),
    ("play.c", "if (count > left)", "if (false)"),
    ("play.c", "        *gone = got == -2;\n", ""),
    ("play.c", "if ((!there || save) && !card_take())", "if (!there && !card_take())"),
    ("play.c", "if ((!there || save) && !card_take())", "if (!card_take())"),
    ("core.c", "    if (run >= s_files[file].count)\n        return false;\n", ""),
    ("play.c", "memset(block, 0xff, N64_BLOCK);", "memset(block, 0, N64_BLOCK);"),
    ("play.c", "else if (++tries == TRIES) {", "else if (false) {"),
    ("play.c", "if (have == sizeof(block) && n64_sum(block) == (block[N64_BLOCK] | block[N64_BLOCK + 1] << 8))", "if (have == sizeof(block))"),
    ("play.c", 'play_write("-", 1);', ";"),
    ("play.c", "    s_whole &= to != &s_room;\n", ""),
    ("play.c", "    room(&s_next, save);\n", ""),
    ("play.c", "kept->piece[at / PLAY_PIECE][at % PLAY_PIECE] = *data++;", "kept->piece[0][at % PLAY_PIECE] = *data++;"),
    ("play.c", "crc = crc32_update(crc, kept->piece[at / PLAY_PIECE]", "crc = crc32_update(crc, kept->piece[0]"),
    ("play.c", "        s_next = last;\n", ""),
    ("core.c", "command_write(it->piece[at / PLAY_PIECE]", "command_write(it->piece[0]"),
    ("core.c", "it->size - at < PLAY_PIECE ? it->size - at : PLAY_PIECE", "PLAY_PIECE"),
    ("play.c", "s_cut = said == N64_SAVE;\n    if (!s_cut)", "if (said != N64_SAVE)"),
    ("play.c", "if (!s_give_size[KEPT_BATTERY] || s_room.crc != s_give_crc[KEPT_BATTERY]) {", "if (true) {"),
    ("play.c", "        s_home |= i == N64_HOME;\n", ""),
    ("play.c", "if (save && !s_home && now - looked >= N64_LOOK_MS) {", "if (false) {"),
    ("play.c", "if (save && !s_home && now - looked >= N64_LOOK_MS) {", "if (now - looked >= N64_LOOK_MS) {"),
    ("play.c", "for (int attempt = 0; save && attempt < TRIES; attempt++) {", "for (int attempt = 0; false; attempt++) {"),
    ("play.c", '            play_write("?", 1);\n', ""),
    ("play.c", "if (now - heard > GONE_MS) {", "if (false) {"),
    ("play.c", "if (now - heard > GONE_MS) {\n            *gone = true;", "if (now - heard > GONE_MS) {"),
]
PROGRAM_AT = 0x40000000
CLOCK_AT = 0x40380a40
GAME_AT = 0x40300010
BATTERY_AT, STATE_AT, SETTINGS_AT = 0x40361000, 0x40362f08, 0x40090d98
HOME_R, RELEASED = bytes.fromhex("aa00050918000000"), bytes.fromhex("aa00050900000000")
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




class Player:
    """Its core, from the load on: the boot ROM, then the player. What it says
    is a list of (time, bytes)."""

    def __init__(self, now, **ways):
        self.now, self.ways = now, dict(ways)
        self.name, self.short = self.way("name", "TinyNES"), self.way("name", "TinyNES")[4:].replace("GBC", "GB")
        self.out, self.box = [], {}
        self.input, self.expects, self.block = b"", "header", None
        self.running = self.linked = False
        self.dead_at = None
        self.last_in = now
        self.said = now
        self.next_line = now + 300
        self.spoiled = self.noise = 0
        self.plays_at = 1 << 32
        self.asks, self.ask_until = [], None
        self.pads, self.answered = [], False    # what the link pressed, and when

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
        if self.now >= self.plays_at:
            return self.press(data)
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
                    self.say(b"\x06", min(self.size // 200, 500))
                    self.loaded()

    def press(self, data):
        """In a game its core takes frames, and this one a Bluetooth pad's."""
        self.pads.append((self.now, data))
        answer = self.way("answer", "OK F=0 FROM=900 US=800")
        if data != HOME_R or self.answered or not answer:
            return
        self.answered = True
        line = f"{self.name} {self.short} STATE LOAD {answer}\r\n".encode()
        self.out.append((self.now + self.way("slow", 20), b"\xaa" + struct.pack(">HB", len(line) + 1, 0x20) + line))
        self.out.sort(key=lambda said: said[0])

    def loaded(self):
        self.text(f"{self.name} RUN {self.address:08x}")
        if not self.running:
            self.running = True
            if self.way("crash"):
                self.text("BAD TRAP C=00000002 P=40000000 V=00000000")
                return self.rom(500)
            if self.way("mute"):
                return
            if self.name == "TinyGBC":      # twice, as it does
                self.asks = [("SETTINGS", SETTINGS_AT, self.way("takes"))] * 2 + ["game"]
                return self.ask()
            return self.ask_game()
        if self.way("refuse"):
            self.text(f"{self.name} {self.short} BAD CART")
            self.text(f"{self.name} EXIT 1")
            return self.rom(400)
        if self.address == GAME_AT:
            self.text(f"{self.name} {self.short} ZIP Game.nes 40976")
            self.asks = [("NVRAM", BATTERY_AT, self.way("battery"))] * bool(self.way("battery")) + [
                ("STATE", STATE_AT, self.way("state", 13_843))] + [("RTC", CLOCK_AT, self.way("clock"))] * bool(self.way("clock")) + [
                ("SETTINGS", SETTINGS_AT, self.way("takes", 20))] * (self.name == "TinyNES")
        elif self.address == BATTERY_AT:
            self.text(f"{self.name} NVRAM GOT {self.size} {self.crc:08x}")
        self.ask()

    def ask_game(self):
        self.ask_until = None
        self.text(f"{self.name} WANT {GAME_AT:08x} {self.way('room', (2 << 20) + 8):08x}", 100)

    def ask(self):
        """For the next thing, once the last has come or a second has gone."""
        if self.asks == ["game"] or self.asks and self.asks[-1] == "game" and SETTINGS_AT in self.box:
            self.asks = []
            return self.ask_game()
        if self.asks:
            what, address, size = self.asks.pop(0)
            self.text(f"{self.name} {what} WANT {address:08x} {size:08x}")
            self.ask_until = self.said + 1000
            return
        self.ask_until = None
        self.play()

    def saved(self, kind, data, crc=None):
        """As the player has it: a state as bytes, 256 a frame, in frames of
        text that end at 128 bytes or a line feed; a battery in lines of hex."""
        crc = zlib.crc32(data) if crc is None else crc
        for _ in range(2):
            self.text(f"{self.name} STATE BEGIN" if kind == "state" else f"{self.name} NVRAM BEGIN", 16)
        if kind == "state":
            self.text(f"{self.name} STATE DATA {len(data)} {crc:08x}", 16)
            lost = self.way("lose")
            while data:
                n = min(data.find(b"\n") + 1 or 128, 128)
                part, data = data[:n], data[n:]
                if lost and len(data) < 5000:
                    lost, part = 0, part[1:]
                if part:
                    self.say(b"\xaa" + struct.pack(">HB", len(part) + 1, 0x20) + part, 8)
                if self.way("reconfig") == 2 and len(data) < 3000:
                    return False
            self.text(f"{self.name} {self.short} STATE SENT")
            return True
        what = "RTC" if kind == "clock" else "NVRAM"
        self.text(f"{self.name} {what} SAVE {len(data)} {crc:08x}" + " BLANK" * (data == data[:1] * len(data)), 4)
        for at in range(0, len(data), 32):
            self.text(data[at:at + 32].hex(), 4)
        if self.way("extra"):
            self.text("00" * 32, 4)
        self.text(f"{self.name} {what} DONE {crc:08x}", 4)
        return True

    def play(self):
        self.text(f"{self.name} LINK")
        self.linked, self.plays_at = True, self.said
        for data in self.way("states", []):
            if not self.saved("state", data, self.way("state_crc", None)):
                return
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
        self.text(f"{self.name} {self.short} FRAMES=3600 AVG=8000")
        if self.way("leaves", None):
            self.saved("battery", self.ways["leaves"])
        if self.way("leaves_clock"):
            self.saved("clock", self.ways["leaves_clock"])
        self.text(f"{self.name} EXIT 0")
        self.linked = False
        self.rom(0)

    def rom(self, after):
        self.running = False
        self.say(f"\r\n{self.name} AE350 boot ROM\r\n".encode(), after)
        self.next_line = self.said + 100

    def read(self, most):
        if self.ask_until and self.now >= self.ask_until and self.expects == "header" and not self.input:
            self.ask()
        if self.way("reconfig") and self.linked and self.now > self.said + 500:
            # EspressoOS, at another speed.
            if self.noise == self.now:
                return b""
            self.noise = self.now
            return random.Random(self.now).randbytes(min(most, 40))
        if self.dead_at is None and not self.running and self.expects == "header" and self.now >= self.next_line:
            self.next_line = self.now + 1000
            if not self.way("no_rom") and not self.input:
                self.text(f"{self.name} AE350 C OK UNC=0491d418 CAC=001f696a")
                self.text(f"{self.name} SDRAM OK 32M")
                self.text(f"{self.name} LOAD")
        data = b""
        while self.out and self.out[0][0] <= self.now and len(data) + len(self.out[0][1]) <= most:
            data += self.out.pop(0)[1]
        return data


def crc16(data):
    crc = 0xffff
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = (crc << 1 ^ (0x1021 if crc & 0x8000 else 0)) & 0xffff
    return crc


class Whole:
    """TinySNES, as its iosys_bl616.v has it: frames both ways, and the cartridge's memory
    only while it is held in reset."""
    box, pads = {}, []

    def __init__(self, now, **ways):
        self.now, self.ways, self.out, self.input = now, ways, [], b""
        self.held, self.game = False, b""
        self.memory = bytearray(random.Random(3).randbytes(1 << 17))
        self.settings, self.log, self.asked = {}, [], 0
        self.next_pads, self.next_report = now + 700, now + 720
        self.plays_at, self.game_at = 1 << 32, 0
        self.runs = False
        if self.way("noise"):
            self.out = [(now, b"\xaa\x7f\xff\x03" * 3)]

    def way(self, name, default=0):
        return self.ways.get(name, default)

    def say(self, type, data, after=0):
        self.out.append((self.now + after, b"\xaa" + struct.pack(">HB", len(data) + 1, type) + data))

    def take(self, data):
        self.input += data
        while len(self.input) >= 4:
            check("only frames", self.input[0] == 0xaa)
            size = struct.unpack(">H", self.input[1:3])[0]
            check("no longer than the core takes", size < 2048)
            if len(self.input) < size + 3:
                return
            type, data, self.input = self.input[3], self.input[4:size + 3], self.input[size + 3:]
            self.frame(type, data)

    def frame(self, type, data):
        if type == 6:
            if data[0] and not self.held:
                self.log.append("held")
                self.game = self.game if self.runs else b""
                self.held_at = self.now
            elif not data[0]:
                check("the last of it has arrived", self.now - self.game_at >= 400)
                self.log.append("runs")
                self.runs, self.plays_at = True, self.now
                self.ends = self.now + self.way("minutes", 1) * 60_000
                if self.way("leaves"):
                    self.memory[:len(self.ways["leaves"])] = self.ways["leaves"]
            self.held = bool(data[0])
        elif type == 7:
            check("held a while before", self.held and self.now - self.held_at >= 40)
            self.game += data
            self.game_at = self.now
        elif type == 0x18:
            if self.held:
                at = int.from_bytes(data[:3], "big")
                self.memory[at:at + len(data) - 3] = data[3:]
                if self.way("spoil_write"):
                    self.ways["spoil_write"] -= 1
                    self.memory[at] ^= 1
        elif type == 0x19:
            self.asked += 1
            at, n = int.from_bytes(data[:3], "big"), data[3]
            if not self.held or n > 250:
                return self.say(type, b"")
            part = bytes(self.memory[at:at + n])
            reply = part + struct.pack(">H", crc16(b"\x19" + part))
            if self.way("spoil_all") or self.asked in self.way("spoil", ()):
                reply = bytes([reply[0] ^ 1]) + reply[1:]
            if self.asked in self.way("mute", ()):
                return
            self.say(type, reply, 350 if self.asked in self.way("slow", ()) else 1)
        else:
            self.settings[type] = data

    def read(self, most):
        if self.way("reconfig") and self.runs and self.now > self.ends:
            return b""
        while not self.way("deaf") and self.next_report <= self.now:
            self.say(0x21, b"\xaa\x00\x05\x03\x80\x80")
            self.next_report += 20
        if not self.way("deaf") and self.next_pads <= self.now:
            self.next_pads = self.now + 500
            leaving = self.runs and not self.way("reconfig") and self.now > self.ends
            self.say(3, b"\x80\x04\0\0" if leaving else b"\x00\xff\xff\xff")
        self.out.sort(key=lambda said: said[0])
        data = b""
        while self.out and self.out[0][0] <= self.now and len(data) + len(self.out[0][1]) <= most:
            data += self.out.pop(0)[1]
        return data


class N64:
    """EspressoN64's core, as its n64_sys.v and n64_save.v have it: text and blocks, at EspressoOS's speed."""
    box, pads = {}, []
    SAVES = [0, 1, 4, 64, 192, 256]     # blocks, by kind

    def __init__(self, now, sectors=None, **ways):
        self.now, self.ways, self.out, self.input = now, ways, [], b""
        self.sectors, self.told = sectors, 0         # the card, and how many pieces of it came
        self.waits = None           # since when for the next
        self.next_line, self.last_in = now + 500, now
        self.size = None            # of the game that is coming
        self.game, self.asked, self.games = bytearray(), 0, 0
        self.plays_at = 1 << 32
        self.stopped = None         # when RECONFIG was pressed
        self.typed = b""            # what EspressoOS got after that
        self.kind, self.map, self.sets = 0, None, 0
        self.filling = self.giving = None       # which block goes in or out
        self.saved, self.first, self.changed = bytearray(), None, False
        self.spoilt = self.looks = self.fetches = 0
        self.home_at = self.left_at = None
        self.writes = []            # what the game saves, and when after its start
        self.part = b""

    def way(self, name, default=0):
        return self.ways.get(name, default)

    def say(self, text, after=0):
        self.out.append((self.now + after, text if isinstance(text, bytes) else text.encode()))

    def play(self):
        self.plays_at, self.ends = self.now, self.now + self.way("minutes", 1) * 60_000
        self.first = bytes(self.saved)
        self.writes = [(self.now + at, data) for at, data in self.way("writes", [])]
        if self.way("home"):
            self.home_at = self.now + self.way("home")

    def give(self):
        """A block out, sometimes wrong or short."""
        if self.fetches == self.way("cut_fetch") and self.giving == 1:
            self.ends = self.now
            return
        data = bytes(self.saved[512 * self.giving:512 * self.giving + 512])
        data += struct.pack("<H", sum(data) & 0xffff)
        self.spoilt += 1
        if self.way("spoil_out") and (self.spoilt % self.way("spoil_out") == 0):
            data = data[:100] + data[101:] if self.spoilt % 2 else data[:200] + bytes([data[200] ^ 1]) + data[201:]
        self.say(b"<" + data)

    def playing(self, data):
        for byte in data:
            byte = bytes([byte])
            if self.giving is not None:
                if byte == b"+":
                    self.giving += 1
                    if self.giving < self.SAVES[self.kind]:
                        self.give()
                    else:
                        self.giving = None
                        self.say("N64 save end\r\n")
                elif byte == b"-":
                    self.give()
            elif byte == b"?":
                self.asked += 1
                if not self.way("mute"):
                    # What a game says has no end of a line, and may look like it.
                    self.say(self.way("says", "") + "N64ST " + "0123456789abcdef0123456789abcdef01234567" + "\r\n")
            elif byte == b"V":
                self.looks += 1
                if self.looks == self.way("misses"):
                    continue
                if not self.changed:
                    self.say("N64 save no \r\n")
                else:
                    self.changed, self.giving = False, 0
                    self.fetches += 1
                    self.say("N64 save is \r\n")
                    self.give()
            else:
                raise Failed(f"only questions, not {byte}")

    def fill(self, data):
        self.part += data
        if len(self.part) < 514:
            return
        check("no more than a block", len(self.part) == 514)
        block, self.part = self.part, b""
        self.spoilt += 1
        if sum(block[:512]) & 0xffff != struct.unpack("<H", block[512:])[0] or self.way("spoil_in") and self.spoilt % self.way("spoil_in") == 0:
            self.say("!")
            return
        self.saved += block[:512]
        self.filling += 1
        if self.filling < self.SAVES[self.kind]:
            self.say(">")
        else:
            self.say("N64 save ok \r\n")
            self.filling = None
            self.play()

    def take(self, data):
        if self.stopped is not None:
            self.typed += data if self.now > self.stopped + 3000 else b""
            return
        self.last_in = self.now
        if self.plays_at <= self.now:
            self.playing(data)
            return
        if self.filling is not None:
            self.fill(data)
            return
        if self.size is None:
            self.input += data
            at = self.input.find(b"N64C")
            if at >= 0 and len(self.input) >= at + 14 and not self.way("old"):
                setting, self.input = self.input[at + 4:at + 14], self.input[at + 14:]
                self.sets += 1
                if sum(setting) & 0xff or self.sets <= self.way("misses_set"):
                    self.say("N64 set bad \r\n")
                else:
                    self.kind, self.map = setting[0], setting[1:9]
                    self.say("N64 set ok  \r\n")
            if self.way("card") and self.card():
                return
            at = self.input.find(b"N64R")
            if at < 0 or len(self.input) < at + 12:
                return
            self.size, self.sum = struct.unpack("<II", self.input[at + 4:at + 12])
            self.game, data = bytearray(), self.input[at + 12:]
            self.games += 1
        if self.way("loses") >= self.games and not self.game:
            data = data[1:]
        self.game += data
        if len(self.game) > self.way("reconfig_at", 1 << 32):
            self.stopped = self.now
            self.say("EspressoTang boot ROM\r\n", 3000)
            return
        if len(self.game) >= self.size:
            if sum(self.game) & 0xffffffff == self.sum:
                self.say("N64 rom ok  \r\n")
                if self.kind:
                    self.filling, self.saved = 0, bytearray()
                    if not self.way("never_asks"):
                        self.say(">", 1)
                else:
                    self.play()
            else:
                self.bad()

    def card(self):
        """It reads the game itself: whether it is at it."""
        at = self.input.find(b"N64D")
        if at < 0:
            return self.told > 0
        if len(self.input) < at + 13:
            return True
        words, self.input = self.input[at + 4:at + 13], b""
        check("the card's piece has its sum", sum(words) & 0xff == 0)
        first, count = struct.unpack("<II", words[:8])
        self.told += 1
        self.waits = None
        if self.told == self.way("card_bad"):
            self.say("N64 card bad\r\n")
            self.told, self.game, self.next_line = -1000, bytearray(), self.now + 500
            return True
        self.say("N64 card on \r\n")
        if self.told == self.way("card_reconfig"):
            self.stopped = self.now
            self.say("EspressoTang boot ROM\r\n", 3000)
            return True
        ms = 20 + count // 16
        self.game += self.sectors(first, count)
        whole = struct.unpack("<I", self.game[4:8])[0] + 12
        self.next_line = self.now + (1 << 30)
        if self.told == self.way("card_stops"):
            self.say("N64 rom bad \r\n", 500)
            self.told, self.game, self.next_line = -1000, bytearray(), self.now + 1000
        elif len(self.game) < whole:
            self.say("N64 card ok \r\n", ms)
            self.waits = self.now + ms
        else:
            check("the card's game is whole", self.game[:4] == b"N64R" and len(self.game) - whole < 512)
            self.game, self.size = self.game[12:whole], whole - 12
            self.games += 1
            self.now += ms
            self.say("N64 rom ok  \r\n")
            if self.kind:
                self.filling, self.saved = 0, bytearray()
                self.say(">", 1)
            else:
                self.play()
        return True

    def bad(self):
        self.say("N64 rom bad \r\n")
        self.size, self.input, self.next_line = None, b"", self.now + 500

    def read(self, most):
        if self.stopped is None and self.plays_at <= self.now:
            if self.now > self.ends:
                self.stopped, self.out = self.now, []
                self.say("EspressoTang boot ROM\r\n", 3000)
            while self.writes and self.now >= self.writes[0][0]:
                _, (at, new) = self.writes.pop(0)
                self.saved[at:at + len(new)] = new
                self.changed = True
            if self.home_at and self.now >= self.home_at and self.giving is None and self.stopped is None:
                self.left_at = self.left_at or self.now
                self.home_at = self.now + 500
                self.say("N64 home    \r\n")
        if self.stopped is None and self.size is not None and self.filling is None and self.plays_at > self.now and self.now - self.last_in >= 500:
            self.bad()
        if self.waits and self.now - self.waits >= 500:
            self.waits, self.told, self.game = None, -1000, bytearray()
            self.bad()
        if self.stopped is None and self.size is None and self.now >= self.next_line and not self.way("deaf"):
            self.next_line = self.now + 500
            self.say("N64 ready   \r\n")
        data = b""
        while self.out and self.out[0][0] <= self.now and len(data) < most:
            at, said = self.out.pop(0)
            data, left = data + said[:most - len(data)], said[most - len(data):]
            if left:
                self.out.insert(0, (at, left))
        return data


class Board:
    def __init__(self, lib):
        self.lib, self.nes, self.ways, self.speeds = lib, None, {}, []
        self.now = C.c_uint.in_dll(lib, "now_ms")

        @C.CFUNCTYPE(None, C.c_int)
        def uart(tinynes):
            self.speeds.append(tinynes)
            if tinynes:
                self.nes = (Whole if self.whole else Player)(self.now.value, **self.ways)
            elif self.n64 and self.nes is None:
                self.nes = N64(self.now.value, self.sectors, **self.ways)

        @C.CFUNCTYPE(C.c_uint, C.POINTER(C.c_ubyte), C.c_uint)
        def read(to, most):
            if self.now.value > self.end:
                os._exit(7)     # it hangs; there is no way out through C
            self.nes.now = self.now.value
            data = self.nes.read(most)
            if self.nes.plays_at < self.now.value and not self.nes.out == [] and C.c_int.in_dll(lib, "card_mine").value:
                self.card_kept = True
            if data:
                C.memmove(to, data, len(data))
            return len(data)

        @C.CFUNCTYPE(None, C.POINTER(C.c_ubyte), C.c_uint)
        def write(data, count):
            self.nes.now = self.now.value
            self.nes.take(C.string_at(data, count))
            if self.n64:
                self.now.value += count // 500      # as long as it takes
        self.keep = uart, read, write

        def sectors(first, count):
            check("the card is the core's", not C.c_int.in_dll(lib, "card_mine").value)
            return self.disk.raw[512 * first:512 * (first + count)]
        self.sectors = sectors
        for name, function in zip(("on_uart", "on_read", "on_write"), self.keep):
            C.c_void_p.in_dll(lib, name).value = C.cast(function, C.c_void_p).value

    def command(self, *words):
        argv = (C.c_char_p * (len(words) + 2))(b"core", *[str(w).encode() for w in words], None)
        return self.lib.core_command(len(words) + 1, argv)

    def text(self, name):
        return (C.c_char * 1024).in_dll(self.lib, name).value.decode()

    def kept(self):
        """What it has for EspressoOS: {kind: bytes}, and what went wrong."""
        lib, found, wrong = self.lib, {}, None
        C.c_char.in_dll(lib, "printed").value = b"\0"
        check("asked", self.command("kept") == 0)
        for line in self.text("printed").splitlines():
            kind, rest = line.split(" ", 1)
            if kind == "wrong":
                wrong = rest
                continue
            tag, size, crc = rest.split()
            C.c_uint.in_dll(lib, "written_len").value = 0
            check("its bytes", self.command("kept", kind) == 0)
            data = bytes((C.c_ubyte * C.c_uint.in_dll(lib, "written_len").value).in_dll(lib, "written"))
            check("as it says", (tag, int(size), int(crc, 16)) == ("cafe0123", len(data), zlib.crc32(data)))
            found[kind] = data
        return found, wrong

    def run(self, core, program, game, seed=1, size=None, cut=0, faults={}, skip=(), saves={}, resume=False, settings=None, **ways):
        lib, rng = self.lib, random.Random(seed)
        disk, places = b"", []
        for content in (core, program, game, *saves.values()):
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
        places[2][-1] += ways.get("more", 0)
        lib.host_reset()
        self.speeds.clear()
        self.whole, self.n64 = "program" in skip, game[:4] == b"N64R"
        self.card_kept = False
        self.nes, self.ways, self.end = None, ways, self.now.value + LIMIT + 60_000 * ways.get("minutes", 1)
        self.disk = C.create_string_buffer(disk, len(disk))
        C.c_void_p.in_dll(lib, "disk").value = C.addressof(self.disk)
        C.c_uint.in_dll(lib, "disk_sectors").value = len(disk) // 512
        for name, value in faults.items():
            C.c_int.in_dll(lib, name).value = value
        self.command("begin")
        for name, runs in zip(("core", "program", "game", *saves), places):
            if name in skip:
                continue
            if name in saves:
                check(name, self.command(name, len(saves[name])) == 0)
            elif name != "core":
                check(name, self.command(*([name] + [len(game) if size is None else size, "cafe0123"] * (name == "game"))) == 0)
            check("add " + name, self.command("add", *runs) == 0)
        if settings:
            check("settings", self.command("settings", settings.hex()) == 0)
        if resume:
            check("resume", self.command("resume") == 0)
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

    for size in (1, 511, 512, 8184, 8185, 40_976, 2 << 20, 4 << 20):
        game = rng.randbytes(size)
        check(f"a game of {size}", board.run(core, program, game, seed=size, room=(4 << 20) + 8) == 0)
        check("the player, whole", board.nes.box.get(PROGRAM_AT) == body)
        check("the game, whole", board.nes.box.get(GAME_AT) == b"TNR1" + struct.pack("<I", size) + game)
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

    check("damaged blocks", board.run(core, program, game, spoil=5) == 0 and board.nes.box.get(PROGRAM_AT) == body)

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

    # What is saved, both ways.
    battery, state, state2 = rng.randbytes(8192), rng.randbytes(13_843), rng.randbytes(13_843)
    old = {"battery": battery, "state": state}
    check("nothing saved", board.run(core, program, game) == 0 and board.kept() == ({}, None))
    check("no settings", SETTINGS_AT not in board.nes.box)
    check("saves given", board.run(core, program, game, saves=old, battery=8192) == 0)
    check("whole", board.nes.box.get(BATTERY_AT) == battery and board.nes.box.get(STATE_AT) == state)
    check("and not given back", board.kept() == ({}, None))
    quick = board.took
    check("a battery without a save", board.run(core, program, game, battery=8192) == 0 and BATTERY_AT not in board.nes.box)
    check(f"two seconds later: {board.took - quick}", 1700 < board.took - quick < 2200)
    check("in many pieces", board.run(core, program, game, seed=9, saves=old, battery=8192) == 0 and board.nes.box.get(STATE_AT) == state)
    check("a state of another size", board.run(core, program, game, saves={"state": state[:-1]}) == 0 and STATE_AT not in board.nes.box)
    undone("another game's save", "not this game's", saves=old, battery=2048)
    check("why, for later", "not this game's" in board.kept()[1])
    check("stored", board.command("stored") == 0 and board.kept() == ({}, None))

    left = bytes(range(256)) * 32
    check("a battery kept", board.run(core, program, game, saves=old, battery=8192, leaves=left) == 0 and board.kept() == ({"battery": left}, None))
    check("until it is stored", board.kept()[0] and board.command("stored") == 0 and board.kept() == ({}, None))
    check("an odd size", board.run(core, program, game, leaves=left[:1001]) == 0 and board.kept()[0] == {"battery": left[:1001]})
    check("a blank one is none", board.run(core, program, game, leaves=b"\xff" * 8192) == 0 and board.kept() == ({}, None))
    check("a line too many", board.run(core, program, game, leaves=left, extra=1) == 0 and board.kept() == ({}, None))
    check("the last state", board.run(core, program, game, states=[state, state2], leaves=left) == 0
          and board.kept() == ({"battery": left, "state": state2}, None))
    nasty = b"\r\nTinyNES LOAD\r\n\xaa\x00\x09\x03TinyNES NVRAM SAVE 5 1\r\n" * 99
    check("a state of any bytes", board.run(core, program, game, states=[nasty]) == 0 and board.kept()[0] == {"state": nasty}
          and board.took > 60_000)
    check("one byte lost", board.run(core, program, game, states=[state], lose=1) == 0 and board.kept() == ({}, None))
    check("a changed one", board.run(core, program, game, states=[state], state_crc=1) == 0 and board.kept() == ({}, None))
    check("and a battery after it", board.run(core, program, game, states=[state], lose=1, leaves=left) == 0
          and board.kept()[0] == {"battery": left})
    check("a state, then RECONFIG", board.run(core, program, game, states=[state], reconfig=1) == 0 and board.kept()[0] == {"state": state})
    check("RECONFIG in a state", board.run(core, program, game, states=[state, state2], reconfig=2) == 0)
    check("nothing half", board.kept() == ({}, None) and board.events[-1] == "espresso")
    check("no room for it", board.run(core, program, game, states=[state], leaves=left, faults={"no_memory": 9000}) == 1
          and board.kept() == ({"battery": left}, "there was no memory for the save state") and board.events[-3:] == back)
    check("none for a battery", board.run(core, program, game, leaves=left, faults={"no_memory": 100}) == 1
          and board.kept() == ({}, "there was no memory for the battery save"))
    check("a state makes room for a battery", board.run(core, program, game, states=[state], leaves=left, faults={"no_memory_at": 2, "no_memory_times": 1}) == 1
          and board.kept() == ({"battery": left}, "there was no memory for the save state"))
    huge = rng.randbytes((192 << 10) + 1)
    check("a huge one", board.run(core, program, game, states=[huge]) == 0 and board.kept() == ({}, None))
    board.run(core, program, game, leaves=left)
    check("a new game forgets the last", board.run(core, program, game) == 0 and board.kept() == ({}, None))

    # The settings the user has chosen, for that game.
    chosen = bytes([1, 0, 7, 6, 3, 2, 5, 4] + [7, 6, 5, 4, 3, 2, 1, 0] + [2, 0x17, 0x5f, 1])
    check("settings chosen", board.run(core, program, game, settings=chosen) == 0 and board.nes.box.get(SETTINGS_AT) == chosen)
    check("and not for the next", board.run(core, program, game) == 0 and SETTINGS_AT not in board.nes.box)
    check("not before a game", board.command("settings", chosen.hex()) == 1)
    board.command("begin")
    for wrong in ("", chosen.hex()[:-1], chosen.hex() + "0", chosen.hex() + "x", chosen.hex()[:-1] + "x", "-1" * 20, "00" * 65):
        check(f"settings refused: {wrong}", board.command("settings", *[wrong] * bool(wrong)) == 1)

    # TinyGBC, whose cartridges may have a clock.
    clock, clock2 = rng.randbytes(8), rng.randbytes(8)
    gbc = {"name": "TinyGBC", "battery": 32768, "state": 59_629, "clock": 8, "takes": 24, "room": (4 << 20) + 8}
    old_gbc = {"battery": rng.randbytes(32768), "state": rng.randbytes(59_629), "clock": clock}
    check("TinyGBC", board.run(core, program, game, saves=old_gbc, settings=bytes(range(24)), resume=True, states=[state2],
                               leaves=left, leaves_clock=clock2, **gbc) == 0)
    check("resumed too", board.nes.answered)
    check("all it asked for", [board.nes.box.get(at) for at in (BATTERY_AT, STATE_AT, CLOCK_AT, SETTINGS_AT)] == [*old_gbc.values(), bytes(range(24))])
    check("all it kept", board.kept() == ({"battery": left, "state": state2, "clock": clock2}, None))
    check("TinyGBC and RECONFIG", board.run(core, program, game, reconfig=1, **gbc) == 0 and board.events == there)
    check("20 bytes of settings are not for it", board.run(core, program, game, settings=chosen, **gbc) == 0 and SETTINGS_AT not in board.nes.box)
    check("room for one state only", board.run(core, program, game, states=[state, state2], faults={"no_memory_at": 2}) == 0
          and board.kept()[0] == {"state": state2})

    # A state that the game goes on from, as if HOME and R were pressed.
    def pressed():
        pads = board.nes.pads
        check("HOME and R", len(pads) >= 2 and all(data == HOME_R for _, data in pads[:-1]))
        check("then let go", pads[-1][1] == RELEASED)
        check("held all the while", all(b - a < 200 for (a, _), (b, _) in zip(pads, pads[1:])))
        return pads[-1][0] - pads[0][0]
    check("nothing is pressed otherwise", board.run(core, program, game, saves=old, battery=8192) == 0 and board.nes.pads == [])
    check("resumed", board.run(core, program, game, saves=old, battery=8192, resume=True, leaves=left) == 0)
    check("at once", pressed() < 100 and board.nes.box.get(STATE_AT) == state)
    check("and played to its end", board.took > 60_000 and board.kept() == ({"battery": left}, None) and "was left" in board.last())
    check("resumed late", board.run(core, program, game, saves=old, battery=8192, resume=True, slow=900) == 0 and 850 < pressed() < 1100)
    for answer in ("EMPTY F=0", "REFUSED another core", "FAILED F=0", None):
        code = board.run(core, program, game, saves=old, battery=8192, resume=True, leaves=left, answer=answer)
        check(f"not resumed: {answer}", code == 1 and "not be resumed" in board.last() and pressed() < 5500)
        check("but played, and saved", board.took > 60_000 and board.kept()[0] == {"battery": left} and board.events == there + back)
    check("the next is not", board.run(core, program, game, saves=old, battery=8192) == 0 and board.nes.pads == [])
    check("resumed, then RECONFIG", board.run(core, program, game, saves=old, battery=8192, resume=True, reconfig=1) == 0 and board.events == there)
    board.command("begin")
    check("nothing to resume", board.command("resume") == 1)

    # TinySNES, which has no player.
    chosen = bytes([0xba, 0x98, 0x76, 0x54, 0x32, 0x10, 0x05, 0x90, 0x00, 8])
    whole = {"skip": ("program",), "settings": chosen}
    for size in (577, 32_832, 1 << 20, (8 << 20) + 64):
        game = rng.randbytes(size)
        check(f"whole, {size}", board.run(core, program, game, seed=size, **whole) == 0)
        check("whole: all of it", board.nes.game == game and board.nes.log == ["held", "runs", "held"])
        check("whole: in order, and back", board.events == there + back and board.said == "" and "was left" in board.last())
        check("whole: the card is free", not board.card_kept)
    check("whole: its settings", board.nes.settings == {0x1a: chosen[:6], 0x1b: chosen[6:7], 0x1c: chosen[7:9], 8: b"\0"})
    check("whole: a new cartridge", bytes(board.nes.memory[:8192]) == b"\xff" * 8192)
    check("whole: its memory unused is no save", board.kept() == ({}, None))
    game = rng.randbytes(40_000)
    given = {"battery": battery}
    check("whole: a save given", board.run(core, program, game, saves=given, **whole) == 0 and bytes(board.nes.memory[:8192]) == battery)
    check("whole: not changed", board.kept() == ({}, None))
    check("whole: a save kept", board.run(core, program, game, saves=given, leaves=left, minutes=4, **whole) == 0
          and board.kept() == ({"battery": left}, None) and board.took > 240_000)
    check("whole: with damaged and lost answers", board.run(core, program, game, saves=given, leaves=left, spoil=(3, 9, 40, 41), mute=(5, 50), **whole) == 0
          and board.kept() == ({"battery": left}, None))
    check("whole: one damaged at the end", board.run(core, program, game, saves=given, leaves=left, spoil=(40,), **whole) == 0
          and board.kept() == ({"battery": left}, None))
    check("whole: noise that looks like a frame", board.run(core, program, game, noise=1, leaves=left, **whole) == 0 and board.kept()[0] == {"battery": left})
    check("whole: with late ones", board.run(core, program, game, saves=given, leaves=left, slow=(4, 39), **whole) == 0
          and board.kept() == ({"battery": left}, None) and board.nes.asked < 72)
    check("whole: written wrong once", board.run(core, program, game, saves=given, spoil_write=1, **whole) == 0 and board.kept() == ({}, None))
    check("whole: without a battery", board.run(core, program, game, skip=("program",), settings=chosen[:9] + b"\0", leaves=left) == 0
          and board.kept() == ({}, None) and board.nes.asked == 0)
    big = rng.randbytes(128 << 10)
    check("whole: 128 KB", board.run(core, program, game, skip=("program",), settings=chosen[:9] + b"\x80", leaves=big) == 0
          and board.kept() == ({"battery": big}, None))
    check("whole: RECONFIG", board.run(core, program, game, reconfig=1, leaves=left, **whole) == 0 and board.events == there
          and "cut off" in board.last() and board.kept() == ({}, None) and board.took < 70_000)
    undone("whole: a core that says nothing", "not started", deaf=1, **whole)
    undone("whole: its answers never right", "save whole", spoil_all=1, **whole)
    undone("whole: never written right", "save whole", spoil_write=1 << 30, **whole)
    board.run(core, program, game, **whole)
    undone("whole: a read error", "cannot be read", faults={"fail_read": reads.value}, **whole)
    check("whole: it cannot be read after", board.run(core, program, game, leaves=left, mute=range(34, 99), **whole) == 1
          and board.kept() == ({}, "the battery save could not be read") and board.events == there + back)

    # EspressoN64's core, which has no player either.
    def n64_file(size):
        data = rng.randbytes(size)
        return b"N64R" + struct.pack("<II", size, sum(data)) + data
    n64 = {"skip": ("program",), "settings": b"\0" + bytes(range(1, 9))}
    n64_there = [event if event != "tinynes" else "espresso" for event in there]
    for size in (8, 500, 504, 40_960, 1 << 20, 3 << 20):
        game = n64_file(size)
        check(f"N64, {size}", board.run(core, program, game, seed=size, **n64) == 0)
        check("N64: all of it, once", board.nes.game == game[12:] and board.nes.games == 1)
        check("N64: in order, and the FPGA has loaded its flash itself", board.events == n64_there and board.said == "" and "cut off" in board.last())
        check("N64: at EspressoOS's speed", board.speeds == [0, 0])
        check("N64: the card is free", not board.card_kept)
        check(f"N64: seen soon: {board.took}", 60_000 < board.took - size // 500 < 65_000 and board.nes.asked > 100)
        check("N64: nothing is kept", board.kept() == ({}, None) and "EspressoN64 runs" in board.lines)
    check("N64: nothing typed at EspressoOS", board.nes.typed == b"")
    check("N64: four minutes", board.run(core, program, game, minutes=4, **n64) == 0 and board.took > 240_000)
    for says in ("x" * 300, "N64S", "N64N64SN", "line\r\nand more"):
        check(f"N64: a game that says {says[:8]}", board.run(core, program, game, says=says, **n64) == 0 and board.took > 60_000)
    check("N64: a byte lost once", board.run(core, program, game, loses=1, **n64) == 0 and board.nes.games == 2 and board.nes.game == game[12:])
    for what, why, ways in (("says nothing", "not started", {"deaf": 1}), ("always loses one", "not got the game whole", {"loses": 9})):
        check("N64: one that " + what, board.run(core, program, game, **n64, **ways) == 1 and why in board.last())
        check("N64: back after one that " + what, board.events[-3:] == back and board.events.count("take") <= board.events.count("give"))
    check("N64: RECONFIG while it is sent", board.run(core, program, game, reconfig_at=100_000, **n64) == 0 and board.events == n64_there
          and "EspressoN64 runs" not in board.lines)
    check(f"N64: then hardly anything is typed: {len(board.nes.typed)}", len(board.nes.typed) <= 1024)
    def saving(kind, **more):
        return {"skip": ("program",), "settings": bytes([kind]) + bytes(range(1, 9)), **more}
    for kind, size in enumerate((512, 2048, 32 << 10, 96 << 10, 128 << 10), 1):
        battery, new = rng.randbytes(size), rng.randbytes(40)
        for what, more in (("as it is", {}), ("with damage", {"spoil_in": 5, "spoil_out": 5})):
            check(f"N64: {size} saved, {what}", board.run(core, program, game, saves={"battery": battery}, home=10_000, writes=[(9_990, (size - 40, new))], **saving(kind), **more) == 0)
            check("N64: it began with the card's", board.nes.first == battery and board.nes.kind == kind and board.nes.map == bytes(range(1, 9)))
            check("N64: and what came of it is kept", board.kept() == ({"battery": battery[:-40] + new}, None))
            check("N64: HOME and - lead back", board.events[-3:] == back and "was left" in board.last() and not board.card_kept)
            check(f"N64: soon after: {board.took}", board.took < 26_000)
        check("N64: a new cartridge", board.run(core, program, game, home=8_000, **saving(kind)) == 0 and board.nes.first == b"\xff" * size and board.kept() == ({}, None))
    check("N64: nothing saved", board.run(core, program, game, home=8_000, saves={"battery": battery}, **saving(5)) == 0 and board.kept() == ({}, None))
    check("N64: saved as it was", board.run(core, program, game, home=8_000, writes=[(1_000, (0, battery[:9]))], saves={"battery": battery}, **saving(5)) == 0 and board.kept() == ({}, None))
    check("N64: HOME and - in a game that saves nothing", board.run(core, program, game, home=8_000, **n64) == 0 and board.events[-3:] == back and board.nes.looks == 0)
    wanted = bytes(7) + battery[7:]
    check("N64: RECONFIG loses only the last seconds", board.run(core, program, game, saves={"battery": battery}, writes=[(20_000, (0, bytes(7))), (59_999, (0, b"late"))], **saving(5)) == 0
          and board.kept() == ({"battery": wanted}, None) and board.events == n64_there)
    def torn(**more):   # RECONFIG while the second of two is fetched
        code = board.run(core, program, game, saves={"battery": battery}, writes=[(10_000, (0, bytes(7))), (20_000, (0, b"late"))], cut=0, cut_fetch=2, **saving(5), **more)
        return code, board.kept()
    check("N64: RECONFIG while the next is fetched leaves the last", torn() == (1, ({"battery": wanted}, "the battery save could not be read")))
    check("N64: without memory for two there is none then", torn(faults={"no_memory_at": 2}) == (1, ({}, "the battery save could not be read")))
    for miss in (1, 2, 3):
        check(f"N64: question {miss} is missed", board.run(core, program, game, saves={"battery": battery}, misses=miss, home=6_500, writes=[(500, (0, bytes(7)))], **saving(5)) == 0
              and board.kept() == ({"battery": wanted}, None))
    check("N64: nothing of it arrives", board.run(core, program, game, home=1_000, spoil_out=1, writes=[(500, (0, bytes(7)))], **saving(2)) == 1
          and board.kept() == ({}, "the battery save could not be read"))
    check("N64: the settings once wrong", board.run(core, program, game, misses_set=1, **n64) == 0 and board.nes.sets == 2)
    check("N64: the settings twice wrong", board.run(core, program, game, misses_set=2, **n64) == 0 and board.nes.sets == 3)
    for what, why, ways in (("is older", "older", {"old": 1}), ("does not ask for the save", "not got the save", {"never_asks": 1}), ("never gets the save", "not got the save", {"spoil_in": 1})):
        check("N64: one that " + what, board.run(core, program, game, **saving(3), **ways) == 1 and why in board.last() and board.events[-3:] == back)
        check("N64: the card after one that " + what, board.events.count("take") <= board.events.count("give"))
    board.run(core, program, game, **n64)
    check("N64: a read error", board.run(core, program, game, faults={"fail_read": reads.value}, **n64) == 1 and "cannot be read" in board.last()
          and board.events[-3:] == back)
    # a core that reads the card itself
    alone = loaded[:-1] + ["espresso", "espresso"]
    for size in (8, 500, 504, 40_960, 1 << 20, 3 << 20):
        game = n64_file(size)
        check(f"N64's card, {size}", board.run(core, program, game, seed=size, card=1, **n64) == 0)
        check(f"N64's card: all of it, once, and the BL616 leaves it alone: {board.events}", board.nes.game == game[12:] and board.nes.games == 1 and board.events == alone)
        check(f"N64's card: soon: {board.took}", 60_000 < board.took < 65_000 and "EspressoN64 runs" in board.lines and "cut off" in board.last())
    many = next(seed for seed in range(99) if board.run(core, program, game, seed=seed, card=1, **n64) == 0 and board.nes.told > 3)
    pieces = board.nes.told
    for what, ways in [(f"piece {n} is bad", {"card_bad": n}) for n in range(1, pieces + 1)] + [(f"piece {n} stops", {"card_stops": n}) for n in range(1, pieces + 1)]:
        check("N64's card: " + what, board.run(core, program, game, seed=many, card=1, **n64, **ways) == 0 and board.nes.game == game[12:] and board.events == n64_there and board.took > 60_000 + len(game) // 500)
    code = board.run(core, program, game, seed=many, card=1, card_reconfig=2, **n64)
    check(f"N64's card: RECONFIG meanwhile: {code} {board.took} {board.events} {board.nes.typed}", code == 0 and board.events == alone
          and "EspressoN64 runs" not in board.lines and board.nes.typed == b"" and board.took < 8_000)
    for kind, size in ((1, 512), (5, 128 << 10)):
        battery, new = rng.randbytes(size), rng.randbytes(40)
        check(f"N64's card: {size} saved", board.run(core, program, game, card=1, saves={"battery": battery}, home=10_000, writes=[(9_000, (size - 40, new))], **saving(kind)) == 0
              and board.nes.first == battery and board.kept() == ({"battery": battery[:-40] + new}, None) and not board.card_kept and "BAD-READ" not in board.events)
    check("N64's card: the last piece goes on behind the game", board.run(core, program, game, card=1, more=3, **n64) == 0 and board.nes.game == game[12:])
    check("N64's card: a file with too little of it", board.run(core, program, game, card=1, cut=1, **n64) == 1 and "cannot be read" in board.last() and board.events[-3:] == back)
    check("N64's card: the settings once wrong", board.run(core, program, game, card=1, misses_set=1, **n64) == 0 and board.nes.game == game[12:])
    check("N64: TinySNES after it", board.run(core, program, rng.randbytes(40_000), **whole) == 0 and board.nes.log == ["held", "runs", "held"])
    game = rng.randbytes(40_000)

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
    refused("a large game", "too large", size=(4 << 20) + 1)
    refused("a game cut short", "cannot be read", cut=1)
    refused("a huge save", "too large", saves={"battery": huge})
    check("a save given without memory for it", board.run(core, program, game, saves=old, battery=8192, faults={"no_memory": 1}) == 0
          and board.nes.box.get(STATE_AT) == state)
    refused("whole: no settings", "not known", skip=("program",))
    refused("whole: a player's settings", "not known", skip=("program",), settings=chosen + b"\0")
    refused("whole: another game's save", "not this game's", saves={"battery": battery[:2048]}, **whole)
    refused("whole: a save and no battery", "not this game's", saves={"battery": battery}, skip=("program",), settings=chosen[:9] + b"\0")
    refused("whole: no memory", "no memory", faults={"no_memory": 100}, **whole)
    refused("whole: too large", "too large", size=(8 << 20) + 65, **whole)
    refused("whole: cut short", "cannot be read", cut=1, **whole)
    refused("N64: no settings", "not known", game=n64_file(5000), skip=("program",))
    refused("N64: TinySNES's settings", "not known", game=n64_file(5000), skip=("program",), settings=chosen)
    refused("N64: too many settings", "not known", game=n64_file(5000), skip=("program",), settings=bytes(10))
    refused("N64: too few", "not known", game=n64_file(5000), skip=("program",), settings=bytes(8))
    refused("N64: no such kind", "not known", game=n64_file(5000), **saving(6))
    refused("N64: another game's save", "not this game's", game=n64_file(5000), saves={"battery": battery[:512]}, **saving(2))
    refused("N64: no memory", "no memory", game=n64_file(5000), faults={"no_memory": 100}, **saving(2))
    refused("N64: cut short", "not whole", game=n64_file(5000)[:-1], **n64)
    refused("N64: too long", "not whole", game=n64_file(5000) + b"\0", **n64)
    refused("N64: too large", "not whole", game=b"N64R" + struct.pack("<II", (68 << 20) + 1, 0) + bytes(50), size=(68 << 20) + 13, **n64)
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
