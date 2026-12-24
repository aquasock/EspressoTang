#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Time the pixel clock's half-clock paths, which nextpnr's report leaves out.

    half_cycle_check.py STA_JSON

STA_JSON is the dump TinyVCMI's tools/ddr3_sta.py makes as nextpnr's
--post-route hook; its cell delays are used too.  Every path from a register on
one edge of pix_clk to a register, block RAM or serialiser on the other is
timed with the clock's own arrival at both ends, since pix_clk is on general
routing.  Exits nonzero if one has less than MARGIN ns to spare, or if there is
nothing to time.
"""
import collections
import importlib.util
import json
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
vcmi = os.environ.get("TINYVCMI", os.path.join(here, "../../../../TinyVCMI"))
spec = importlib.util.spec_from_file_location("ddr3_sta", os.path.join(vcmi, "tools/ddr3_sta.py"))
sta = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sta)

CLOCK = "pix_clk"
HALF = sta.PERIODS[CLOCK] / 2
MARGIN = 0.5            # also stands for the setup of RAMs and serialisers
RAMS = ("DP", "DPB", "SDP", "SDPB", "SP")
CLOCK_PORTS = re.compile(r"CLK[AB]?$|[PF]CLK$")


def main():
    kinds, clock_at, driver, sinks = {}, {}, {}, []
    for net in json.load(open(sys.argv[1]))["nets"]:
        if net["drv"]:
            kinds[net["drv"][0]] = net["drv"][2]
        for cell, port, kind, delay in net["users"]:
            kinds[cell] = kind
            if net["net"] == CLOCK:
                if CLOCK_PORTS.match(port):
                    if delay is None:
                        sys.exit(f"FAIL  no routed delay for {CLOCK} at {cell}.{port}")
                    last, first = clock_at.get(cell, (delay, delay))
                    clock_at[cell] = max(last, delay), min(first, delay)
            elif net["drv"]:
                driver[cell, port] = net["drv"][0], net["drv"][1], delay
                sinks.append((cell, port))
    edge = lambda cell: "neg" if kinds[cell].startswith("DFFN") else "pos"
    memo = {}

    def arrival(cell, port):
        """The latest arrival at an output pin from each edge of the clock."""
        if (cell, port) in memo:
            return memo[cell, port]
        memo[cell, port] = out = {}
        kind = kinds[cell]
        if kind.startswith("DFF") or kind in RAMS:
            if cell in clock_at:
                delay = sta.CLK_Q if kind.startswith("DFF") else sta.BSRAM_CLK_DO
                out[edge(cell)] = clock_at[cell][0] + delay, cell
            return out
        for pin, delay in sta.comb_arcs(kind, port).items():
            if (cell, pin) in driver:
                src, src_port, wire = driver[cell, pin]
                for e, (t, start) in arrival(src, src_port).items():
                    out[e] = max(out.get(e, (-99, "")), (t + (wire or 0) + delay, start))
        return out

    sys.setrecursionlimit(100000)
    worst, count = {}, collections.Counter()
    for cell, port in sinks:
        if cell not in clock_at:
            continue
        src, src_port, wire = driver[cell, port]
        for e, (t, start) in arrival(src, src_port).items():
            if e != edge(cell):
                way = f"{e} to {edge(cell)}"
                slack = HALF + clock_at[cell][1] - t - (wire or 0) - sta.SETUP
                count[way] += 1
                worst[way] = min(worst.get(way, (99, "")), (slack, f"{start} to {cell}.{port}"))
    for way, (slack, path) in sorted(worst.items()):
        print(f"{CLOCK} {way}: {count[way]} paths, least slack {slack:.2f} ns, {path}")
    if set(worst) != {"neg to pos", "pos to neg"}:
        sys.exit("FAIL  half-clock paths not found")
    least = min(worst.values())
    if least[0] < MARGIN:
        sys.exit(f"FAIL  half-clock path with {least[0]:.2f} ns to spare: {least[1]}")


if __name__ == "__main__":
    main()
