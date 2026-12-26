#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The BL616's own firmware.

    tools/bl616.py status           what is running, over USB
    tools/bl616.py check [image]    is the image installed the one built here?
    tools/bl616.py update [image]   replace the running firmware, over USB
    tools/bl616.py reload           have the FPGA start the core in its flash
    tools/bl616.py install [image]  the first time, with BOOT held at power-up

`status`, `check`, `update` and `reload` need this project's firmware running: the board
on a wall supply at its power port, and the PC on its OTG port. After `update`
the board must lose all power once. A power cut in its last 15 s leaves
`install` as the only way back.
"""
import glob
import os
import struct
import subprocess
import sys
import time
import zlib

import serial
from serial.tools import list_ports

import one_wire

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IMAGE = os.path.join(ROOT, "bl616/build/build_out/espressotang_bl616.bin")
FLASHER = os.path.join(os.path.dirname(ROOT), "bouffalo_sdk/tools/bflb_tools/bouffalo_flash_cube/BLFlashCommand-ubuntu")
BOOT_ID = (0x349B, 0x6160)      # the chip's own bootloader
BAUD = 14400                    # bl616/src/usb.h, SERVICE_BAUD
APP, APP_MAX, HEADER = 0x40000, 0x1C0000, 0x1000
STATUS, CRC, BEGIN, DATA, COMMIT, RELOAD = range(0x40, 0x46)
RESULTS = ["good", "not understood", "wrong size", "not a BL616 image", "out of order",
           "a flash error", "the copy differs", "the firmware is not where it should be",
           "the FPGA does not answer, or a core is being loaded"]


def crc16(data):
    crc = 0xffff
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = (crc << 1 ^ 0x1021 if crc & 0x8000 else crc << 1) & 0xffff
    return crc


def encode(kind, data=b""):
    """A message, as bl616/src/frame.h has it."""
    body = bytes([kind]) + data
    body += struct.pack("<H", crc16(body))
    out = b""
    parts = body.split(b"\0")
    for i, part in enumerate(parts):
        while len(part) >= 254:
            out += b"\xff" + part[:254]
            part = part[254:]
            if not part and i == len(parts) - 1:
                return b"\0" + out + b"\0"
        out += bytes([len(part) + 1]) + part
    return b"\0" + out + b"\0"


def decode(wire):
    """The type and data between two zeros, or None."""
    out, at = b"", 0
    while at < len(wire):
        code = wire[at]
        out += wire[at + 1:at + code]
        at += code
        if code != 255 and at < len(wire):
            out += b"\0"
    if at != len(wire) or len(out) < 3 or crc16(out[:-2]) != struct.unpack("<H", out[-2:])[0]:
        return None
    return out[0], out[1:-2]


class Firmware:
    def __init__(self):
        ports = glob.glob(one_wire.BL616_GLOB)
        if len(ports) != 1:
            raise OSError("this project's firmware is not on USB; see tools/bl616.py")
        self.ser = serial.Serial(ports[0], BAUD, timeout=0.02, exclusive=True)
        time.sleep(0.05)
        self.ser.reset_input_buffer()

    def ask(self, kind, data=b"", seconds=3.0):
        self.ser.write(encode(kind, data))
        end, text = time.monotonic() + seconds, b""
        while time.monotonic() < end:
            text += self.ser.read(max(1, self.ser.in_waiting))
            *whole, text = text.split(b"\0")
            for wire in whole:
                got = decode(wire)
                if got and got[0] == kind | 0x80:
                    result, more = got[1][0], got[1][1:]
                    if result:
                        raise OSError(f"the BL616 refused: {RESULTS[result]}")
                    return more
        raise OSError("no answer from the BL616")


def read_image(path):
    data = open(path, "rb").read()
    good = (data[:4] == b"BFNP" and data[8:12] == b"FCFG" and data[0x64:0x68] == b"PCFG"
            and zlib.crc32(data[:252]) == struct.unpack_from("<I", data, 252)[0]
            and struct.unpack_from("<I", data, 0x84)[0] + HEADER == len(data) <= APP_MAX)
    if not good:
        sys.exit(f"{path}: not a whole BL616 image that fits")
    print(f"{path}: {len(data)} bytes, CRC-32 {zlib.crc32(data):08x}")
    return data


def installed(firmware, data):
    return struct.unpack("<I", firmware.ask(CRC, struct.pack("<I", len(data))))[0] == zlib.crc32(data)


def update(data):
    firmware = Firmware()
    print(firmware.ask(STATUS).decode(), end="")
    if installed(firmware, data):
        print("this image is installed already")
        return 0
    firmware.ask(BEGIN, struct.pack("<II", len(data), zlib.crc32(data)))
    for at in range(0, len(data), 1024):
        firmware.ask(DATA, struct.pack("<I", at) + data[at:at + 1024])
        print(f"\rsent {min(at + 1024, len(data)) * 100 // len(data)}%", end="", flush=True)
    firmware.ask(COMMIT, seconds=10)
    print("\nchecked, and being put in place. KEEP THE POWER ON.")
    for left in range(len(data) // 4096 // 8 + 5, 0, -1):
        print(f"\r{left:3} s ", end="", flush=True)
        time.sleep(1)
    print("\rnow take all power away and give it back, then run `tools/bl616.py check`")
    return 0


def install(path, data):
    ports = [p.device for p in list_ports.comports() if (p.vid, p.pid) == BOOT_ID]
    if len(ports) != 1:
        sys.exit("no BL616 in its boot mode: hold BOOT while giving the board power")
    # It connects once for each start in boot mode, and checks what it wrote.
    out = subprocess.run(
        [FLASHER, "--interface=uart", "--baudrate=2000000", f"--port={ports[0]}",
         "--chipname=bl616", "--flash", "--write", f"--start={APP:#x}", f"--len={len(data):#x}",
         f"--file={path}"], cwd=os.path.dirname(FLASHER), text=True, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, timeout=180)
    print(out.stdout[-2500:])
    good = out.returncode == 0 and "All programming completed successfully" in out.stdout
    print("written and checked" if good else f"FAIL: not written (exit {out.returncode})")
    return not good


def main():
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in ("status", "check", "update", "install", "reload"):
        sys.exit(__doc__)
    what, path = sys.argv[1], os.path.abspath(sys.argv[2] if len(sys.argv) == 3 else IMAGE)
    try:
        if what == "status":
            print(Firmware().ask(STATUS).decode(), end="")
            return 0
        if what == "reload":
            Firmware().ask(RELOAD)
            print("the FPGA starts the core in its flash")
            return 0
        data = read_image(path)
        if what == "install":
            return install(path, data)
        if what == "update":
            return update(data)
        same = installed(Firmware(), data)
        print("installed" if same else "NOT what is installed")
        return not same
    except OSError as error:
        print(f"FAIL: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
