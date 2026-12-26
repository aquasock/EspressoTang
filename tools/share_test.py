#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test /dev/share, the console for one more user, and /dev/random on the board.

    tools/share_test.py

Uses the kernel that is running, in either radio's mode, and exits its shell
once. The last lines are the verdicts. Half a minute.
"""
import re
import sys
import time

import one_wire

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def main():
    one_wire.usb_only("it compares what two users of the console see")
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def read_for(seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            sh.read()

    def readers():
        return len(re.findall(r"\bcat\b", sh.run("ps")[1]))

    def heard(who):
        """How often that reader had the words, or -1."""
        text = sh.run(f"cat /tmp/{who} | grep '{word}' | wc -l")[1].strip()
        return int(text) if text.isdigit() else -1

    # A new one each time: a reader starts with what was shown before it.
    word = f"only-the-second-{time.time_ns()}"

    # What the console shows is what is read.
    sh.run("cat /dev/share > /tmp/first &")
    read_for(0.3)
    sh.log = b""
    status, text = sh.run("seq 1 5000")
    read_for(0.3)
    lines = "\r\n".join(map(str, range(1, 5001)))
    check("the console showed it all", status == 0 and lines in text)

    # One reader at a time.
    check("one reader", readers() == 1)
    sh.run("cat /dev/share > /tmp/second &")
    read_for(0.3)
    check("a second takes its place", readers() == 1)
    # Not before: it would read what it writes.
    kept = sh.run("cat /tmp/first")[1]
    check("the first had it all", lines in kept.replace("\r\r\n", "\r\n"), f"{len(kept)} characters")
    sh.run(f"echo {word}")
    read_for(0.2)
    check("and the first has no more", heard("first") == 0)
    check("which the second has", heard("second") >= 2)

    # What is written is typed.
    sh.run("printf 'echo ty%s\\r' ped > /dev/share")
    read_for(0.5)
    check("a typed command runs", b"\ntyped\r\n" in sh.log)
    sh.run("echo \"sleep 1; printf '\\x03' > /dev/share\" > /tmp/stop")
    sh.run("cat /tmp/stop")
    sh.run("sh /tmp/stop &")
    began = time.monotonic()
    try:
        status = sh.run("sleep 8", 12)[0]
    except OSError:
        status = None
    took = time.monotonic() - began
    check("a typed Ctrl-C stops a program", status == 130 and took < 4, f"status {status}, {took:.1f} s")
    keys = "printf '\\x1c\\x1c\\x1c\\x1c'"
    check("printf sends Ctrl-\\", "1c 1c 1c 1c" in sh.run(f"{keys} | hexdump")[1])
    sh.run(f"{keys} > /dev/share")
    read_for(0.5)
    check("Ctrl-\\ does not stop the board", sh.run("echo here")[1].strip() == "here")

    # The shell's exit ends the reader, and a new one can begin.
    sh.pending = b""
    ser.write(b"exit\r")
    read_for(1)
    sh.pending = b""
    ser.write(b"\r")
    sh.wait(one_wire.PROMPT, 5)
    check("the reader ended with the shell", readers() == 0)
    sh.run("cat /dev/share > /tmp/third &")
    read_for(0.3)
    check("and the next shell has one", readers() == 1)
    pid = re.search(r"^ *(\d+) .*\bcat\b", sh.run("ps")[1], re.M)
    if pid:
        sh.run(f"kill {pid[1]}")

    # Random numbers, which need Wi-Fi's messages.
    wifi = "Wi-Fi mode" in sh.run("wifi")[1] or "address:" in sh.run("cat /dev/net")[1]
    sh.start("hexdump /dev/random | head -n 64")
    try:
        text = sh.finish(20 if wifi else 3)[1]
        rows = [line.split("|")[0].split()[1:] for line in text.splitlines()]
        rows = [tuple(row) for row in rows if len(row) >= 8]
        check("random numbers, none twice", len(rows) == 64 and len(set(rows)) == 64, text[:200])
    except OSError:
        ser.write(b"\x03")
        sh.wait(one_wire.PROMPT, 5)
        check("no random numbers without Wi-Fi, and Ctrl-C ends the wait", not wifi)
    sh.run("rm /tmp/first /tmp/second /tmp/third /tmp/stop")

    print("\n")
    for name, ok, detail in results:
        print("pass" if ok else "FAIL", name, "" if ok else detail)
    bad = sum(not ok for _, ok, _ in results)
    print(f"{len(results) - bad} of {len(results)} passed")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
