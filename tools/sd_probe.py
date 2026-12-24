#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Read the SD card through the FPGA, with fpga/sd_probe loaded.

    tools/sd_probe.py [--divider N] [--blocks N]

Starts the card, prints what it is, walks its FAT32 volume and checks
/test/pattern.bin, whose sectors say what they are.  The core cannot write; this
only reads.
"""
import argparse
import hashlib
import random
import struct
import sys
import time

import one_wire


class CardError(Exception):
    pass


def crc7(data):
    crc = 0
    for byte in data:
        for bit in range(7, -1, -1):
            crc = (crc << 1 ^ (0x09 if (crc >> 6 ^ byte >> bit) & 1 else 0)) & 0x7F
    return crc


class Card:
    def __init__(self, ser):
        self.ser, self.divider, self.wide, self.rca = ser, 62, False, 0

    def read(self, count):
        data = self.ser.read(count)
        if len(data) != count:
            raise CardError(f"the core sent {len(data)} of {count} bytes")
        return data

    def ident(self):
        self.ser.write(b"I")
        name = self.read(5)
        if name[:4] != b"SDP1":
            raise CardError(f"not the probe core: {name!r}")
        return name[4]

    def command(self, index, arg=0, response=48, block=0, lead=False):
        """Send one command; return its response's bytes and its block."""
        flags = ({0: 0, 48: 1, 136: 2}[response] | (4 if block else 0)
                 | (8 if self.wide else 0) | (16 if lead else 0))
        self.ser.write(struct.pack(">BBIBBB", 0x43, index, arg, flags, self.divider, max(block // 8, 1)))
        head = self.read(19)
        if head[0] != 0x52:
            raise CardError(f"out of step: {head!r}")
        status = head[1]
        data = self.read(block) if block and not status & 0x0B else b""
        if status:
            names = ["no response", "no data", "data CRC wrong", "refused by the core"]
            raise CardError(f"CMD{index}: " + ", ".join(n for i, n in enumerate(names) if status >> i & 1))
        reply = head[2:] if response == 136 else head[13:]
        # R3 carries no CRC; R2's covers what follows its first byte.
        if response and index != 41:
            covered = reply[1:-1] if response == 136 else reply[:-1]
            if reply[-1] != crc7(covered) << 1 | 1:
                raise CardError(f"CMD{index}: response CRC wrong: {reply.hex()}")
        return (reply, data) if block else reply

    def app(self, index, arg=0, **kwargs):
        self.command(55, self.rca << 16)
        return self.command(index, arg, **kwargs)

    def start(self):
        self.command(0, response=0, lead=True)
        reply = self.command(8, 0x1AA)
        if reply[3:5] != b"\x01\xaa":
            raise CardError(f"CMD8 echoed {reply.hex()}")
        for attempt in range(200):
            ocr = struct.unpack(">I", self.app(41, 0x40FF8000)[1:5])[0]
            if ocr >> 31:
                break
            time.sleep(0.01)
        else:
            raise CardError("the card stayed busy")
        self.block_addressed = bool(ocr >> 30 & 1)
        print(f"started after {attempt + 1} tries, OCR {ocr:08x}, "
              f"{'block' if self.block_addressed else 'byte'} addressed")
        cid = self.command(2, response=136)[1:]
        self.rca = struct.unpack(">H", self.command(3)[1:3])[0]
        csd = int.from_bytes(self.command(9, self.rca << 16, response=136)[1:], "big")
        if csd >> 126 != 1:
            raise CardError("not a version 2 CSD; this probe wants an SDHC or SDXC card")
        self.sectors = ((csd >> 48 & 0x3FFFFF) + 1) * 1024
        print(f"CID: maker {cid[0]:02x}, {cid[1:3]!r}, product {cid[3:8]!r}, "
              f"revision {cid[8] >> 4}.{cid[8] & 15}, made {(cid[14] & 15)}/{2000 + (cid[13] & 15) * 16 + (cid[14] >> 4)}")
        print(f"{self.sectors} sectors, {self.sectors * 512 / 1e9:.1f} GB")
        self.command(7, self.rca << 16)
        scr = self.app(51, block=8)[1]
        print(f"SCR {scr.hex()}: 4-bit bus {'yes' if scr[1] & 4 else 'no'}")

    def set_wide(self):
        self.app(6, 2)
        self.wide = True

    def sector(self, number):
        return self.command(17, number if self.block_addressed else number * 512, block=512)[1]


class Fat32:
    """Just enough to find a file by its short name."""

    def __init__(self, card):
        self.card = card
        mbr = card.sector(0)
        if mbr[510:] != b"\x55\xaa":
            raise CardError(f"no MBR signature: {mbr[510:].hex()}")
        kind, self.start, count = mbr[450], *struct.unpack_from("<II", mbr, 454)
        boot = card.sector(self.start)
        self.per_cluster, reserved, fats = struct.unpack_from("<BHB", boot, 13)
        fat_size, = struct.unpack_from("<I", boot, 36)
        self.root, = struct.unpack_from("<I", boot, 44)
        self.fat = self.start + reserved
        self.data = self.fat + fats * fat_size
        self.fat_cache = {}
        print(f"partition type {kind:02x} at {self.start}, {count} sectors; {boot[82:90]!r}, "
              f"label {boot[71:82]!r}, {self.per_cluster} sectors a cluster")

    def chain(self, cluster):
        """The sectors of a file, in order."""
        while 2 <= cluster < 0x0FFFFFF8:
            first = self.data + (cluster - 2) * self.per_cluster
            yield from range(first, first + self.per_cluster)
            at = self.fat + cluster // 128
            if at not in self.fat_cache:
                self.fat_cache[at] = self.card.sector(at)
            cluster = struct.unpack_from("<I", self.fat_cache[at], cluster % 128 * 4)[0] & 0x0FFFFFFF

    def entries(self, cluster):
        for sector in self.chain(cluster):
            data = self.card.sector(sector)
            for at in range(0, 512, 32):
                e = data[at:at + 32]
                if e[0] == 0:
                    return
                if e[0] == 0xE5 or e[11] & 0x08:
                    continue
                high, = struct.unpack_from("<H", e, 20)
                low, size = struct.unpack_from("<HI", e, 26)
                yield e[:11], bool(e[11] & 0x10), high << 16 | low, size

    def find(self, *path):
        cluster = self.root
        for name in path:
            for found, _, first, size in self.entries(cluster):
                if found == name:
                    cluster = first
                    break
            else:
                raise CardError(f"{name!r} is not on the card")
        return cluster, size


def pattern_sector(i):
    head = b"ESPTANG sector %08d\n" % i
    out, digest = head, hashlib.sha512(head).digest()
    while len(out) < 512:
        out += digest
        digest = hashlib.sha512(digest).digest()
    return out[:512]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--divider", type=int, default=0, help="SD clock = 25 MHz / (N + 1)")
    parser.add_argument("--blocks", type=int, default=4000, help="pattern sectors to check")
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args()
    with one_wire.open_port(baud=2_000_000, timeout=1.0) as ser:
        card = Card(ser)
        try:
            pins = card.ident()
            print(f"idle pins: detect {pins >> 5 & 1}, cmd {pins >> 4 & 1}, dat {pins & 15:04b}")
            card.start()
            card.divider = args.divider
            one_bit = card.sector(0)
            card.set_wide()
            if card.sector(0) != one_bit:
                raise CardError("sector 0 differs between 1-bit and 4-bit reads")
            print(f"4-bit bus, SD clock {25 / (args.divider + 1):.2f} MHz")
            fs = Fat32(card)
            for name, is_dir, _, size in fs.entries(fs.root):
                print("  /", name.decode("ascii", "replace"), "directory" if is_dir else size)
            cluster, size = fs.find(b"TEST       ", b"HELLO   TXT")
            print(f"/test/hello.txt: {card.sector(next(fs.chain(cluster)))[:size]!r}")
            cluster, size = fs.find(b"TEST       ", b"PATTERN BIN")
            sectors = list(fs.chain(cluster))[:size // 512]
            chosen = random.Random(args.seed).sample(range(len(sectors)), min(args.blocks, len(sectors)))
            start, wrong = time.monotonic(), 0
            for i in chosen:
                wrong += card.sector(sectors[i]) != pattern_sector(i)
            took = time.monotonic() - start
            print(f"/test/pattern.bin: {len(chosen)} of {len(sectors)} sectors in random order, "
                  f"{wrong} wrong, no CRC errors, {took:.1f} s")
            for index in (24, 25, 32, 33, 38, 42):
                try:
                    card.command(index)
                    raise SystemExit(f"FAIL: the core sent CMD{index}")
                except CardError as error:
                    if "refused" not in str(error):
                        raise
            print("write, erase and lock commands refused")
            print("FAIL" if wrong else "PASS")
            return wrong != 0
        except (CardError, OSError) as error:
            print("FAIL:", error)
            return 1


if __name__ == "__main__":
    sys.exit(main())
