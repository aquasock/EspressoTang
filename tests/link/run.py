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
    ("bl616/src/parts.c", "count != ((p->count + 1) & PART_COUNT)", "false"),
    ("bl616/src/parts.c", "p->len + len - 1 > sizeof(p->frame)", "p->len + len - 1 > sizeof(p->frame) - 1"),
    ("bl616/src/parts.c", "*at + n == len ? PART_LAST", "n < PART_MAX ? PART_LAST"),
    ("bl616/src/flow.c", "f->sent - f->taken + len > ROOM", "f->sent - f->taken + len > ROOM + 200"),
    ("bl616/src/flow.c", "now_ms - f->since > SILENCE_MS", "false"),
    ("bl616/src/flow.c", "        f->lost -= taken - f->sent;\n", ""),
    ("bl616/src/flow.c", "            f->lost += f->sent - f->taken;\n", ""),
    ("bl616/src/flow.c", "f->level + len > PACE_BURST", "f->level + len > PACE_BURST * 3"),
    ("kernel/src/link/parts.rs", "!first && !next", "false"),
    ("kernel/src/link/parts.rs", "from + part.len() > ETHERNET_MAX", "from + part.len() >= ETHERNET_MAX"),
    ("kernel/src/link/parts.rs", "let from = if first { 0 }", "let from = if false { 0 }"),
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
                    f"{src}/frame.c", f"{src}/bridge.c", f"{src}/flow.c", f"{src}/parts.c", f"{root}/tests/link/ends.c"], check=True)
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


def judge(e, rounds):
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
        frame = some(r, MAX)
        expect("a frame's part shows nothing", e.from_fpga(bl616.encode(0x51, frame), r) == (b"", b""))
        n = e.c.ends_part(out)
        expect("a frame's part", out.raw[:n] == frame)
        count = r.randrange(1 << 32)
        e.from_fpga(bl616.encode(0x21, count.to_bytes(4, "little")) + bl616.encode(0x21, b"abc"), r)
        expect("what was taken", e.c.ends_taken() & 0xffffffff == count)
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


def pieces(raw):
    out = []
    while raw:
        n = raw[0] | raw[1] << 8
        out.append(raw[2:2 + n])
        raw = raw[2 + n:]
    return out


