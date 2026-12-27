#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the launcher's music on the board, by what comes out of its HDMI.

    tools/music_test.py [--kernel ELF] [--capture hw:CARD,0]

As tools/sound_test.py, whose recorder it uses and needs. The tracks are two tones
that it makes; what is in /sd/music and the launcher's settings are put aside
meanwhile and back at the end. Nobody should use the board. About a minute.
"""
import argparse
import hashlib
import re
import sys
import time

import numpy as np

import one_wire
from launcher_test import BACK, CONFIG, DOWN, ENTER, GAME, LEFT, RIGHT, SETTINGS, UP
from sound_test import RATE, Recording, check, find_capture, hold_picture, results, sound, tone

MUSIC = "/sd/music"
THIS_START = "/tmp/music"
# Of the tones, 50 ms long, so that it is heard whether their ends join.
TONES = {"a tone.wav": 440, "B tone.wav": 700}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel")
    parser.add_argument("--capture")
    args = parser.parse_args()
    if args.kernel and one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    device = args.capture or find_capture()
    if not device:
        sys.exit("no HDMI capture device with sound")
    hold_picture(device)
    ser = one_wire.open_port(timeout=0.02)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def keys(*typed, wait=0.4):
        for key in typed:
            ser.write(key)
            end = time.monotonic() + wait
            while time.monotonic() < end:
                sh.read()

    def must(command):
        status, text = sh.run(command, 20)
        if status:
            raise OSError(f"{command}: {status} {text}")
        return text

    def start(command="launcher"):
        sh.start(command)
        keys(b"", wait=2.5)

    def stop():
        ser.write(b"\x03")
        return sh.finish(5)[0]

    def heard(seconds=0.6):
        """The tone, 0 for silence, its peak and how clean it is."""
        recording = Recording(device)
        keys(b"", wait=seconds)
        samples = recording.stop()[-int(RATE * seconds):, 0]
        if np.abs(samples).max() < 4:
            return 0, 0, 0
        hz, peak, clean = tone(samples)
        return round(hz), peak, clean

    def players():
        return len(re.findall(r"/bin/play", sh.run("ps")[1]))

    for there in (CONFIG, MUSIC):
        if sh.run(f"test -e {there}.kept")[0] == 0:
            sys.exit(f"{there}.kept is there from a test that was cut off: put it back first")
    kept = [there for there in (CONFIG, MUSIC) if sh.run(f"test -e {there}")[0] == 0]
    try:
        for there in kept:
            must(f"mv {there} {there}.kept")
        must(f"mkdir -p {MUSIC}; rm -f {THIS_START}")
        for name, hz in TONES.items():
            t = np.arange(400) / 8000
            samples = np.rint(16384 * np.sin(2 * np.pi * hz * t)).astype("<i2").tobytes()
            words = [16, 0x10001, 8000, 16000, 0x100002]        # 16 bits, one channel, 8000 Hz
            wav = (b"RIFF" + (36 + len(samples)).to_bytes(4, "little") + b"WAVEfmt " +
                   b"".join(word.to_bytes(4, "little") for word in words) +
                   b"data" + len(samples).to_bytes(4, "little") + samples)
            for at in range(0, len(wav), 40):
                text = "".join(f"\\x{byte:02x}" for byte in wav[at:at + 40])
                must(f"printf '{text}' {'>>' if at else '>'} '{MUSIC}/{name}'")
            whole = hashlib.sha256(wav).hexdigest()
            if whole not in must(f"sha256sum '{MUSIC}/{name}'"):
                raise OSError(f"{name} is not on the card as it was made")
        must(f"echo 'Test tones by nobody' > {MUSIC}/credits.txt; echo no > {MUSIC}/._a.wav")

        start()
        hz, peak, clean = heard(1.5)
        check("the first track by name, without being asked", hz == 440, f"{hz} Hz")
        check("over and over without a gap", clean > 50, f"{clean:.1f} dB")
        check("at full volume, as nothing is set", abs(peak / 16384 - 1) < 0.05, f"{peak:.0f}")
        keys(SETTINGS, DOWN, DOWN, ENTER, wait=0.6)             # Audio, at Volume
        keys(*[LEFT] * 10)
        half = heard()[1]
        check("the volume is heard at once: 50%", abs(half / 4096 - 1) < 0.05, f"{half:.0f}")
        keys(*[LEFT] * 10)
        check("Mute is silent", heard()[0] == 0)
        keys(*[RIGHT] * 20)
        check("and back to full", abs(heard()[1] / 16384 - 1) < 0.05)
        keys(DOWN, DOWN, RIGHT)                                 # past Speaker
        check("Music off", heard()[0] == 0)
        keys(RIGHT)
        check("and on: the same track", heard()[0] == 440)
        keys(DOWN, ENTER, wait=0.8)
        keys(ENTER, BACK, BACK, wait=0.6)                       # About the music
        check("Ctrl-C ends it", stop() not in (0, 1))
        check("and the music", heard()[0] == 0 and players() == 0)

        start()
        check("the same track in the same start of the board", heard()[0] == 440)
        stop()
        must(f"rm {THIS_START}")                                # as a start leaves it
        start("launcher back")
        check("and after a game", heard()[0] == 440)
        stop()
        must(f"rm {THIS_START}")
        start()
        check("the next one in the next start", heard()[0] == 700)
        stop()
        must(f"rm {THIS_START}")
        start()
        check("and after the last the first", heard()[0] == 440)

        # A game that cannot be played: silent for it, and then on.
        stop()
        must(f"mkdir -p /sd/media/nes; echo nothing > '{GAME}'")
        start()
        keys(ENTER)
        keys(ENTER, wait=0.8)
        ser.write(ENTER)
        sh.wait(rb"with one\r?\n", 5)
        check("silent for a game", heard()[0] == 0)
        keys(b"", wait=9)
        check("and it goes on after it", heard()[0] == 440)

        keys(SETTINGS, DOWN, DOWN, ENTER, DOWN, DOWN, RIGHT, BACK, BACK, wait=0.6)
        stop()
        start()
        check("off stays off", heard()[0] == 0)
        keys(SETTINGS, DOWN, DOWN, ENTER, DOWN, DOWN, RIGHT, BACK, BACK, wait=0.6)
        keys(SETTINGS, UP, wait=0.6)
        ser.write(ENTER)
        check("Quit", sh.finish(5)[0] == 0)
        check("ends the music", heard()[0] == 0 and players() == 0)

        sh.run("launcher > /dev/null &")                        # one that is killed outright
        time.sleep(2.5)
        text = sh.run("ps")[1]
        pid = re.search(r"^\s*(\d+).*launcher", text, re.M)
        there = "/bin/play" in text
        sh.run(f"kill -9 {pid[1]}" if pid else "true")
        time.sleep(1)
        check("a launcher that is killed takes its music along", there and players() == 0, text)
        must("play -v 1 -t 440 0.2")

        must(f"rm '{MUSIC}/a tone.wav' '{MUSIC}/B tone.wav'")
        start()
        check("without tracks it is silent, and starts", heard()[0] == 0)
        check("and ends", stop() not in (0, 1))
    finally:
        ser.write(b"\x03")                  # a launcher that a failure left open
        keys(b"", wait=1)
        sh.run(f"rm '{GAME}'; rm -f {THIS_START}; rm -r {CONFIG}; rm -r {MUSIC}")
        for there in kept:
            sh.run(f"mv {there}.kept {there}")
        sh.run("sync")

    print()
    for name, ok, detail in results:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f": {detail!r}"))
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
