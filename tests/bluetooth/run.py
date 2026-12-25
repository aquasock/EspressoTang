#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test what Bluetooth needs that has no radio in it, on the PC.

    tests/bluetooth/run.py             the BL616's flash store with the power
                                       cut at any point, and the kernel's keyboard
    tests/bluetooth/run.py --mutants   show that planted bugs are caught
"""
import ctypes as C
import os
import random
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
STORE, KEYS = "bl616/src/store.c", "kernel/src/input/keyboard.rs"
MUTANTS = [
    (STORE, "turn[1] > turn[0] ? 1 : 0", "0"),
    (STORE, "s_record.crc == crc32_update(0, &s_record, offsetof(record_t, crc))", "true"),
    (STORE, "(kind * 2 + turn % 2)", "(kind * 2)"),
    (STORE, "    if (len > max)\n        len = 0;\n", ""),
    (STORE, "n >= 2 && s_slots[n - 1][1] == UNTOUCHED && ", "n >= 2 && "),
    (STORE, "what == START_WIFI ? STORE_WIFI_LOG : STORE_LOG", "STORE_LOG"),
    (STORE, "        if (failed) {", "        if (0) {"),
    (STORE, "s_slots[n][0] != UNTOUCHED || s_slots[n][1] != UNTOUCHED", "0"),
    (STORE, "    if (n == SLOTS || ", "    if ("),
    (STORE, "!(network && start_allowed(START_WIFI))", "!network"),
    (STORE, "!(network && start_allowed(START_WIFI))", "!start_allowed(START_WIFI)"),
    (STORE, "who == RADIO_BLUETOOTH && !start_allowed", "0 && !start_allowed"),
    (STORE, "who <= RADIO_WIFI ?", "1 ?"),
    (STORE, "    if (s_radio == RADIO_OFF)\n", ""),
    (STORE, "const bool has = s_radio == who;", "const bool has = true;"),
    (STORE, "    bflb_flash_erase(log_of(what), SECTOR);\n    s_slot", "    s_slot"),
    (KEYS, "self.held.contains(&key)", "false"),
    (KEYS, "if keys[0] == 1 {", "if false {"),
    (KEYS, "self.repeat.filter(|(key, _)| keys.contains(key))", "self.repeat"),
    (KEYS, "is(SHIFT) != (self.caps && plain.is_ascii_lowercase())", "is(SHIFT) || self.caps"),
    (KEYS, "Some((key, now + REPEAT_EVERY_MS))", "Some((key, now + REPEAT_AFTER_MS))"),
    (KEYS, "plain & 0x1f", "plain"),
]
KINDS = range(5)
BLUETOOTH, OFF, WIFI = range(3)
count = 0


class Failed(Exception):
    pass


def expect(what, got, want):
    global count
    if got != want:
        raise Failed(f"{what}: {got!r}, not {want!r}")
    count += 1


class Store:
    copies = 0

    def __init__(self, path):
        self.path, self.n = path, 0
        self.restart()
        self.c.flash_new()

    def restart(self):
        """The BL616 starts again, and only its flash is as it was."""
        old = self.n and C.string_at(self.c.flash(), 0x10000)
        Store.copies += 1
        copy = f"{self.path}.{Store.copies}"
        shutil.copy(self.path, copy)        # for fresh variables, which a known name would not get
        self.c = C.CDLL(copy)
        os.unlink(copy)
        self.n += 1
        self.c.flash.restype = C.c_void_p
        self.c.store_read.restype = C.c_size_t
        self.c.store_write.restype = self.c.radio_choose.restype = self.c.radio_take.restype = self.c.start_allowed.restype = C.c_bool
        self.c.flash_power.argtypes = [C.c_long]
        if old:
            self.c.flash_new()
            C.memmove(self.c.flash(), old, len(old))

    def read(self, kind, most=1024):
        out = C.create_string_buffer(2048)
        n = self.c.store_read(kind, out, C.c_size_t(most))
        return out.raw[:n]

    def bluetooth(self):
        """Would it have the radio?"""
        return self.c.radio_next(True) == BLUETOOTH

    def write(self, kind, data):
        return self.c.store_write(kind, data, C.c_size_t(len(data)))


def store(path, r):
    s = Store(path)
    kept = {kind: b"" for kind in KINDS}
    expect("nothing at first", [s.read(k) for k in kept], [b""] * len(kept))
    for _ in range(300):
        kind, data = r.choice(KINDS), r.randbytes(r.choice([1, 112, 256, 1024]))
        expect("written", s.write(kind, data), True)
        kept[kind] = data
        expect("each kind", {k: s.read(k) for k in kept}, kept)
    expect("too much", s.write(0, bytes(1025)), False)
    expect("not in too little room", s.read(0, len(kept[0]) - 1), b"")
    # Power gone at any point: the old or the new, and never neither.
    old_seen = new_seen = 0
    for i in range(400):
        kind, data = r.choice(KINDS), r.randbytes(r.choice([1, 112, 256]))
        s.c.flash_power(r.randrange(1, 1600))
        s.write(kind, data)
        s.restart()
        got = s.read(kind)
        if got == data:
            new_seen += 1
            kept[kind] = data
        old_seen += got != data
        expect("after a power cut", {k: s.read(k) for k in kept}, kept)
        if i % 10 == 0:
            expect("and written again", s.write(kind, data), True)
            kept[kind] = data
    expect("cut before and after the change", old_seen > 50 and new_seen > 50, True)
    expect("nothing else touched", s.c.flash_wrong(), 0)

    # The radio: two bad starts in a row keep it off, across a full log too.
    s = Store(path)
    bad = 0
    for i in range(1300):
        expect("the radio is allowed", s.bluetooth(), bad < 2)
        s.c.start_trying(0)
        good = r.random() < 0.5
        if good:
            s.c.start_worked(0)
        bad = 0 if good else bad + 1
        s.restart()
    # The same with the log's writes cut short: it must go on working.
    for _ in range(300):
        s.c.flash_power(r.randrange(1, 12))
        s.c.start_trying(0)
        s.restart()
    s.c.start_trying(0)
    s.c.start_worked(0)
    s.restart()
    expect("one good start allows it", s.bluetooth(), True)
    s.write(2, b"\1")
    expect("turned off", s.bluetooth(), False)
    s.write(2, b"\0")
    expect("turned on", s.bluetooth(), True)
    # Wi-Fi's starts are its own: neither's failures keep the other off.
    for i in range(1200):
        which = i // 3 % 2
        s.c.start_trying(which)
        s.c.start_trying(1 - which)
        s.c.start_worked(1 - which)
        s.restart()
        s.c.start_trying(which)
        s.restart()
        expect("two of one's failed", s.c.start_allowed(which), False)
        expect("none of the other's", s.c.start_allowed(1 - which), True)
        s.c.start_trying(which)
        expect("trying by hand", s.c.start_allowed(which), True)
        s.c.start_worked(which)
        s.restart()
        expect("and good again", (s.c.start_allowed(0), s.c.start_allowed(1)), (True, True))
    # Something else's data there is no reason to stay off, and is got rid of.
    C.memset(s.c.flash() + 0xE000, 0x5a, 4096)
    for allowed in (True, True, False):
        expect("after another's data", s.bluetooth(), allowed)
        s.c.start_trying(0)
        s.restart()
    expect("only its own sectors", s.c.flash_wrong(), 0)
    who(path)


def who(path):
    """Who has the radio, for each choice, and that it is never both."""
    for choice in (None, BLUETOOTH, OFF, WIFI, 3, 255):
        for failed in ((), (0,), (1,), (0, 1)):
            for network in (False, True):
                s = Store(path)
                if choice is not None:
                    s.write(2, bytes([choice]))
                for what in failed:
                    for _ in range(2):
                        s.c.start_trying(what)
                        s.restart()
                want = choice if choice in (OFF, WIFI) else BLUETOOTH
                expect("as chosen", s.c.radio_choice(), want)
                if want == WIFI and (not network or 1 in failed):
                    want = BLUETOOTH
                if want == BLUETOOTH and 0 in failed:
                    want = OFF
                expect("the next", s.c.radio_next(network), want)
                expect("none before power-up is over", s.c.radio_now(), OFF)
                s.c.radio_begin(network)
                expect("this one", s.c.radio_now(), want)
                first = WIFI if network else BLUETOOTH      # by a command, with neither on
                has = first if want == OFF else want
                expect("the first to ask", s.c.radio_take(first), first == has)
                for _ in range(2):
                    expect("one of them", [s.c.radio_take(w) for w in (BLUETOOTH, WIFI)],
                           [has == BLUETOOTH, has == WIFI])
                for new in (WIFI, BLUETOOTH, OFF):
                    expect("chosen", s.c.radio_choose(new), True)
                    expect("not before the next power-up", s.c.radio_now(), has)
                    expect("then", s.c.radio_choice(), new)
                for what in failed:
                    s.restart()
                    s.c.start_forgive(what)
                    expect("forgiven", s.c.start_allowed(what), True)
                    s.restart()
                    expect("and still", s.c.start_allowed(what), True)
                expect("only its own sectors", s.c.flash_wrong(), 0)


class Keys:
    def __init__(self, k):
        self.k, self.at = k, 0
        k.k_new.restype, k.k_step.restype = C.c_void_p, C.c_size_t
        k.k_step.argtypes = [C.c_void_p, C.c_char_p, C.c_uint64, C.c_char_p]
        self.board = k.k_new()

    def step(self, report, ms=10):
        self.at += ms
        out = C.create_string_buffer(64)
        n = self.k.k_step(self.board, report, self.at, out)
        return out.raw[:n]

    def report(self, *keys, mods=0):
        return self.step(bytes([mods, 0, *keys] + [0] * (6 - len(keys))))

    def tap(self, key, mods=0):
        typed = self.report(key, mods=mods)
        expect("nothing on release", self.report(), b"")
        return typed


# What a US keyboard types, from the HID usage tables and not from the code.
LETTERS = [(0x04 + i, bytes([97 + i]), bytes([65 + i])) for i in range(26)]
OTHERS = [(0x1e + i, b"1234567890"[i:i + 1], b"!@#$%^&*()"[i:i + 1]) for i in range(10)] + [
    (0x28, b"\r", b"\r"), (0x29, b"\x1b", b"\x1b"), (0x2a, b"\x7f", b"\x7f"), (0x2b, b"\t", b"\t"),
    (0x2c, b" ", b" "), (0x2d, b"-", b"_"), (0x2e, b"=", b"+"), (0x2f, b"[", b"{"),
    (0x30, b"]", b"}"), (0x31, b"\\", b"|"), (0x33, b";", b":"), (0x34, b"'", b'"'),
    (0x35, b"`", b"~"), (0x36, b",", b"<"), (0x37, b".", b">"), (0x38, b"/", b"?")]
SEQUENCES = {0x52: b"\x1b[A", 0x51: b"\x1b[B", 0x4f: b"\x1b[C", 0x50: b"\x1b[D", 0x4a: b"\x1b[H",
             0x4d: b"\x1b[F", 0x4c: b"\x1b[3~", 0x49: b"\x1b[2~", 0x4b: b"\x1b[5~", 0x4e: b"\x1b[6~",
             0x3a: b"\x1bOP", 0x45: b"\x1b[24~"}


def keyboard(lib):
    k = Keys(lib)
    for key, plain, shifted in LETTERS + OTHERS:
        expect(f"key {key:#x}", k.tap(key), plain)
        for shift in (0x02, 0x20):
            expect(f"shift and {key:#x}", k.tap(key, shift), shifted)
        expect(f"alt and {key:#x}", k.tap(key, 0x04), b"\x1b" + plain)
    for key, plain, _ in LETTERS:
        for ctrl in (0x01, 0x10):
            expect(f"ctrl and {plain}", k.tap(key, ctrl), bytes([plain[0] - 96]))
    for key, sequence in SEQUENCES.items():
        expect(f"key {key:#x}", k.tap(key), sequence)
    expect("the keypad", b"".join(k.tap(0x54 + i) for i in range(16)), b"/*-+\r1234567890.")
    expect("caps lock types nothing", k.tap(0x39), b"")
    for key, plain, shifted in LETTERS:
        expect("caps", (k.tap(key), k.tap(key, 0x02)), (shifted, plain))
    for key, plain, shifted in OTHERS:
        expect("caps on others", (k.tap(key), k.tap(key, 0x02)), (plain, shifted))
    k.tap(0x39)
    expect("caps off", k.tap(0x04), b"a")
    for key in (0x32, 0x46, 0x53, 0x65, 0xa0, 0xe0, 0xff, 0x02):
        k.tap(key)      # types something or nothing, and must not stop it
    # Rolled over, as fast typing is: each types once.
    typed = [k.report(*held) for held in ((4,), (4, 5), (5,), (5, 6), (6, 4), ())]
    expect("rolling", b"".join(typed), b"abca")
    expect("two at once", k.report(4, 5), b"ab")
    expect("too many held", k.report(1, 1, 1, 1, 1, 1), b"")
    expect("and back", k.report(4, 5), b"")
    k.report()
    # Repeats: after 500 ms, and 25 a second.
    expect("a press", k.report(4), b"a")
    typed = [k.step(None) for _ in range(150)]
    expect("before the repeat", b"".join(typed[:49]), b"")
    expect("repeats", len(b"".join(typed)), 26)
    expect("released", k.report(), b"")
    expect("no more", b"".join(k.step(None) for _ in range(100)), b"")
    k.report(4)
    expect("the last one repeats", k.report(4, 5), b"b")
    expect("only it", set(b"".join(k.step(None) for _ in range(100))), {ord("b")})
    k.report(4)
    expect("its release ends it", b"".join(k.step(None) for _ in range(100)), b"")


def one(root):
    with tempfile.TemporaryDirectory() as work:
        c, k = f"{work}/c.so", f"{work}/k.so"
        subprocess.run(["gcc", "-shared", "-fPIC", "-O1", "-Wall", "-Wextra", *(["-Werror"] if root == ROOT else ["-w"]), "-fsanitize=undefined",
                        "-fno-sanitize-recover", f"-I{root}/tests/bluetooth/stubs", f"-I{root}/bl616/src", "-o", c,
                        f"{root}/bl616/src/store.c", f"{root}/bl616/src/frame.c",
                        f"{root}/tests/bluetooth/ends.c"], check=True)
        subprocess.run([os.path.expanduser("~/.cargo/bin/rustc"), "--edition=2021", "--crate-type=cdylib", "-O",
                        "-Cdebug-assertions", "-Cpanic=abort", "-Awarnings", "-o", k,
                        f"{root}/tests/bluetooth/ends.rs"], check=True)
        store(c, random.Random(1))
        keyboard(C.CDLL(k))


def main():
    if "--one" in sys.argv:
        try:
            one(sys.argv[2])
        except Failed as error:
            print(f"FAIL: {error}"[:300])
            return 1
        print(f"{count} checks passed")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT]).returncode
    if "--mutants" in sys.argv:
        running = []
        for name, old, new in MUTANTS:
            work = tempfile.mkdtemp()
            for part in ("bl616/src", "kernel/src/input", "tests/bluetooth"):
                shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}")
            text = open(f"{work}/{name}").read()
            assert text.count(old) == 1, old
            open(f"{work}/{name}", "w").write(text.replace(old, new))
            running.append((old, work, subprocess.Popen(
                [sys.executable, __file__, "--one", work], text=True,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
        for old, work, process in running:
            said = process.communicate(timeout=300)[0].strip().splitlines()
            caught = process.returncode != 0 and bool(said) and (said[-1].startswith("FAIL") or "runtime error" in said[-1])
            print(f"{'caught' if caught else 'MISSED'}: {old.strip().splitlines()[0]}  ({said[-1][:70] if said else ''})")
            bad += not caught
            shutil.rmtree(work)
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
