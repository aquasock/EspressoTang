#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Put the user's directories on the card aside for a test, and back after it.

    with aside.Aside(sh, ["/sd/retro-go/config"], ["rm -f /sd/test.nes"]):

They are back however the test ends. This process does it if it can; if it is
killed, a second one does, which waits for that in a session of its own and says
what it did in build/aside.log.
"""
import contextlib
import json
import pathlib
import subprocess
import sys
import time

import one_wire

LOG = pathlib.Path(__file__).resolve().parent.parent / "build/aside.log"


def prompt(sh):
    """The shell's prompt, whatever of a test's still has the console."""
    for last in (False, False, True):
        sh.ser.write(b"\x03")
        try:
            sh.wait(one_wire.PROMPT, 4)
            break
        except OSError:
            if last:
                raise
    time.sleep(0.2)                         # a launcher's end starts a new shell
    while sh.ser.in_waiting:
        sh.read()
    sh.pending = b""


def put_back(sh, paths, there, clean):
    prompt(sh)
    for command in clean:
        sh.run(command)
    for path, was in zip(paths, there):
        if sh.run(f"test -e {path}.kept")[0] == 0:
            sh.run(f"rm -r {path}")
            if sh.run(f"mv {path}.kept {path}")[0]:
                raise OSError(f"{path}.kept could not be put back")
        elif not was:                       # and else it was not put aside yet
            sh.run(f"test -e {path} && rm -r {path}")
    sh.run("sync")


class Aside:
    def __init__(self, sh, paths, clean=()):
        self.sh, self.paths, self.clean = sh, paths, list(clean)

    def __enter__(self):
        for path in self.paths:
            if self.sh.run(f"test -e {path}.kept")[0] == 0:
                sys.exit(f"{path}.kept is there from a test that was cut off: put it back first")
        self.there = [self.sh.run(f"test -e {path}")[0] == 0 for path in self.paths]
        LOG.parent.mkdir(exist_ok=True)
        with open(LOG, "w") as log:
            self.second = subprocess.Popen([sys.executable, __file__, json.dumps([self.paths, self.there, self.clean])],
                                           stdin=subprocess.PIPE, stdout=log, stderr=log, start_new_session=True)
        for path, was in zip(self.paths, self.there):
            if was and self.sh.run(f"mv {path} {path}.kept")[0]:
                raise OSError(f"{path} could not be put aside")
        return self

    def __exit__(self, *_):
        put_back(self.sh, self.paths, self.there, self.clean)
        self.second.communicate(b"done")


def main():
    paths, there, clean = json.loads(sys.argv[1])
    if sys.stdin.buffer.read() == b"done":
        return
    for _ in range(20):                     # until the port is free, or there again
        with contextlib.suppress(OSError):
            with one_wire.open_port(timeout=0.02) as ser:
                put_back(one_wire.Shell(ser), paths, there, clean)
            print("\nput back")
            return
        time.sleep(1)
    print("\nNOT put back")


if __name__ == "__main__":
    main()
