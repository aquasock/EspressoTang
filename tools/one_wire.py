#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The board's one-wire serial port at rates Linux's ftdi_sio refuses.

    tools/one_wire.py listen [seconds]
    tools/one_wire.py run <elf> [load_ae350.py options]
    tools/one_wire.py boot <elf> [--run COMMAND]... [--seconds N]
    tools/one_wire.py start [--hold]
    tools/one_wire.py console

With this project's firmware in the BL616 running, the port is that firmware's
and all this but a core's loading works the same.

In one-wire mode the BL616 poses as an FT2232C.  Linux caps that type at
3 Mbaud and silently gives 9600 for anything above, but the bridge itself
accepts an FT2232H's SET_BAUDRATE.  So the port is opened at 2 Mbaud and the
rate is then set with that request over libusb, which needs no claim on the
interface and leaves the tty in use.  `run` uses TinyVCMI's program loader
from the checkout beside this one (TINYVCMI overrides its path).

`boot` loads the kernel and stays as its console; Ctrl-] leaves, and Ctrl-\\ three
times sends the board back to its boot ROM. With --run
or --seconds it is not interactive: it gives the shell each COMMAND in turn,
with N seconds for each (default 30), and exits with the last one's status.

`start` shows how a core that was just loaded starts, until a kernel from the
SD card runs or the boot ROM waits for the PC; --hold makes it wait.

`console` joins a kernel that is already running, and loads nothing.
"""
import argparse
import ctypes
import glob
import os
import re
import select
import sys
import termios
import time
import tty

import serial

BAUD = 5_000_000                # TinyVCMI's AE350 UART, UART_DIV2 = 30
PORT_GLOB = "/dev/serial/by-id/usb-SIPEED_USB_Debugger_*-if01-port0"
# The same UART through this project's firmware in the BL616, a plain port.
BL616_GLOB = "/dev/serial/by-id/usb-EspressoTang_BL616_*-if00"
VID, PID, CHANNEL_B = 0x0403, 0x6010, 2
FRACTION = (0, 3, 2, 4, 1, 5, 6, 7)     # FTDI's code for each eighth
REAL_SERIAL = serial.Serial
# The address of a board to use over Wi-Fi instead: over_ssh.py.
BOARD = os.environ.get("BOARD")


def usb_only(why):
    """For a tool that cannot do without the cable."""
    if BOARD:
        sys.exit(f"this needs the USB cable, not BOARD: {why}")


def find_port():
    ports = glob.glob(PORT_GLOB) + glob.glob(BL616_GLOB)
    if len(ports) != 1:
        sys.exit(f"one_wire: found {len(ports)} of the board's ports; is its OTG "
                 "port on the PC?")
    return ports[0]


def set_rate(baud):
    """Set the UART channel's rate from the FT2232H's 12 MHz base; return it."""
    if glob.glob(BL616_GLOB):
        return BAUD             # its rate on the UART is fixed
    eighths = round(12_000_000 * 8 / baud)
    code = (eighths >> 3) | FRACTION[eighths & 7] << 14 | 0x20000
    usb = ctypes.CDLL("libusb-1.0.so.0")
    usb.libusb_open_device_with_vid_pid.restype = ctypes.c_void_p
    usb.libusb_open_device_with_vid_pid.argtypes = [
        ctypes.c_void_p, ctypes.c_uint16, ctypes.c_uint16]
    usb.libusb_control_transfer.argtypes = [
        ctypes.c_void_p, ctypes.c_uint8, ctypes.c_uint8, ctypes.c_uint16,
        ctypes.c_uint16, ctypes.c_void_p, ctypes.c_uint16, ctypes.c_uint]
    usb.libusb_close.argtypes = [ctypes.c_void_p]
    usb.libusb_exit.argtypes = [ctypes.c_void_p]
    if usb.libusb_init(None) != 0:
        raise OSError("libusb_init failed")
    try:
        dev = usb.libusb_open_device_with_vid_pid(None, VID, PID)
        if not dev:
            raise OSError("cannot open the bridge over libusb")
        rc = usb.libusb_control_transfer(
            dev, 0x40, 3, code & 0xFFFF, (code >> 16) << 8 | CHANNEL_B, None, 0, 1000)
        usb.libusb_close(dev)
        if rc != 0:
            raise OSError(f"the bridge refused SET_BAUDRATE ({rc})")
    finally:
        usb.libusb_exit(None)
    return 12_000_000 * 8 / eighths


def open_port(port=None, baud=BAUD, **kwargs):
    if BOARD:
        import over_ssh
        return over_ssh.Port(BOARD)
    # Exclusive: two readers would each get some of the bytes.
    ser = REAL_SERIAL(port or find_port(), 2_000_000, exclusive=True, **kwargs)
    time.sleep(0.05)
    set_rate(baud)
    time.sleep(0.05)
    ser.reset_input_buffer()
    return ser


class FastSerial(REAL_SERIAL):
    """A port the caller configures and opens itself, moved to BAUD once open."""

    def open(self):
        super().open()
        time.sleep(0.05)
        set_rate(BAUD)
        time.sleep(0.05)
        self.reset_input_buffer()


def loader():
    """TinyVCMI's load_ae350 module."""
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    tools = os.path.join(os.environ.get("TINYVCMI", os.path.join(root, "TinyVCMI")), "tools")
    sys.path.insert(0, tools)
    import load_ae350
    return load_ae350


