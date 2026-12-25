#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare the two ends of the link between EspressoOS and the BL616.

    tests/link/run.py             the kernel's messages, the BL616's and Python's
    tests/link/run.py --mutants   show that planted bugs are caught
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
sys.path.insert(0, os.path.join(ROOT, "tools"))
import bl616  # noqa: E402

ASK = b"\x1b_EspressoTang link 1\x1b\\"
MAX, SERVICE_MAX = 240, 1040
MUTANTS = [
    ("bl616/src/frame.c", "if (c->code == 0xff) {", "if (c->code == 0xfe) {"),
    ("bl616/src/frame.c", "crc & 0x8000 ? crc << 1 ^ 0x1021", "crc & 0x8000 ? crc << 1 ^ 0x1020"),
    ("bl616/src/frame.c", "if (out < 3 || crc != (last[0] | last[1] << 8))", "if (out < 3)"),
    ("bl616/src/frame.c", "d->open = got == 0;", "d->open = false;"),
    ("bl616/src/frame.c", "else if (code != 0xff && in < len)", "else if (in < len)"),
    ("bl616/src/bridge.c", "bridge.linked ? frame_feed", "true ? frame_feed"),
    ("bl616/src/bridge.c", "        bridge.linked = false;\n        break;", "        break;"),
    ("bl616/src/bridge.c", "++s_stray == STRAY_MAX", "false"),
    ("bl616/src/bridge.c", "        plain = i + 1;", "        plain = i;"),
    ("bl616/src/bridge.c", "    s_stray = 0;\n    switch", "    switch"),
    ("bl616/src/bridge.c", "    if (bridge.linked)\n        send(type, data, len);", "    send(type, data, len);"),
    ("kernel/src/link/frame.rs", "self.open = !good;", "self.open = false;"),
    ("kernel/src/link/frame.rs", "if next != self.len || body < 3", "if body < 3"),
    ("kernel/src/link/frame.rs", "crc == crc16(self.hold[..body - 2].iter().copied())", "true"),
    ("kernel/src/link/frame.rs", "if self.len == self.hold.len()", "if self.len + 1 == self.hold.len()"),
]


class Failed(Exception):
    pass


def expect(what, good):
    if not good:
        raise Failed(what)
    expect.count += 1


expect.count = 0


def build(root, work):
    c, r = f"{work}/c.so", f"{work}/k.so"
    src = f"{root}/bl616/src"
    subprocess.run(["gcc", "-shared", "-fPIC", "-O1", "-g", "-Wall", "-Wextra", "-Werror",
                    "-fsanitize=undefined", "-fno-sanitize-recover", f"-I{src}", "-o", c,
                    f"{src}/frame.c", f"{src}/bridge.c", f"{root}/tests/link/ends.c"], check=True)
    subprocess.run([os.path.expanduser("~/.cargo/bin/rustc"), "--edition=2021", "--crate-type=cdylib",
                    "-O", "-Cdebug-assertions", "-Cpanic=abort", "-Awarnings", "-o", r,
                    f"{root}/tests/link/ends.rs"], check=True)
    return c, r


OUT = C.CFUNCTYPE(None, C.POINTER(C.c_uint8), C.c_size_t)


class Decoder(C.Structure):
    _fields_ = [("hold", C.c_void_p), ("size", C.c_size_t), ("len", C.c_size_t), ("open", C.c_bool)]


