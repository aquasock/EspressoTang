#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test that programs on the board can take TCP connections.

    tools/listen_test.py

Uses the kernel that is running, joined to a network this PC is on too, and the
board's `echod`. The last lines are the verdicts. About a minute.
"""
import os
import re
import socket
import struct
import sys
import threading
import time

import one_wire

PORT = 7007
WAITING = 4                     # echod's
results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def main():
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)
    address = re.search(r"address: ([\d.]+)", sh.run("cat /dev/net")[1])
    if not address:
        print("\nThe board has no address: this needs Wi-Fi mode; see `wifi`.")
        return 1
    where = (address[1], PORT)

    def connect(seconds=5):
        return socket.create_connection(where, seconds)

    def refused():
        try:
            connect().close()
            return False
        except ConnectionRefusedError:
            return True

    def echoed(peer, data):
        """Send and take at once, as neither side holds much."""
        def send():
            try:
                peer.sendall(data)
            except OSError:
                pass        # shows as too little that comes back
        sender = threading.Thread(target=send)
        sender.start()
        got = b""
        try:
            while len(got) < len(data):
                part = peer.recv(65536)
                if not part:
                    break
                got += part
        except OSError:
            pass
        sender.join()
        return got == data

    def reset(peer):
        peer.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        peer.close()

    def serve(count=""):
        sh.start(f"echod {PORT} {count}")
        sh.wait(rb"listening on \d+\r?\n", 5)

    def stop():
        ser.write(b"\x03")
        sh.finish(5)

    def used():
        return int(re.search(r"MemUsed: +(\d+)", sh.run("cat /proc/meminfo")[1])[1])

    check("refused while nothing listens", refused())
    serve(1)
    with connect(20) as peer:
        began = time.monotonic()
        data = os.urandom(1_000_000)
        ok = echoed(peer, data)
        took = time.monotonic() - began
    status, text = sh.finish(10)
    check("a million bytes there and back", ok and status == 0 and "1 connections, 1000000 bytes" in text, text)
    check("refused once it has ended", refused())
    time.sleep(6)
    before = used()

    # One after another, half of them broken off.
    began, good = time.monotonic(), 0
    serve(200)
    for i in range(200):
        peer = connect()
        good += echoed(peer, b"%d" % i * 20)
        (reset if i % 2 else socket.socket.close)(peer)
    status, text = sh.finish(10)
    check("200 connections", good == 200 and status == 0, f"{good}, {text[-100:]}")
    each = (time.monotonic() - began) / 200

    # While one is served, others wait, and too many are refused.
    serve()
    first = connect()
    check("the first is served", echoed(first, b"first"))
    waiting = [connect() for _ in range(WAITING)]
    check("one too many is refused", refused())
    # Those that wait give up; their places are free again.
    for peer in waiting:
        reset(peer)
    time.sleep(1)
    waiting = []
    try:
        waiting = [connect() for _ in range(WAITING)]
    except OSError:
        pass
    check("the places of four that gave up", len(waiting) == WAITING, str(len(waiting)))
    first.close()
    good = 0
    for i, peer in enumerate(waiting):
        good += echoed(peer, b"waited %d" % i)
        peer.close()
    check("those that waited are served", good == WAITING, str(good))

    # The port is one program's, and free again as soon as that ends.
    stop()
    check("refused after Ctrl-C", refused())
    sh.run(f"echod {PORT} &")
    time.sleep(0.5)
    text = sh.run(f"echod {PORT} 1", 5)[1]
    check("not two on one port", "already" in text, text)
    pid = re.search(r"^ *(\d+) .*\bechod\b", sh.run("ps")[1], re.M)
    sh.run(f"kill {pid[1]}")
    time.sleep(0.5)
    serve(1)
    with connect() as peer:
        check("and then again", echoed(peer, b"again"))
    sh.finish(5)

    # Ended while it serves one: that one hears of it.
    serve()
    with connect() as peer:
        echoed(peer, b"x")
        stop()
        try:
            check("the program's end closes its connection", peer.recv(1) == b"")
        except ConnectionResetError:
            check("the program's end closes its connection", True)
    time.sleep(6)
    after = used()
    check(f"no memory lost, {before} to {after} kB", abs(after - before) <= 16)

    print("\n")
    for name, ok, detail in results:
        print("pass" if ok else "FAIL", name, "" if ok else detail)
    bad = sum(not ok for _, ok, _ in results)
    print(f"{len(results) - bad} of {len(results)} passed; "
          f"{2000 / took:.0f} KB/s there and back, {each * 1000:.0f} ms a connection")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