def frames(e, rounds):
    """Ethernet frames cut up and put together, by both ends, with parts lost."""
    r = random.Random(2)
    e.c.ends_split.restype = e.k.k_split.restype = e.c.parts_take.restype = e.k.k_join.restype = C.c_size_t
    e.c.parts_size.restype = e.c.ends_part.restype = C.c_size_t
    e.k.k_joiner.restype = C.c_void_p
    e.k.k_join.argtypes = [C.c_void_p, C.c_char_p, C.c_size_t, C.c_char_p]
    held, joiner, room = C.create_string_buffer(e.c.parts_size()), e.k.k_joiner(), C.create_string_buffer(4096)

    def bl616_takes(part):
        n = e.c.parts_take(held, part, C.c_size_t(len(part)))
        return held.raw[:n]

    def kernel_takes(part):
        n = e.k.k_join(joiner, part, len(part), room)
        return room.raw[:n]

    counts = C.c_uint8(0), C.c_uint8(0)
    for _ in range(rounds):
        n = r.choice([1, 14, 60, 238, 239, 240, 478, 479, 1513, 1514, r.randrange(1, 1515)])
        frame = r.randbytes(n)
        cut = []
        for split, count in ((e.c.ends_split, counts[0]), (e.k.k_split, counts[1])):
            size = split(frame, C.c_size_t(n), C.byref(count), room)
            cut.append(pieces(room.raw[:size]))
        expect("both cut alike", cut[0] == cut[1])
        expect("in few", len(cut[0]) == (n + 238) // 239 and all(len(p) <= MAX for p in cut[0]))
        for name, takes in (("BL616", bl616_takes), ("kernel", kernel_takes)):
            got = [takes(p) for p in cut[0]]
            expect(f"the {name} puts it together", got == [b""] * (len(got) - 1) + [frame])
            if len(cut[0]) > 1:
                gone = r.randrange(len(cut[0]))
                expect(f"the {name} without a part", not any(takes(p) for i, p in enumerate(cut[0]) if i != gone))
                expect(f"the {name} the next time", [takes(p) for p in cut[0]][-1] == frame)
            for junk in (b"", b"\xc0", b"\x00" + bytes(239)):
                expect(f"the {name} of nonsense", takes(junk) == b"")
            # One that never ends.
            takes(b"\x80" + bytes(239))
            expect(f"the {name} of too long a one",
                   not any(takes(bytes([(1 + i) & 63 | (64 if i > 6 else 0)]) + bytes(239)) for i in range(9)))


def flow(e, rounds):
    """The BL616 against a buffer that a kernel empties, and the kernel's word of it."""
    r = random.Random(3)
    e.c.flow_send.restype = C.c_bool
    e.c.flow_size.restype = C.c_size_t
    f = C.create_string_buffer(e.c.flow_size())

    def send(n, now):
        return e.c.flow_send(f, C.c_size_t(n), C.c_uint64(now))

    for _ in range(rounds):
        tells, now, wire = r.random() < 0.8, r.randrange(1 << 40), 0
        every = r.choice([1, 2, 10]) if tells else 10
        loses = tells and r.random() < 0.3
        e.c.flow_start(f)
        fill = taken = sent = told = 0
        if tells:
            e.c.flow_taken(f, 0, C.c_uint64(now))
        quiet, worst_quiet = 0, 0
        for tick in range(600):
            now += 1
            room = 500                      # the wire carries this in a millisecond
            went = 0
            while True:
                n = r.randrange(6, 247)
                if room < n or not send(n, now):
                    break
                room -= n
                sent += n
                went += n
                arrived = n
                if loses and r.random() < 0.02:
                    arrived -= r.randrange(1, n + 1)  # to noise
                fill += arrived
                expect("the buffer holds it", fill <= 512)
            quiet = 0 if went else quiet + 1
            worst_quiet = max(worst_quiet, quiet)
            if tick % every == every - 1:
                taken, fill = taken + fill, 0
                if tells and taken != told:
                    told = taken
                    e.c.flow_taken(f, C.c_uint32(taken & 0xffffffff), C.c_uint64(now))
        # Lost bytes hold it up, and it goes on.
        expect("never stuck", worst_quiet <= (105 if loses else 15))
        if tells and not loses and every == 1:
            expect("fast", sent > 600 * 200)
        if not tells:
            expect("slow", 600 * 15 < sent < 600 * 21)
        # A kernel that says nothing for a while, and then of all at once.
        if tells and not loses:
            for _ in range(130):
                now += 1
                n = send(200, now) and 200
                sent += n
            taken = sent
            e.c.flow_taken(f, C.c_uint32(taken), C.c_uint64(now))
            expect("and knows it is empty", send(200, now) and send(200, now) and not send(200, now))
            now += 1
            e.c.flow_taken(f, C.c_uint32(taken + 100), C.c_uint64(now))
            expect("and how full it is", send(200, now) and not send(100, now))
    # Bytes that never arrived do not take room for good.
    for _ in range(rounds):
        now, lost = r.randrange(1 << 40), r.randrange(1, 400)
        e.c.flow_start(f)
        e.c.flow_taken(f, 0, C.c_uint64(now))
        expect("they go", send(lost, now))
        expect("and later others", send(240, now + 200))
        e.c.flow_taken(f, 240, C.c_uint64(now + 201))
        expect("with all the room", send(240, now + 201) and send(240, now + 201) and not send(60, now + 201))


def one(root, rounds):
    with tempfile.TemporaryDirectory() as work:
        e = Ends(*build(root, work))
        judge(e, rounds)
        frames(e, rounds // 2)
        flow(e, rounds // 20)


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