class Ends:
    def __init__(self, c, r):
        self.c, self.k = C.CDLL(c), C.CDLL(r)
        self.usb, self.fpga = b"", b""
        self.keep = OUT(self.on_usb), OUT(self.on_fpga)
        self.c.ends_start(*self.keep)
        self.c.frame_encode.restype = self.k.k_encode.restype = C.c_size_t
        self.k.k_new.restype = C.c_void_p
        self.k.k_feed.argtypes = [C.c_void_p, C.c_uint8, C.c_char_p, C.POINTER(C.c_size_t)]
        self.kernel = self.k.k_new()

    def on_usb(self, p, n):
        self.usb += bytes(p[:n])

    def on_fpga(self, p, n):
        self.fpga += bytes(p[:n])

    def encode(self, lib, kind, data):
        out = C.create_string_buffer(2048)
        n = (self.c.frame_encode(out, kind, data, C.c_size_t(len(data))) if lib is self.c else
             self.k.k_encode(kind, data, C.c_size_t(len(data)), out))
        return out.raw[:n]

    def kernel_hears(self, wire):
        """The events the kernel's decoder makes of it."""
        events, out, n = [], C.create_string_buffer(512), C.c_size_t()
        for byte in wire:
            what = self.k.k_feed(self.kernel, byte, out, C.byref(n))
            if what:
                events.append((what, out.raw[:n.value] if what == 3 else bytes([byte]) if what == 1 else b""))
        return events

    def bl616_hears(self, wire, size=512):
        """The same, of the BL616's."""
        hold = C.create_string_buffer(size)
        d, n, events = Decoder(C.addressof(hold), size), C.c_size_t(), []
        for byte in wire:
            what = self.c.frame_feed(C.byref(d), C.c_uint8(byte), C.byref(n))
            if what:
                events.append(({1: 1, 2: 3, 3: 2}[what], hold.raw[:n.value] if what == 2 else
                               bytes([byte]) if what == 1 else b""))
        return events

    def from_fpga(self, data, r):
        """In pieces of any size; returns what each side got."""
        self.usb = self.fpga = b""
        while data:
            n = r.randrange(1, 700)
            self.c.bridge_from_fpga(data[:n], C.c_size_t(len(data[:n])))
            data = data[n:]
        return self.usb, self.fpga

    def from_usb(self, data):
        self.fpga = b""
        self.c.bridge_from_usb(data, C.c_size_t(len(data)))
        return self.fpga


def some(r, top):
    n = r.choice([0, 1, 2, r.randrange(top + 1), top])
    kind = r.randrange(4)
    if kind == 0:
        return r.randbytes(n)
    if kind == 1:
        return bytes(r.choice([0, 0, 1, 255]) for _ in range(n))
    if kind == 2:
        return bytes(r.randrange(1, 256) for _ in range(n))
    return bytes(n)


