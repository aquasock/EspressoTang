#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare the kernel's screen terminal with pyte, a terminal in Python.

    tests/screen/run.py             random text and sequences, and set cases
    tests/screen/run.py --mutants   show that planted bugs are caught

Needs pyte (pip install pyte); PYTHONPATH may say where it is.
"""
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile

import pyte

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
CARGO = os.path.expanduser("~/.cargo/bin/cargo")
COLS, ROWS = 90, 35
NAMES = ["black", "red", "green", "brown", "blue", "magenta", "cyan", "white"]
MUTANTS = [
    ("term.rs", "self.wrap = true;", "self.go(0, y); self.line_feed();"),
    ("term.rs", "let after = self.x + self.wrap as usize;", "let after = self.x;"),
    ("term.rs", "1 => (0, self.x + 1),", "1 => (0, self.x),"),
    ("term.rs", "(self.x / 8 + 1) * 8", "self.x + 8"),
    ("term.rs", "self.line_mut(ROWS - 1).fill(blank);", ""),
    ("term.rs", "0 => self.y + 1..ROWS,", "0 => self.y..ROWS,"),
    ("term.rs", "7 => self.pen.inverse = true,", ""),
    ("term.rs", "b'u' => self.restore(),", ""),
    ("term.rs", "Some(5) => rest.next().map(|n| n as u8),", "Some(5) => None,"),
    ("term.rs", "self.more = 0;\n            self.put(u32::MAX);", "self.more = 0;"),
]


class Reference(pyte.Screen):
    """pyte with what xterm does and it does not: the colour in use for the
    line that scrolling brings in and for all that is erased, and no wrap
    outstanding after the cursor is moved up, down or back to a saved place."""

    def index(self):
        scrolls = self.cursor.y == self.lines - 1
        super().index()
        if scrolls:
            for x in range(self.columns):
                self.buffer[self.cursor.y][x] = self.cursor.attrs._replace(data=" ")

    def erase_in_display(self, how=0, *args, **kwargs):
        # It passes over cells it never wrote.
        for y in range(self.lines):
            for x in range(self.columns):
                self.buffer[y][x] = self.buffer[y][x]
        super().erase_in_display(how, *args, **kwargs)

    def cursor_up(self, count=None):
        super().cursor_up(count)
        self.ensure_hbounds()

    def cursor_down(self, count=None):
        super().cursor_down(count)
        self.ensure_hbounds()

    def cursor_to_line(self, line=None):
        super().cursor_to_line(line)
        self.ensure_hbounds()

    def restore_cursor(self):
        super().restore_cursor()
        self.ensure_hbounds()


def colour(name, default, bright=False):
    if name == "default":
        name = NAMES[default]
    name = name.replace("bfight", "bright")     # pyte's own spelling of one
    if name.startswith("bright"):
        name = name.removeprefix("bright")
        return 8 + NAMES.index("brown" if name == "yellow" else name)
    if name in NAMES:
        return NAMES.index(name) + 8 * bright
    return name


def xterm256(index):
    if index < 16:
        return index
    if index < 232:
        level = [0, 95, 135, 175, 215, 255]
        c = index - 16
        return "%02x%02x%02x" % (level[c // 36], level[c // 6 % 6], level[c % 6])
    return "%02x%02x%02x" % ((8 + 10 * (index - 232),) * 3)


def reference(data):
    screen = Reference(COLS, ROWS)
    pyte.ByteStream(screen).feed(data)
    cells = []
    for y in range(ROWS):
        for x in range(COLS):
            c = screen.buffer[y][x]
            fg, bg = colour(c.fg, 7, c.bold), colour(c.bg, 0)
            char = c.data[:1] or " "
            cells.append((char, bg, fg) if c.reverse else (char, fg, bg))
    # pyte's cursor stands past a full line's end.
    return cells, (min(screen.cursor.x, COLS - 1), screen.cursor.y)


def ours(tool, cases):
    data = b"".join(struct.pack("<I", len(c)) + c for c in cases)
    out = subprocess.run([tool, "grid"], input=data, capture_output=True, check=True, timeout=60).stdout
    size = COLS * ROWS * 4 + 2
    assert len(out) == size * len(cases), "not a grid for each case"
    for at in range(0, len(out), size):
        grid = out[at:at + size]
        cells = [(chr(ch), xterm256(fg), xterm256(bg)) for ch, fg, bg in struct.iter_unpack("<HBB", grid[:-2])]
        yield cells, tuple(grid[-2:])


def random_case(r):
    n = lambda top: str(r.randrange(top)) if r.random() < 0.9 else ""
    out = []
    for _ in range(r.randrange(5, 250)):
        kind = r.randrange(20)
        if kind < 6:
            out.append("".join(chr(r.randrange(33, 127)) for _ in range(r.randrange(1, 40))))
        elif kind == 6:
            out.append("#" * r.randrange(80, 200))
        elif kind < 9:
            out.append("\r\n" * r.choice([1, 1, 1, 2, 40]))
        elif kind == 9:
            out.append(r.choice(["\r", "\n", "\b", "\b \b", "\t", "\t\t", "\x07"]))
        elif kind == 10:
            out.append(r.choice(["─│┌┐└┘", "↑↓", "é", "█▒", "ж"]))
        elif kind < 13:
            out.append(f"\x1b[{n(12)}{r.choice('ABCDEFG')}" if r.random() < 0.8 else f"\x1b[{n(40)}d")
        elif kind == 13:
            out.append(f"\x1b[{n(45)};{n(100)}{r.choice('Hf')}")
        elif kind == 14:
            out.append(f"\x1b[{r.choice(['', '0', '1', '2'])}{r.choice('JKKK')}")
        elif kind < 18:
            codes = [0, 1, 7, 22, 27, 39, 49, *range(30, 38), *range(40, 48), *range(90, 98), *range(100, 108)]
            if r.random() < 0.2:
                out.append(f"\x1b[{r.choice([38, 48])};5;{r.randrange(16, 256)}m")
            else:
                out.append("\x1b[" + ";".join(str(r.choice(codes)) for _ in range(r.randrange(4))) + "m")
        elif kind == 18:
            # Saved first: what an unsaved place is differs between terminals.
            out.append("\x1b7" + "x" * r.randrange(9) + "\x1b[3;4H" + "\x1b8")
        else:
            out.append(r.choice(["\x1b]0;a title\x07", "\x1b(B", "\x1b[?7h", "\x1b[c"][:3]))
    return "".join(out).encode()


def set_cases():
    """(name, bytes, the first lines' text, cursor) where pyte is no guide."""
    full = "x" * COLS
    prompt = "\x1b[32mhost:~$ \x1b[0m"
    return [
        ("a full line does not wrap yet", full.encode(), [full, ""], (COLS - 1, 0)),
        ("a full line redrawn keeps its end", f"\r{full}\x1b[K".encode(), [full, ""], (COLS - 1, 0)),
        ("CR LF after a full line", (full + "\r\ny").encode(), [full, "y"], (1, 1)),
        ("the shell's redraw of a wrapped line",
         (prompt + "a" * 90 + "\x1b[1A\r" + prompt + "a" * 89 + "\x1b[K").encode(),
         ["host:~$ " + "a" * (COLS - 8), "a" * (97 - COLS)], (97 - COLS, 1)),
        ("CSI s and u", b"ab\x1b[sxyz\x1b[u_", ["ab_yz"], (3, 0)),
        ("bad UTF-8", b"a\xffb\xc3(c\xe2\x94d\xc0\xafe\xf0\x9f\x98\x80f",
         ["a\ufffdb\ufffd(c\ufffdd\ufffde\ufffdf"], (12, 0)),
        ("no cursor", b"\x1b[?25l", [""], (255, 255)),
        ("a cursor again", b"\x1b[?25l\x1b[?25h", [""], (0, 0)),
        ("a cut sequence", b"\x1b[31\x18ok", ["ok"], (2, 0)),
        ("many parameters", b"\x1b[" + b"1;" * 60 + b"999999999999mok", ["ok"], (2, 0)),
        ("a reset", b"one\x1b[31m\x1bctwo", ["two"], (3, 0)),
        ("true colour", b"\x1b[38;2;255;0;95mx", ["x"], (1, 0)),
        ("a colour cut short", b"\x1b[38;5mx\x1b[48;2;1mx", ["xx"], (2, 0)),
    ]


def judge(tool, count, quiet=False):
    r = random.Random(1)
    cases = [random_case(r) for _ in range(count)]
    bad = 0
    for i, (data, (cells, cursor)) in enumerate(zip(cases, ours(tool, cases))):
        want, at = reference(data)
        wrong = next((k for k in range(len(want)) if want[k] != cells[k]), None)
        if wrong is not None or cursor != at:
            bad += 1
            if not quiet and bad < 4:
                print(f"case {i}: cursor {cursor} for {at}", end="")
                if wrong is not None:
                    print(f"; at {wrong % COLS},{wrong // COLS} {cells[wrong]} for {want[wrong]}", end="")
                print(f"\n  {data[-300:]!r}")
    fixed = set_cases()
    for (name, _, lines, at), (cells, cursor) in zip(fixed, ours(tool, [c[1] for c in fixed])):
        got = ["".join(c[0] for c in cells[y * COLS:][:COLS]).rstrip() for y in range(len(lines))]
        if got != lines or cursor != at:
            bad += 1
            if not quiet:
                print(f"{name}: {got} {cursor}")
    # Bytes at random must only not panic.
    noise = [random.Random(i).randbytes(3000) for i in range(200)]
    list(ours(tool, noise))
    return bad, count + len(fixed)


def build(source, target):
    subprocess.run([CARGO, "build", "--release", "--quiet", "--target-dir", target], cwd=source, check=True)
    return os.path.join(target, "x86_64-unknown-linux-gnu/release/screen-test")


def main():
    tool = build(HERE, os.path.join(HERE, "target"))
    bad, count = judge(tool, 1500)
    print(f"{count - bad} of {count} as they should be, and 200 of noise survived")
    if "--mutants" in sys.argv:
        with tempfile.TemporaryDirectory() as work:
            shutil.copytree(HERE, f"{work}/tests/screen", ignore=shutil.ignore_patterns("target"))
            for name, old, new in MUTANTS:
                shutil.copytree(f"{ROOT}/kernel/src/screen", f"{work}/kernel/src/screen", dirs_exist_ok=True)
                path = f"{work}/kernel/src/screen/{name}"
                text = open(path).read()
                assert text.count(old) == 1, old
                open(path, "w").write(text.replace(old, new))
                try:
                    caught = judge(build(f"{work}/tests/screen", f"{work}/target"), 300, quiet=True)[0]
                except subprocess.CalledProcessError:
                    caught = "a panic"
                print(f"{'caught' if caught else 'MISSED'} ({caught}): {old.splitlines()[0]}")
                bad += not caught
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
