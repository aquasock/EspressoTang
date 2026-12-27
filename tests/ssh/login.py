#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""What tools/over_ssh.py takes the console to be in, by the end of what it showed.

    tests/ssh/login.py
"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../tools"))
from over_ssh import BUSY, IDLE, LAUNCHER, console_is

PROMPT = b"\x1b[32mmytang:~$ \x1b[0m"
NOTICE = b"[The console is 90 columns by 35 lines, this window 0 by 0.]\r\n"
SSHD = b"\nsshd: ssh root@10.0.0.2, host key SHA256:0k+O1n\n"
FIRST = b"init: the launcher first; Ctrl-C or its Quit for the shell\r\n"
AGAIN = b"nes: the launcher again; Ctrl-C or its Quit for the shell\r\n"
BOOT = b"SELFTEST PASS\r\n61 programs in /bin\r\n"
wrong = 0
for shown, wanted in (
    (b"", BUSY), (NOTICE, BUSY), (NOTICE + BOOT, BUSY),
    (PROMPT, IDLE), (NOTICE + BOOT + PROMPT, IDLE), (PROMPT + SSHD, IDLE), (PROMPT + SSHD + SSHD, IDLE),
    (PROMPT + b"half a comm", IDLE),
    (PROMPT + b"launcher\r\n", BUSY), (PROMPT + b"cat\r\n" + SSHD, BUSY), (PROMPT + b"echo '$ '\r\n$ \r\n", BUSY),
    (PROMPT + b"\r\n" + PROMPT, IDLE), (PROMPT + b"ls\r\na b\r\n" + PROMPT, IDLE),
    (BOOT + FIRST, LAUNCHER), (BOOT + FIRST + SSHD, LAUNCHER), (BOOT + FIRST + b"^C\r\n" + PROMPT, IDLE),
    (BOOT + b"nes: nothing new was saved\r\n" + SSHD, BUSY),        # storing what a game left
    (BOOT + b"nes: nothing new was saved\r\n" + AGAIN + SSHD, LAUNCHER),
    (BOOT + FIRST + b"^C\r\n" + PROMPT + b"nes 'a game'\r\n", BUSY),
):
    got = console_is(shown)
    if got != wanted:
        wrong += 1
        print(f"FAIL  {got}, not {wanted}: {shown!r}")
print("FAIL" if wrong else "PASS")
sys.exit(wrong != 0)