def judge(root, work, rounds):
    e = Ends(*build(root, work))
    r = random.Random(1)
    # The same bytes from all three, and each reads them.
    for i in range(rounds):
        kind, data = r.randrange(256), some(r, MAX)
        wire = bl616.encode(kind, data)
        expect("the C encoding", e.encode(e.c, kind, data) == wire)
        expect("the kernel's encoding", e.encode(e.k, kind, data) == wire)
        expect("a whole message fits", len(wire) <= 246 and 0 not in wire[1:-1])
        want = [(3, bytes([kind]) + data)]
        expect("the kernel reads it", e.kernel_hears(wire) == want)
        expect("the BL616 reads it", e.bl616_hears(wire) == want)
        expect("Python reads it", bl616.decode(wire[1:-1]) == (kind, data))
        long = some(r, SERVICE_MAX)
        wire = bl616.encode(kind, long)
        expect("a long C encoding", e.encode(e.c, kind, long) == wire)
        expect("the BL616 reads a long one", e.bl616_hears(wire, 1100) == [(3, bytes([kind]) + long)])
        # Damage is seen, and the message after it is not lost.
        hurt = bytearray(bl616.encode(kind, data))
        at = r.randrange(1, len(hurt) - 1)
        how = r.randrange(3)
        if how == 0:
            hurt[at] ^= 1 << r.randrange(8)
        elif how == 1:
            del hurt[at]
        else:
            del hurt[-1]
        after = bl616.encode(7, b"after")
        for name, hears in (("kernel", e.kernel_hears), ("BL616", e.bl616_hears)):
            events = hears(bytes(hurt) + after)
            # Without its last zero a message ends at the next one's first.
            whole = [(3, bytes([kind]) + data)] if how == 2 else []
            got = [x for x in events if x[0] == 3]
            if how == 2:
                expect(f"the {name} after a lost end", got[:1] == whole)
            else:
                expect(f"the {name} after damage", got == [(3, b"\x07after")])
            # One zero may both end the damaged one and start the next.
            if how != 2:
                got = [x for x in hears(bytes(hurt) + after[1:]) if x[0] == 3]
                expect(f"the {name}'s shared zero", got == [(3, b"\x07after")])
        hears_too_long = bytes([0]) + bytes([1]) * 600 + after
        expect("the kernel after too long a one", (3, b"\x07after") in e.kernel_hears(hears_too_long + after))
        expect("the BL616 after too long a one", (3, b"\x07after") in e.bl616_hears(hears_too_long + after, 251))
    # Noise must do nothing worse than be refused.
    for _ in range(rounds // 4):
        noise = some(r, 3000)
        e.kernel_hears(noise + b"\0")
        e.bl616_hears(noise + b"\0")
        e.kernel_hears(bl616.encode(1))

    status = bytes([i % 7 for i in range(MAX)])
    for _ in range(rounds // 10):
        # Plain: nothing is changed, zeros and messages included.
        blob = b"".join(r.choice([some(r, 900), bl616.encode(2), bl616.encode(0x10, b"no")]) for _ in range(6))
        blob = blob.replace(ASK, b"")
        expect("plain to the PC", e.from_fpga(blob, r) == (blob, b""))
        typed = some(r, MAX)
        expect("plain to the FPGA", e.from_usb(typed) == typed)
        # Asked, it answers once, in a message, and shows the PC what was sent.
        usb, fpga = e.from_fpga(blob + ASK + bl616.encode(0x10, b"hi"), r)
        expect("the start", usb == blob + ASK + b"hi" and fpga == bl616.encode(1, status))
        expect("in messages", e.c.ends_linked())
        expect("typed", e.from_usb(typed) == bl616.encode(0x10, typed))
        # Every byte to the screen, and an odd line of text does not end it.
        parts, wire = [], b""
        for _ in range(12):
            part = some(r, MAX)
            parts.append(part)
            wire += bl616.encode(0x10, part)
            if r.random() < 0.3:
                stray = b"x" * r.randrange(60)
                parts.append(stray)
                wire += stray
        expect("the console", e.from_fpga(wire, r) == (b"".join(parts), b""))
        expect("still in messages", e.c.ends_linked())
        expect("the status", e.from_fpga(bl616.encode(0x20), r) == (b"", bl616.encode(0x20, status)))
        command, out = some(r, MAX), C.create_string_buffer(MAX)
        expect("a command shows nothing", e.from_fpga(bl616.encode(0x30, command), r) == (b"", b""))
        n = e.c.ends_command(out)
        expect("a command", out.raw[:n] == command)
        e.fpga = b""
        e.c.link_send(0x40, command, C.c_size_t(len(command)))
        expect("a report", e.fpga == bl616.encode(0x40, command))
        # The kernel asking again, as after its restart, is answered.
        expect("asked again", e.from_fpga(ASK, r) == (ASK, bl616.encode(1, status)))
        if r.random() < 0.5:
            usb, fpga = e.from_fpga(bl616.encode(0x10, b"end") + bl616.encode(2) + blob, r)
            expect("a goodbye", usb == b"end" + blob and not e.c.ends_linked())
        else:
            text = b"TinyVCMI LOAD\r\n" * 9
            expect("the boot ROM's words", e.from_fpga(text, r)[0] == text)
            expect("no more messages", not e.c.ends_linked())
        expect("plain again", e.from_usb(typed) == typed)
        e.fpga = b""
        e.c.link_send(0x40, typed, C.c_size_t(len(typed)))
        expect("no report into plain text", e.fpga == b"")


def one(root, rounds):
    with tempfile.TemporaryDirectory() as work:
        judge(root, work, rounds)


def main():
    if "--one" in sys.argv:
        try:
            one(sys.argv[2], int(sys.argv[3]))
        except Failed as error:
            print(f"FAIL: {error}")
            return 1
        print(f"{expect.count} checks passed")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT, "3000"]).returncode
    if "--mutants" in sys.argv:
        running = []
        for name, old, new in MUTANTS:
            work = tempfile.mkdtemp()
            for part in ("bl616/src", "kernel/src/link", "tests/link", "tools"):
                shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}")
            text = open(f"{work}/{name}").read()
            assert text.count(old) == 1, old
            open(f"{work}/{name}", "w").write(text.replace(old, new))
            running.append((old, work, subprocess.Popen(
                [sys.executable, __file__, "--one", work, "1500"], text=True,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
        for old, work, process in running:
            said = process.communicate(timeout=300)[0].strip().splitlines()
            caught = process.returncode != 0
            print(f"{'caught' if caught else 'MISSED'}: {old.strip().splitlines()[0]}  ({said[-1][:70] if said else ''})")
            bad += not caught
            shutil.rmtree(work)
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
