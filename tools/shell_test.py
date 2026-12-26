#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the shell, its programs and the kernel under them on the board.

    tools/shell_test.py [--kernel ELF]

Loads ELF first if given, else uses the kernel that is running. Everything the
board says is printed; the last lines are the verdicts. About a minute.
"""
import argparse
import re
import sys
import time

import one_wire

results = []
began = time.monotonic()


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail, time.monotonic() - began))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel")
    args = parser.parse_args()
    if args.kernel and one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def expect(command, status, output=None, seconds=8):
        try:
            got, text = sh.run(command, seconds)
        except OSError as error:
            check(command, False, str(error))
            ser.write(b"\x03")
            sh.wait(rb"status=-?\d+", 5)
            sh.wait(one_wire.PROMPT, 5)
            return ""
        text = text.replace("\r\n", "\n").strip()
        ok = got == status and (output is None or re.fullmatch(output, text, re.S))
        check(command, ok, f"status {got}, output {text[-200:]!r}")
        return text

    def key(command, keys, status, output=None, after=0.7):
        """Start a command, type at it, and expect it to end."""
        sh.start(command)
        for k in keys:
            end = time.monotonic() + after
            while time.monotonic() < end:
                sh.read()
            ser.write(k)
        start = time.monotonic()
        try:
            got, text = sh.finish(5)
        except OSError as error:
            check(f"{command} + {keys}", False, str(error))
            raise
        took = time.monotonic() - start
        ok = (status is None or got == status) and (output is None or re.search(output, text, re.S))
        check(f"{command} + {keys}", ok and took < 1, f"status {got}, {took:.2f} s, {text[-200:]!r}")
        return got

    def used():
        return int(re.search(r"MemUsed: +(\d+)", sh.run("cat /proc/meminfo")[1])[1])

    # Files and pipes.
    expect("echo one two > /tmp/a; cat /tmp/a", 0, "one two")
    expect("echo three >> /tmp/a; wc -l /tmp/a", 0, r"2 /tmp/a")
    expect("mkdir /tmp/d; cp /bin/sh /tmp/d/s; ls /tmp/d", 0, r"s\s*")
    expect("mv /tmp/d/s /tmp/d/t; rm /tmp/d/t; rmdir /tmp/d; ls /tmp/d", 1)
    expect("echo a > /tmp/ma; echo b > /tmp/mb; mkdir /tmp/md; mv /tmp/ma /tmp/mb /tmp/md", 1, "mv: .* nothing was moved")
    expect("cat /tmp/ma /tmp/mb; ls /tmp/md; rm -r /tmp/ma /tmp/mb /tmp/md", 0, r"a\s+b\s*$")
    # More names than any one buffer holds: 300 of them, 17 KB as the kernel gives them.
    long = "with-a-name-as-long-as-those-of-the-games"
    sh.run("mkdir /tmp/big")
    names = [f"/tmp/big/{n:03}-{long}" for n in range(300)]
    for n in range(0, 300, 4):                  # a line takes 256 letters
        sh.run("touch " + " ".join(names[n:n + 4]))
    expect("ls /tmp/big | wc -l", 0, "300")
    expect("ls -l /tmp/big | wc -l", 0, "300")
    expect("find /tmp/big | wc -l", 0, "301")
    expect(f"find /tmp/big -name 299-{long}", 0, f"/tmp/big/299-{long}")
    expect("cp -r /tmp/big /tmp/big2; echo $?; ls /tmp/big2 | wc -l", 0, r"0\s+300")
    expect("chmod -R -v 600 /tmp/big2 | wc -l", 0, "301")
    expect("rm -r /tmp/big2; echo $?; ls /tmp/big2", 1, r"0\s.*cannot read")
    # What cannot be copied is said, and the rest is copied.
    deep = "/tmp/" + "d" * 80
    expect(f"mkdir {deep}; cp -r /tmp/big {deep}", 1, "cp: .*the path is too long")
    expect(f"rm -r /tmp/big {deep}; ls /tmp", 0, "(?!.*(big|ddd)).*")
    expect("find /nothing", 1)
    expect("cat /nothing", 1)
    expect("nosuchprogram", 127)
    expect("seq 1 20000 | sort -n | tail -n 1", 0, "20000")
    expect("seq 1 20000 | cat | cat | grep 7 | wc -l", 0,
           str(sum("7" in str(n) for n in range(1, 20001))))
    expect("yes | head -n 1000 | wc -l", 0, "1000")
    expect("seq 1 100000 | cat | wc", 0, r"100000\s+100000\s+588895", 20)
    expect("seq 1 20000 | true", 0, "")
    expect("cat /bin/sh | cat > /tmp/s; wc -c /tmp/s /bin/sh", 0)
    expect("echo 'echo script $1' > /tmp/x; sh /tmp/x arg", 0, "script arg")

    # Nothing lost on the way: far more than the bridge can buffer.
    expect("seq 1 40000", 0, "\n".join(map(str, range(1, 40001))))

    # The keyboard, and stopping programs.
    spin = key("misbehave spin", [b"\x03"], None, r"\^C")
    check("an ended program's status", spin == 130, str(spin))
    key("misbehave spin", [b"\x1a"], 148, r"Stopped +misbehave spin")
    expect("jobs", 0, r"\[1\] Stopped +misbehave spin")
    expect("bg", 0)
    expect("jobs", 0, r"\[1\] Running +misbehave spin")
    key("fg", [b"\x1a"], 148, "Stopped")
    key("fg %1", [b"\x03"], 130)
    key("yes | cat > /dev/null", [b"\x1a"], 148, "Stopped")
    key("fg", [b"\x03"], 130)
    key("cat", [b"\x1a"], 148, "Stopped")
    key("fg", [b"back\r", b"\x04"], 0, "back\r\nback", 0.2)
    key("cat &", [b"\r"], 0)
    key("fg", [b"mine\r", b"\x04"], 0, "mine\r\nmine", 0.2)
    for _ in range(20):
        key("cat | wc -c", [b"abc\r", b"\x04"], 0, r"\s4\s", 0.02)
    expect("jobs", 0, "")
    key("sleep 100", [b"\x03"], spin)
    key("yes > /dev/null", [b"\x03"], spin)
    key("yes", [b"\x03"], spin)
    key("yes | cat > /dev/null", [b"\x03"], None)
    key("cat", [b"\x03"], spin)
    key("cat", [b"hellp\x7fo\r", b"\x04"], 0, r"\x08 \x08o\r\nhello\r\n", 0.2)
    expect("ps", 0)
    sh.run("sleep 100 &")
    pid = re.search(r"^ *(\d+) .*\bsleep\b", sh.run("ps")[1], re.M)
    check("a background program", pid)
    if pid:
        expect(f"kill {pid[1]}", 0)
        time.sleep(0.2)
        check("killed in the background", "sleep" not in sh.run("ps")[1])

    # Programs that go wrong, and only they.
    expect("misbehave null", 128 + 11)
    expect("misbehave jump", 128 + 4)     # address 0 reads as zeros
    expect("misbehave illegal", 128 + 4)
    expect("misbehave overflow", 128 + 11)
    expect("misbehave signal", 0, "signal handler ran and returned")
    text = expect("badptr", 0)
    check("badptr has no FAIL", "FAIL" not in text)

    # Memory comes back, with the scheduler's soak running beside the shell.
    def soaked(command, seconds):
        sh.log = b""
        sh.run(command)
        end = time.monotonic() + seconds + 10
        while not re.search(rb"SOAK (PASS|FAIL)", sh.log) and time.monotonic() < end:
            yield

    before = used()
    programs = 0
    for _ in soaked("echo soak 15 > /dev/ktest", 15):
        got, text = sh.run("true; false; ls /bin | wc -l; misbehave null")
        programs += 5
        if got != 139:
            check("a round beside the soak", False, text[-300:])
            break
    check("the soak's registers", b"faults 0 and 0" in sh.log and b"woken 0 late" in sh.log)
    time.sleep(0.5)
    after = used()
    check(f"{programs} programs beside a soak, {before} to {after} kB", abs(after - before) <= 16 and programs > 50)
    # Exactly none, with a directory where the shell's history file would grow.
    history = "/tmp/.sh_history"
    expect(f"rm {history}; mkdir {history}", 0)     # one line: each is kept before it runs
    sh.run("echo 'ls /etc | cat > /dev/null; misbehave null > /dev/null' > /tmp/m")
    sh.run("cat /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m /tmp/m > /tmp/n")
    sizes = set()
    for _ in range(4):
        for _ in range(3):
            sh.run("sh /tmp/n")
        sizes.add(used())
    check(f"360 programs from scripts, {sizes} kB", len(sizes) == 1)
    expect(f"rmdir {history}", 0)
    for _ in soaked("echo soak 4 > /dev/ktest", 4):
        sh.read()
    check("a soak alone, with no leak", b"SOAK PASS" in sh.log)
    expect("ps", 0)

    print("\n")
    for name, ok, detail, at in results:
        print(f"{at:5.1f} s", "pass" if ok else "FAIL", name, "" if ok else detail)
    bad = sum(not ok for _, ok, *_ in results)
    print(f"{len(results) - bad} of {len(results)} passed")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
