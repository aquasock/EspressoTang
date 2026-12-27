#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test /dev/dsp and `play` on the board, by what comes out of its HDMI.

    tools/sound_test.py [--kernel ELF] [--capture hw:CARD,0]

Loads ELF first if given, else uses the kernel that is running. The sound is
recorded with arecord from an HDMI capture device with sound on this PC, found by
its name, "USB2 Video", unless told. Without one only what the board says is tested.
Its picture is held open meanwhile, with ffmpeg. Nobody should use the board
meanwhile. The last lines are the verdicts. Under a minute. Needs numpy.
"""
import argparse
import atexit
import pathlib
import re
import subprocess
import sys
import tempfile
import time

import numpy as np

import one_wire

RATE = 48000
results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def find_capture():
    said = subprocess.run(["arecord", "-l"], capture_output=True, text=True).stdout
    found = re.search(r"^card (\d+):.*USB2 Video", said, re.M)
    return found and f"hw:{found[1]},0"


def picture_of(device):
    """The /dev/video of the capture device whose sound is `device`, or None."""
    card = re.match(r"(?:plug)?hw:(?:CARD=)?(\w+)", device)
    if not card:
        return None
    name = f"card{card[1]}" if card[1].isdigit() else pathlib.Path("/proc/asound", card[1]).resolve().name
    usb = pathlib.Path("/sys/class/sound", name, "device").resolve().parent
    found = [node for node in usb.glob("*/video4linux/video*") if (node / "index").read_text().strip() == "0"]
    return f"/dev/{found[0].name}" if found else None


def hold_picture(device):
    """Keep the capture device's picture open until this program ends: plugged in
    again, one here gave no sound until its picture had been opened once (log 65)."""
    picture = picture_of(device)
    if not picture:
        return
    try:
        # Not for ever, should this program be killed.
        process = subprocess.Popen(["ffmpeg", "-nostdin", "-loglevel", "quiet", "-f", "v4l2", "-t", "600",
                                    "-i", picture, "-f", "null", "-"],
                                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except FileNotFoundError:
        print("no ffmpeg to hold the capture device's picture open", file=sys.stderr)
        return

    def end():
        process.kill()              # it does not always end when asked to
        process.wait()

    atexit.register(end)
    time.sleep(2)
    if process.poll() is not None:
        print(f"{picture} could not be held open: another program may have it", file=sys.stderr)


class Recording:
    """What HDMI plays while this is open, as floats, a column a channel."""

    def __init__(self, device):
        self.file = tempfile.TemporaryFile()        # a pipe would be full in no time
        self.process = subprocess.Popen(["arecord", "-q", "-D", device, "-f", "S16_LE", "-r", str(RATE), "-c", "2", "-t", "raw"],
                                        stdout=self.file, stderr=subprocess.PIPE)
        time.sleep(0.7)             # until it runs

    def stop(self):
        time.sleep(0.5)             # what is on its way
        self.process.terminate()
        wrong = self.process.communicate()[1]
        self.file.seek(0)
        raw = self.file.read()
        if not raw:
            sys.exit(f"arecord: {wrong.decode()}")
        return np.frombuffer(raw[:len(raw) // 4 * 4], "<i2").reshape(-1, 2).astype(float)


def sound(samples):
    """The part that is not silent: its start and end."""
    loud = np.flatnonzero(np.abs(samples).max(axis=1) > 100)
    return (loud[0], loud[-1] + 1) if len(loud) else (0, 0)


def tone(samples):
    """The strongest tone in Hz, its peak, and how far all else is below, in dB."""
    window = np.hanning(len(samples))
    power = np.abs(np.fft.rfft(samples * window)) ** 2
    top = int(power[5:].argmax()) + 5
    a, b, c = np.log(power[top - 1:top + 2] + 1e-9)
    hz = (top + (a - c) / 2 / (a - 2 * b + c)) * RATE / len(samples)
    near = power[max(0, top - 5):top + 6].sum()
    rest = power[5:].sum() - near
    peak = np.sqrt(near * 4 / (window ** 2).sum() / len(samples) * 1.0)
    return hz, peak, 10 * np.log10(near / max(rest, 1e-9))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel")
    parser.add_argument("--capture")
    args = parser.parse_args()
    if args.kernel and one_wire.boot([args.kernel, "--run", "true"]):
        return 1
    device = args.capture or find_capture()
    if device:
        hold_picture(device)
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def plays(name, command, hz, peak, seconds, meanwhile=None):
        recording = device and Recording(device)
        start = time.monotonic()
        sh.start(command)
        if meanwhile:
            meanwhile()
        status, text = sh.finish(seconds + 20)
        took = time.monotonic() - start
        text = re.sub(r"\r?\nsshd: .*", "", text).strip()     # it may start just then
        check(f"{name}: played, with no gap", status == 0 and not text, f"status {status}: {text}")
        check(f"{name}: in time", seconds - 0.1 < took < seconds + 1.5, f"{took:.2f} s")
        if not device:
            return
        samples = recording.stop()
        first, last = sound(samples)
        length = (last - first) / RATE
        check(f"{name}: {seconds} s of it", abs(length - seconds) < 0.05, f"{length:.3f} s")
        for side, which in enumerate(("left", "right")):
            got = samples[first + 2400:last - 2400, side]
            if len(got) < 4800:
                check(f"{name}, {which}", False, "nothing heard")
                continue
            found, level, clean = tone(got)
            print(f"\n{name}, {which}: {found:.2f} Hz, peak {level:.0f}, {clean:.1f} dB clean")
            check(f"{name}, {which}: {hz} Hz", abs(found / hz - 1) < 0.001, f"{found:.2f} Hz")
            check(f"{name}, {which}: as loud as it should be", abs(level / peak - 1) < 0.05, f"{level:.0f}, not {peak:.0f}")
            check(f"{name}, {which}: clean", clean > 50, f"{clean:.1f} dB")

    plays("a tone", "play -v 100 -t 440 3", 440, 16384, 3)
    plays("a quieter one", "play -v 50 -t 1000 2", 1000, 4096, 2)
    # The card, the screen and another program at once.
    sh.run("sha256sum /sd/kernel.bin /sd/kernel.bin /sd/kernel.bin /sd/kernel.bin > /dev/null &")
    sh.run("fbtest 4 > /dev/null &")
    plays("with the card and the screen busy", "play -v 100 -t 523.25 4", 523.25, 16384, 4)
    if device:
        recording = Recording(device)
        status, text = sh.run("play -v 0 -t 440 1")
        samples = recording.stop()
        check("volume 0 is silent", status == 0 and np.abs(samples).max() < 4, f"{np.abs(samples).max()}")

    recording = device and Recording(device)
    sh.run("play -v 100 -t 440 30 &")
    time.sleep(0.5)
    status, text = sh.run("play -t 440 1")
    check("one program at a time", status == 1 and "busy" in text.lower(), text)
    pid = re.search(r"^\s*(\d+).*play", sh.run("ps")[1], re.M)
    sh.run(f"kill {pid[1]}" if pid else "true")
    time.sleep(1)
    if device:
        samples = recording.stop()
        first, last = sound(samples)
        check("one that is killed is silent", 0 < last - first and last < len(samples) - RATE // 2,
              f"{first} to {last} of {len(samples)}")
    check("and gives the sound free", sh.run("play -v 1 -t 440 0.2")[0] == 0)

    sh.start("play -v 1 -t 440 30")
    time.sleep(0.5)
    ser.write(b"\x03")
    start = time.monotonic()
    status, _ = sh.finish(5)
    check("Ctrl-C ends it", status != 0 and time.monotonic() - start < 1, f"status {status}")

    for command, wanted in (("play", 2), ("play -t 0", 2), ("play -v 101 -t 440", 2), ("play /none.wav", 1),
                            ("play /bin/play", 1), ("play -t 440 x", 2)):
        status, text = sh.run(command)
        check(f"{command} is refused", status == wanted and text.strip(), f"status {status}: {text}")

    print("\n")
    for name, ok, detail in results:
        print("PASS " if ok else "FAIL ", name, "" if ok else f"({detail})")
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed" + ("" if device else ", with nothing recorded: no capture device"))
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
