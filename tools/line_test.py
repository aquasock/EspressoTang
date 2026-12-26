#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the shell's line editing on the board, over lines that wrap.

    tools/line_test.py [seed]

Types keys at random at the prompt of the system that is running and shows what
the shell writes to a terminal of the screen's size, pyte's. After each batch
the line must be there once, as an editor's model has it, with the cursor in its
place, nothing below it and what was above untouched. Runs no command. Needs
pyte (pip install pyte); PYTHONPATH may say where it is.
"""
import random
import sys
import time

import pyte

import one_wire

COLS, ROWS = 90, 35
LEFT, RIGHT, HOME, END = b"\x1b[D", b"\x1b[C", b"\x01", b"\x05"
ABOVE = "above"


class Terminal(pyte.Screen):
    """Erasing at a full row's end takes its last character, as in xterm, and
    going up or down ends an outstanding wrap."""

    def cursor_up(self, count=None):
        super().cursor_up(count)
        self.ensure_hbounds()

    def erase_in_line(self, how=0, private=False):
        self.ensure_hbounds()
        super().erase_in_line(how, private)


class Board:
    def __init__(self, ser):
        self.ser, self.log = ser, b""
        self.screen = Terminal(COLS, ROWS)
        self.stream = pyte.ByteStream(self.screen)

    def keys(self, data, quiet=0.12):
        """Type, then take what comes until nothing does."""
        self.ser.write(data)
        last = time.monotonic()
        while time.monotonic() - last < quiet:
            got = self.ser.read(max(1, self.ser.in_waiting))
            if got:
                last, self.log = time.monotonic(), self.log + got
                self.stream.feed(got)

    def rows(self):
        return [line.rstrip() for line in self.screen.display]


def expect(prompt, text, pos):
    """The rows the line takes and where the cursor is, from its first."""
    line = prompt + text
    rows = [line[i:i + COLS].rstrip() for i in range(0, max(len(line), 1), COLS)]
    at = len(prompt) + pos
    if pos == len(text) and at % COLS == 0:
        return rows, (COLS - 1, at // COLS - 1)
    return rows, (at % COLS, at // COLS)


def edit(r, text, pos):
    """One key or a few; returns them with the text and place they leave."""
    kind = r.randrange(12)
    if kind < 4 and len(text) < 235:
        new = "".join(r.choice("abcdefgh12345 ") for _ in range(r.choice([1, 1, 2, 12])))
        return new.encode(), text[:pos] + new + text[pos:], pos + len(new)
    if kind < 7:
        n = min(pos, r.choice([1, 1, 2, 9]))
        return b"\x7f" * n, text[:pos - n] + text[pos:], pos - n
    if kind == 7:
        n = min(pos, r.choice([1, 5, 40]))
        return LEFT * n, text, pos - n
    if kind == 8:
        n = min(len(text) - pos, r.choice([1, 5, 40]))
        return RIGHT * n, text, pos + n
    if kind == 9:
        return r.choice([(HOME, text, 0), (END, text, len(text))])
    if kind == 10 and r.random() < 0.3:
        return b"\x0b", text[:pos], pos
    return b"", text, pos


def main():
    r = random.Random(int(sys.argv[1]) if len(sys.argv) > 1 else 1)
    with one_wire.open_port(timeout=0.01) as ser:
        board = Board(ser)
        board.keys(b"\x03", 0.5)
        board.keys(b"\x0c", 0.5)
        prompt = board.rows()[0] + " "
        bad = checks = 0

        def check(name, text, pos, top):
            nonlocal bad, checks
            checks += 1
            rows, (x, y) = expect(prompt, text, pos)
            # A line longer than what is left of the screen scrolls it.
            top = min(top, ROWS - len(rows))
            # Over Wi-Fi what is shown can come late.
            end = time.monotonic() + (5 if one_wire.BOARD else 0)
            while True:
                got = board.rows()[top:]
                cursor = min(board.screen.cursor.x, COLS - 1), board.screen.cursor.y
                want = rows + [""] * (len(got) - len(rows))
                right = got == want and cursor == (x, top + y)
                if right or time.monotonic() > end:
                    break
                board.keys(b"")
            if not right:
                bad += 1
                if bad < 4:
                    print(f"{name}: cursor {cursor} for {(x, top + y)}\n  got  {got[:4]}\n  want {want[:4]}\n"
                          f"  from {board.log[-400:]!r}")
                board.keys(b"\x03", 0.3)
                board.keys(b"\x0c", 0.3)
                return False
            return True

        # As it was found: typed onto a second row, and taken back.
        fill = COLS - len(prompt)
        for text in ["g" * (fill + 3)]:
            board.keys(text.encode())
            check("two rows", text, len(text), 0)
            for left in range(fill + 2, fill - 4, -1):
                board.keys(b"\x7f")
                check(f"back to {left}", "g" * left, left, 0)
            board.keys(b"\x03", 0.3)

        for low in (False, True):       # from the top of the screen, then the bottom
            end = time.monotonic() + 22
            while time.monotonic() < end:
                board.keys(b"\x0c", 0.2)
                top = 0
                if low:
                    board.keys(b"\r" * (ROWS + 2), 0.3)
                    top = ROWS - 1
                text, pos, lowest = "", 0, top
                for _ in range(25):
                    keys, text, pos = edit(r, text, pos)
                    if r.random() < 0.15 and len(text) < 100:
                        more = "w" * (COLS - (len(prompt) + len(text)) % COLS)
                        keys, text, pos = keys + more.encode(), text[:pos] + more + text[pos:], pos + len(more)
                    board.keys(keys)
                    # Once scrolled up, the line stays there as it gets shorter.
                    lowest = min(lowest, ROWS - len(expect(prompt, text, pos)[0]))
                    if not check(repr(keys), text, pos, lowest):
                        break
                board.keys(b"\x03", 0.2)
        print(f"{checks - bad} of {checks} as they should be")
        return bad != 0


if __name__ == "__main__":
    sys.exit(main())
