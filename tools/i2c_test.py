#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the I2C bus on the board: the clock, and the Wii adapter beside it.

    tools/i2c_test.py [seconds]

Uses the kernel that is running, with both plugged in and a controller in the
adapter. Sets the board's clock from this PC's, which must be right. The clock is
then read without a pause, for 30 seconds or as told, while the kernel asks the
controller a hundred times a second; and the controller is asked beside programs
that never pause. The last lines are the verdicts.
"""
import re
import sys
import time

import one_wire

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))


def counts(text):
    return {k: int(v) for k, v in re.findall(r"^([a-z ]+): (\d+)", text, re.M)}


def main():
    seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 30
    ser = one_wire.open_port(timeout=0.05)
    sh = one_wire.Shell(ser)
    ser.write(b"\x15\r")
    sh.wait(one_wire.PROMPT, 5)

    def said(command, wait=10):
        return sh.run(command, wait)[1]

    before = said("i2c")
    check("the bus is ready", "bus: ready" in before, before)
    kind = re.search(r"^(nunchuck|classic) ((?:[0-9a-f]{2} ?)+)", before, re.M)
    check("the controller is known", kind, before)

    def ahead():
        """The board's clock, less the PC's."""
        text = said("cat /dev/rtc")
        found = re.search(r"^\d+", text, re.M)
        return int(found[0]) - time.time() if found else None

    for text in ("2026-02-29 00:00:00", "2026-13-01 00:00", "1999-12-31 23:59:59", "2026-01-01", "now"):
        check(f"refuses {text!r}", "usage" in said(f'date -s "{text}"'))
    said('date -s "2099-12-31 23:59:58"')
    time.sleep(3)
    text = said("cat /dev/rtc")
    found = re.search(r"^\d+", text, re.M)
    check("goes over into the next century", found and 4102444800 <= int(found[0]) < 4102444810, text)
    now = said(f"date -s @{round(time.time())}")
    check("sets the clock", "date:" not in now and "usage" not in now, now)
    off = ahead()
    check("the clock agrees with the PC", off is not None and abs(off) < 2, f"{off} s")
    want = time.gmtime()
    text = said("date")
    check("so does the system", time.strftime("%b %d %H:", want) in text and text.strip().endswith(str(want.tm_year)), text)

    start = counts(said("i2c"))
    began = time.monotonic()
    text = said(f"i2c test {seconds}", seconds + 20)
    took = time.monotonic() - began
    end = counts(text)
    reads = re.search(r"clock: (\d+) reads, (\d+) failed, (\d+) wrong", text)
    check("the clock read without a pause", reads and int(reads[1]) > 10 * seconds and reads[2] == reads[3] == "0", text)
    grew = {k: end.get(k, -1) - start.get(k, 0) for k in start}
    check("the controller reported meanwhile", grew.get("reports", 0) > 90 * seconds, f"{grew.get('reports')} in {took:.0f} s")
    pads = re.findall(r"^(off|[0-9a-f]{4}(?: \d+){5})\r?$", said("cat /dev/gamepad"), re.M)
    check("the wired gamepad has the third line", len(pads) == 3 and (pads[2] != "off") == (kind and kind[1] == "classic"), str(pads))
    said("misbehave spin &")
    said("misbehave spin &")
    ticks = [(counts(said("i2c")), time.monotonic()), time.sleep(5), (counts(said("i2c")), time.monotonic())]
    spinning = re.findall(r"^ *(\d+) .*misbehave", said("ps"), re.M)
    said("kill " + " ".join(spinning))
    check("they are gone", len(spinning) == 2 and "misbehave" not in said("ps"), str(spinning))
    rate = (ticks[2][0]["reports"] - ticks[0][0]["reports"]) / (ticks[2][1] - ticks[0][1])
    check("and beside two busy programs", rate > 90, f"{rate:.0f} a second")
    for name in ("not acknowledged", "clock held", "data held", "failed", "found"):
        check(f"nothing new under {name!r}", grew.get(name) == 0, str(grew))
    print()
    for name, ok, detail in results:
        print(f"{'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail!r}"))
    print(f"beside two busy programs: {rate:.0f} reports a second")
    print(f"clock: {reads[1] if reads else 0} reads; controller: {grew.get('reports')} reports; {grew.get('transfers')} transfers")
    good = all(ok for _, ok, _ in results)
    print("PASS" if good else "FAIL")
    return not good


if __name__ == "__main__":
    sys.exit(main())
