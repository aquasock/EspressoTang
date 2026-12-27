# SPDX-License-Identifier: GPL-3.0-or-later
"""The board over Wi-Fi, for the tools that use it over USB: BOARD=ADDRESS.

It is reached by ssh with the key in KEY, ~/.ssh/espressotang by default. The
board's host key is kept in build/known_hosts from the first time on.
"""
import hashlib
import os
import re
import select
import socket
import subprocess
import time

import kernel_file
import one_wire

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NEW = "/sd/kernel.new"
# In memory, so it is gone once the board has started again.
MARK = "/tmp/before_restart"
# As much of a file as must go within STALL seconds; a whole one may take any time.
PIECE = 64 << 10
STALL = 60
# Until the board is back, in seconds: it joins the network again first.
BACK = 90


IDLE, LAUNCHER, BUSY = "at its prompt", "in the launcher", "in a program"


def console_is(shown):
    """What has the console, by the end of what it showed."""
    prompts = list(re.finditer(rb"[#$] \x1b\[0m", shown))
    after = shown[prompts[-1].end():] if prompts else shown
    if one_wire.LAUNCHER.search(after):
        return LAUNCHER
    # A command would be on the prompt's line; sshd starts a new one for what it says.
    lines = re.split(rb"\r?\n", after)
    if prompts and (len(lines) == 1 or not lines[0] and all(not l or l.startswith(b"sshd: ") for l in lines)):
        return IDLE
    return BUSY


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


class Port(Client):
    """A login that takes the place of the serial port."""

    def __init__(self, where, seconds=20):
        os.makedirs(f"{ROOT}/build", exist_ok=True)
        self.where, self.end = where, time.monotonic() + seconds
        state, told = self.login(), False
        while state == LAUNCHER:
            # One that init started takes the login with it when it ends, so there is another.
            if not told:
                self.write(b"\x03")
                told = True
                time.sleep(1)
            self.close()
            state = self.login()
        if state == BUSY:
            self.close()
            raise OSError(f"the console at {where} is {BUSY}, which must end first; nothing was typed")
        self.reset_input_buffer()
        self.write(b"\x15\r")
        seen = b""
        while not one_wire.PROMPT.search(seen):
            seen += self.more()
        self.reset_input_buffer()

    def login(self):
        super().__init__(self.where, os.environ.get("KEY", os.path.expanduser("~/.ssh/espressotang")),
                         f"{ROOT}/build/known_hosts", "-o", "HostKeyAlias=espressotang", "-o", "ConnectTimeout=5",
                         "-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3", "-o", "LogLevel=ERROR")
        # What the console showed last comes first, in pieces. Nothing is typed before all of
        # it is there: Enter in the launcher starts a game.
        shown, quiet = b"", time.monotonic()
        while not shown or time.monotonic() - quiet < 1:
            data = self.more()
            if data:
                shown, quiet = shown + data, time.monotonic()
        return console_is(shown)

    def more(self):
        if self.process.poll() is not None or time.monotonic() > self.end:
            self.process.kill()
            said = self.process.stderr.read().decode().strip()
            raise OSError(f"no login at {self.where}: {said or 'no prompt'}")
        return self.read(1)

    def reset_input_buffer(self):
        quiet = time.monotonic()
        while time.monotonic() - quiet < 0.3:
            if self.read(1):
                quiet = time.monotonic()

    def close(self):
        """The shell on the board goes on."""
        self.process.kill()
        self.process.communicate()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def shell(port):
    sh = one_wire.Shell(port)
    port.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 10)
    return sh


def must(sh, command, seconds=30):
    status, text = sh.run(command, seconds)
    if status:
        raise OSError(f"{command}: status {status}")
    return text


def running(sh):
    return re.search(r"\b[0-9a-f]{64}\b", must(sh, "sha256sum /dev/kernel"))[0]


def send(sh, where, data, name):
    """Put a file on the board. It comes to this PC for it; its hash comes over ssh."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as route:
        route.connect((where, 9))
        here = route.getsockname()[0]
    board = socket.gethostbyname(where)
    with socket.create_server((here, 0)) as server:
        server.settimeout(10)
        sh.start(f"nc {here} {server.getsockname()[1]} > {name}")
        while True:
            peer, address = server.accept()
            if address[0] == board:
                break
            peer.close()
        with peer:
            peer.settimeout(STALL)
            for at in range(0, len(data), PIECE):
                peer.sendall(data[at:at + PIECE])
            peer.shutdown(socket.SHUT_WR)
            if sh.finish(STALL)[0]:
                raise OSError(f"{name} did not arrive")
    if hashlib.sha256(data).hexdigest() not in must(sh, f"sha256sum {name}", 30 + len(data) // 1_000_000):
        raise OSError(f"{name} did not arrive whole")


def restart(port, sh, file=""):
    """Start the board's kernel again, or try `file`. A new login, once it is back."""
    where = port.where
    must(sh, f"touch {MARK}")
    must(sh, f"restart {file}")
    # What the board still says, until it is gone.
    end = time.monotonic() + 3
    while time.monotonic() < end:
        sh.read()
    port.close()
    end, problem = time.monotonic() + BACK, None
    while time.monotonic() < end:
        try:
            port = Port(where)
            sh = shell(port)
            if must(sh, "ls /tmp").find(os.path.basename(MARK)) < 0:
                return port, sh
            problem = "it has not started again"
            port.close()
        except OSError as error:
            problem = error
        time.sleep(1)
    raise OSError(f"the board did not come back in {BACK} s: {problem}")


def boot(where, elf):
    """Start this kernel, for a tool that wants it fresh: the card's if it is the same."""
    data = kernel_file.kernel_file(elf)
    want = hashlib.sha256(data).hexdigest()
    port = Port(where)
    try:
        sh = shell(port)
        if want in sh.run("sha256sum /sd/kernel.bin")[1]:
            port, sh = restart(port, sh)
        else:
            send(sh, where, data, NEW)
            port, sh = restart(port, sh, NEW)
        return 0 if running(sh) == want else 1
    except OSError as error:
        print(f"FAIL: {error}")
        return 1
    finally:
        port.close()


def install(where, elf):
    """Send it, try it, and only then have the board start it from the card. What went wrong, or None."""
    data = kernel_file.kernel_file(elf)
    want = hashlib.sha256(data).hexdigest()
    port = None
    try:
        port = Port(where)
        sh = shell(port)
        must(sh, "grep /sd /proc/mounts")
        send(sh, where, data, NEW)
        port, sh = restart(port, sh, NEW)
        if running(sh) != want:
            sh.run(f"rm {NEW}")
            return "the new kernel did not last; the board is back on the card's kernel"
        if want not in must(sh, f"sha256sum {NEW}"):
            return f"{NEW} is not the kernel"
        # The same kernel again leaves the one before it as it is.
        status, text = sh.run("sha256sum /sd/kernel.bin")
        if status == 0 and want not in text:
            must(sh, "mv /sd/kernel.bin /sd/kernel.old")
        must(sh, f"mv {NEW} /sd/kernel.bin")
        must(sh, "sync")
        if want not in must(sh, "sha256sum /sd/kernel.bin"):
            return "/sd/kernel.bin is not the kernel"
    except OSError as error:
        return f"{error}\nThe card's own kernel starts at the next power-up, unless this was at the very end"
    finally:
        if port:
            port.close()
    return None
