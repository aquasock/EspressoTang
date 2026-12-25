#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the board's SSH server with this PC's ssh.

    tools/ssh_test.py [--key FILE]

KEY's public half is in the board's /root/.ssh/authorized_keys; the default is
~/.ssh/espressotang. Uses the system that is running, in Wi-Fi mode, over USB
too. Keeps the host key it sees in a file of its own. Two minutes, half of them
for logins that are left hanging.
"""
import argparse
import hashlib
import os
import random
import re
import select
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time

import one_wire

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


class Client:
    """ssh, with what one_wire.Shell needs of a serial port."""

    def __init__(self, where, key, known, *options):
        self.process = subprocess.Popen(
            ["ssh", "-F", "none", "-tt", "-i", key, "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none",
             "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", f"UserKnownHostsFile={known}",
             *options, f"root@{where}"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0)
        self.in_waiting = 65536

    def read(self, _):
        out = self.process.stdout
        if not select.select([out], [], [], 0.05)[0]:
            return b""
        data = os.read(out.fileno(), 65536)
        if not data:
            time.sleep(0.05)
        return data

    def write(self, data):
        self.process.stdin.write(data)

    def ends(self, seconds=5):
        """Its status and what it said to the user."""
        try:
            self.process.stdin.close()
            said = self.process.stderr.read().decode()
            return self.process.wait(seconds), said
        except subprocess.TimeoutExpired:
            self.process.kill()
            return None, ""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--key", default=os.path.expanduser("~/.ssh/espressotang"))
    key = parser.parse_args().key
    work = tempfile.TemporaryDirectory()
    known = f"{work.name}/known"
    ser = one_wire.open_port(timeout=0.05)
    usb = one_wire.Shell(ser)

    def usb_ready():
        usb.pending = b""
        ser.write(b"\x15\r")
        usb.wait(one_wire.PROMPT, 5)

    def usb_for(seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            usb.read()

    usb_ready()
    address = re.search(r"address: ([\d.]+)", usb.run("cat /dev/net")[1])
    if not address:
        print("\nThe board has no address: this needs Wi-Fi mode; see `wifi`.")
        return 1
    where = address[1]
    usb.run("rm /tmp/sshd.log")

    def login(*options):
        client = Client(where, key, known, *options)
        sh = one_wire.Shell(client)
        sh.wait(rb"\$ \x1b\[0m", 15)
        client.write(b"\x15\r")
        time.sleep(0.3)
        sh.read()
        sh.pending = b""
        client.write(b"\r")
        sh.wait(one_wire.PROMPT, 5)
        return client, sh

    # A session.
    began = time.monotonic()
    client, sh = login()
    took = time.monotonic() - began
    check("a command", sh.run("echo over ssh")[1].strip() == "over ssh")
    usb_for(0.2)
    check("which the console shows too", b"\nover ssh\r\n" in usb.log)
    lines = "\r\n".join(map(str, range(1, 40001)))
    began = time.monotonic()
    status, text = sh.run("seq 1 40000", 40)
    speed = len(lines) / (time.monotonic() - began) / 1000
    check("40,000 lines, none lost", status == 0 and text.strip() == lines, f"{len(text)} characters")
    usb_for(0.2)
    data = "".join(random.choice("abcdefghijklmnopqrstuvwxyz \n") for _ in range(20_000)) + "\n"
    sh.start("cat > /tmp/typed")
    time.sleep(0.3)
    client.write(data.encode())
    end = time.monotonic() + 3
    while time.monotonic() < end:
        sh.read()
    client.write(b"\x04")
    sh.finish()
    digest = hashlib.sha256(data.encode()).hexdigest()
    check("20,000 characters typed at once", digest in sh.run("sha256sum /tmp/typed")[1])
    sh.start("sleep 20")
    time.sleep(0.5)
    client.write(b"\x03")
    check("Ctrl-C", sh.finish(3)[0] == 130)
    client.write(b"\x1c" * 6)
    time.sleep(0.3)
    client.write(b"\x15\r")
    sh.pending = b""
    sh.wait(one_wire.PROMPT, 5)
    check("Ctrl-\\ does not stop the board", sh.run("echo here")[1].strip() == "here")

    # Who else comes takes its place, even from one that does not answer.
    client.process.send_signal(signal.SIGSTOP)
    second, sh = login()
    check("a second login", sh.run("echo second")[1].strip() == "second")
    client.process.send_signal(signal.SIGCONT)
    status, said = client.ends()
    check("ends the first, which says why", status == 255 and "another login" in said, (status, said[-200:]))
    check("one server", len(re.findall(r"\bsshd\b", sh.run("ps")[1])) == 1)

    # A connection that breaks off leaves the program running.
    sh.start("sleep 8; echo still here")
    time.sleep(0.5)
    second.process.kill()
    second.process.wait()
    time.sleep(1)
    third = Client(where, key, known)
    sh = one_wire.Shell(third)
    try:
        sh.wait(rb"\nstill here\r?\n", 15)
        check("a program goes on without its user", True)
    except OSError as error:
        check("a program goes on without its user", False, str(error)[-300:])
    sh.wait(one_wire.PROMPT, 5)
    third.write(b"exit\r")
    status, said = third.ends()
    check("exit ends the connection", status == 0, (status, said[-200:]))
    usb_for(0.5)
    usb_ready()

    # Those who may not.
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{work.name}/other"], check=True)
    for name, options, by in [("another key", [], f"{work.name}/other"), ("another user", ["-l", "admin"], key),
                              ("a password", ["-o", "PreferredAuthentications=password,keyboard-interactive"], key)]:
        status, said = Client(where, by, known, *options).ends(20)
        check(f"not by {name}", status == 255 and "Permission denied (publickey)" in said, (status, said[-200:]))
    for _ in range(20):
        try:
            with socket.create_connection((where, 22), 5) as peer:
                peer.sendall(random.randbytes(random.randrange(1, 3000)))
        except OSError:
            time.sleep(0.1)     # too many at once are refused
    client, sh = login()
    client.write(b"exit\r")
    check("rubbish does no harm", client.ends()[0] == 0)
    usb_for(0.5)
    usb_ready()

    lasted = []

    def hang():
        began = time.monotonic()
        with socket.create_connection((where, 22), 5) as peer:
            peer.settimeout(80)
            try:
                while peer.recv(4096):
                    pass
            except OSError:
                pass
        lasted.append(time.monotonic() - began)

    ended = threading.Thread(target=hang, daemon=True)
    ended.start()

    # Memory, over logins.
    def used():
        return int(re.search(r"MemUsed: +(\d+)", usb.run("cat /proc/meminfo")[1])[1])

    sizes = []
    for _ in range(3):
        for _ in range(8):
            client = Client(where, key, known)
            one_wire.Shell(client).wait(rb"\$ \x1b\[0m", 15)
            client.process.kill()
            client.process.wait()
        time.sleep(6)
        usb_ready()
        sizes.append(used())
    check(f"memory after 8, 16 and 24 logins: {sizes} kB", sizes[2] - sizes[1] <= 8)

    ended.join(70)
    check("a login that never comes ends after a minute", lasted and 58 < lasted[0] < 65, lasted)

    # All places taken by such.
    hanging = [socket.create_connection((where, 22), 5) for _ in range(6)]
    time.sleep(6)
    began = time.monotonic()
    client, sh = login()
    waited = time.monotonic() - began
    check("nor do they keep others out", waited < 6 and sh.run("echo in")[1].strip() == "in", f"{waited:.1f} s")
    client.write(b"exit\r")
    client.ends()
    for peer in hanging:
        peer.close()
    usb_for(0.5)
    usb_ready()

    # The server's own end.
    def server():
        found = re.search(r"^ *(\d+) .*\bsshd\b", usb.run("ps")[1], re.M)
        return found and found[1]

    pid = server()
    usb.run(f"kill -3 {pid}")        # to init as good as a crash
    time.sleep(1)
    gone = server() != pid
    end = time.monotonic() + 20
    while not (new := server()) and time.monotonic() < end:
        time.sleep(1)
    check("it is started again after a crash", gone and new, (pid, new))
    usb_for(1)
    client, sh = login()
    client.write(b"exit\r")
    check("with the same host key", client.ends()[0] == 0)
    usb_for(0.5)
    usb_ready()
    usb.run("cat /tmp/sshd.log | tail -n 5")
    usb.run(f"kill {server()}")
    usb_for(12)
    usb_ready()
    try:
        socket.create_connection((where, 22), 5).close()
        refused = False
    except ConnectionRefusedError:
        refused = True
    check("kill stops it for good", refused and not server())
    usb.run("sshd &")
    usb_for(1)
    client, sh = login()
    client.write(b"exit\r")
    check("and it starts by hand", client.ends()[0] == 0)
    usb_for(0.5)
    usb_ready()

    print("\n")
    for name, ok, detail in results:
        print("pass" if ok else "FAIL", name, "" if ok else detail)
    bad = sum(not ok for _, ok, _ in results)
    print(f"{len(results) - bad} of {len(results)} passed; {took:.1f} s to log in, {speed:.0f} KB/s shown")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