def console(ser):
    """Pass bytes both ways until Ctrl-]."""
    stdin = sys.stdin.fileno()
    saved = termios.tcgetattr(stdin)
    print("[console: Ctrl-] leaves]")
    try:
        tty.setraw(stdin)
        while True:
            ready = select.select([ser.fileno(), stdin], [], [])[0]
            if ser.fileno() in ready:
                os.write(sys.stdout.fileno(), ser.read(max(1, ser.in_waiting)))
            if stdin in ready:
                keys = os.read(stdin, 64)
                if b"\x1d" in keys:
                    return
                ser.write(keys)
    finally:
        termios.tcsetattr(stdin, termios.TCSADRAIN, saved)
        print()


CLAIM = b"\x1c\x1c\x1c"         # Ctrl-\ three times
PROMPT = re.compile(rb"[#$] (\x1b\[0m)?$")
# kernel/src/init.rs, by a setting of the launcher's, and userland/c/game.h after a game.
LAUNCHER = re.compile(rb"(init: the launcher first|(nes|gbc|snes|n64): the launcher again)")


class Shell:
    """The board's shell, driven a command at a time and echoed to stdout."""

    def __init__(self, ser):
        self.ser, self.pending, self.log = ser, b"", b""

    def wait(self, pattern, seconds):
        """Text up to the end of `pattern`'s match."""
        end = time.monotonic() + seconds
        while True:
            match = re.search(pattern, self.pending)
            if match:
                text, self.pending = self.pending[:match.end()], self.pending[match.end():]
                return text.decode("utf-8", "replace")
            if time.monotonic() > end:
                raise OSError(f"no {pattern!r} in {seconds} s after {self.pending[-300:]!r}")
            self.read()

    def read(self):
        data = self.ser.read(max(1, self.ser.in_waiting))
        self.pending += data
        before = len(LAUNCHER.findall(self.log))
        self.log += data
        if len(LAUNCHER.findall(self.log)) > before:
            time.sleep(0.5)             # until it has the console
            self.ser.write(b"\x03")
        sys.stdout.write(data.decode("utf-8", "replace"))
        sys.stdout.flush()

    def start(self, command):
        self.ser.write(command.encode() + b"; echo status=$?\r")

    def finish(self, seconds=30):
        """Wait for the command's end; return its status and output."""
        text = self.wait(rb"status=-?\d+\r?\n", seconds)
        # Not at the end of what is there: the kernel may have spoken since.
        self.wait(rb"[#$] \x1b\[0m", 5)
        body, status = text.rsplit("status=", 1)
        # What follows the echoed command line.
        return int(status), body.split("status=$?", 1)[-1]

    def run(self, command, seconds=30):
        self.start(command)
        return self.finish(seconds)


def start(hold):
    """Show what the board says from its core's start; see the top."""
    text, held = b"", False
    with open_port(timeout=0.05) as ser:
        end = time.monotonic() + 15
        while time.monotonic() < end:
            data = ser.read(max(1, ser.in_waiting))
            sys.stdout.write(data.decode("ascii", "replace"))
            sys.stdout.flush()
            text += data
            # Not before the ROM has the port: until then it is the DDR3's.
            if hold and not held and b"TinyVCMI AE350 C OK" in text:
                ser.write(CLAIM)
                held = True
            if b"TinyVCMI RUN " in text:
                return 0
            waiting = text.rsplit(b"card: ", 1)[-1] if b"card: " in text else text if held else b""
            if waiting.count(b"TinyVCMI LOAD") >= (4 if held else 1):
                print("the boot ROM waits for the PC")
                return 0
            if b"BAD " in text:
                return 1
    return 1


def boot(argv):
    parser = argparse.ArgumentParser(prog="one_wire.py boot")
    parser.add_argument("elf")
    parser.add_argument("--run", action="append", default=[], metavar="COMMAND")
    parser.add_argument("--seconds", type=float)
    args = parser.parse_args(argv)
    if BOARD:
        import over_ssh
        if args.run != ["true"]:
            usb_only("only the tests' restarts go over Wi-Fi")
        return over_ssh.boot(BOARD, args.elf)
    load = loader()
    ser = open_port(timeout=0.05)
    board = load.Board(ser)
    try:
        base, image, entry = load.read_image(args.elf)
        # The way out of a running kernel, and what stops the boot ROM from
        # starting the card's.
        ser.write(CLAIM)
        board.drain(1.0)
        board.wait_line(b"TinyVCMI LOAD", 5.0, echo=False)
        load.load(board, base, image, entry, 5)
        print(f"loaded {len(image)} bytes at {base:#x}")
        if not args.run and args.seconds is None:
            console(ser)
            return 0
        shell = Shell(ser)
        shell.wait(PROMPT, args.seconds or 30)
        status = 0
        for command in args.run:
            status = shell.run(command, args.seconds or 30)[0]
        return status
    except (OSError, load.LoadError) as error:
        print(f"FAIL: {error}")
        return 1
    finally:
        ser.close()


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("listen", "run", "boot", "start", "console"):
        sys.exit(__doc__)
    if sys.argv[1] != "boot":
        usb_only("ssh is the console over Wi-Fi")
    if sys.argv[1] == "listen":
        end = time.time() + float(sys.argv[2] if len(sys.argv) > 2 else 5)
        with open_port(timeout=0.1) as ser:
            while time.time() < end:
                sys.stdout.buffer.write(ser.read(4096))
                sys.stdout.flush()
        return 0
    if sys.argv[1] == "start":
        return start("--hold" in sys.argv[2:])
    if sys.argv[1] == "console":
        with open_port(timeout=0.05) as ser:
            ser.write(b"\r")            # for a fresh prompt
            console(ser)
        return 0
    if sys.argv[1] == "boot":
        return boot(sys.argv[2:])
    load_ae350 = loader()
    load_ae350.serial.Serial = FastSerial
    sys.argv = ["load_ae350.py", "--port", find_port(), "--baud", "2000000", *sys.argv[2:]]
    return load_ae350.main()


if __name__ == "__main__":
    sys.exit(main())
