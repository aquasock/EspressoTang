#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Simulate the hand-over of the DDR3 to the AE350 that follows the memory
# test's first pass without a command (ctrl_glue's AUTO), on TinyVCMI's bench
# for ctrl_glue. Its command is taken out, so only AUTO can hand over. Then the
# same without AUTO, and with a memory that returns a wrong word: neither may
# hand over. Needs TinyVCMI beside this repository.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
vcmi=${TINYVCMI:-$root/../TinyVCMI}
out=$root/build/sim-hand
# shellcheck source=/dev/null
source "$vcmi/tools/openflow_env.sh"
rm -rf "$out"; mkdir -p "$out"
python3 - "$vcmi/fpga/ddr3_ctrl/tb_ctrl.v" "$out/tb.v" <<'P'
import sys
s = open(sys.argv[1]).read()
for old, new in (
    (".CPU(CPU), .HAND_LOG2(4))", ".CPU(CPU), .HAND_LOG2(4), .AUTO(`AUTO))"),
    ("            @(posedge sys_clk) ext_cmd <= 8'h50;\n            @(posedge sys_clk) ext_tog <= ~ext_tog;\n", ""),
    ("wait (dut.bist.passes == 16'd2);", "wait (dut.bist.passes == 16'd1);"),
    ("if (st_passes < 2)", "if (st_passes < 1)"),
    ("n_checked < 2 * 2 * (1 << NL)", "n_checked < 2 * (1 << NL)"),
):
    assert s.count(old) == 1, old
    s = s.replace(old, new)
open(sys.argv[2], "w").write(s)
P
run() {     # name, defines...
    local name=$1; shift
    verilator --binary --timing -Wno-fatal -Wno-UNOPTFLAT -Wno-WIDTH -Wno-TIMESCALEMOD \
        --top-module tb_ctrl -Mdir "$out/$name" -j 4 +define+TB_CPU "$@" "$out/tb.v" \
        "$root"/fpga/core/rtl/{ctrl_glue,dfi_phy,ddr3_derot,ddr3_bist,ddr3_ctl,ddr3_arb,video_ddr3,ahb_ddr3}.v \
        >"$out/$name.build.log" 2>&1 || { grep -m 20 '%Error' "$out/$name.build.log"; return 1; }
    "$out/$name/Vtb_ctrl" >"$out/$name.log" 2>&1 || true
}
run auto +define+AUTO=1 & run video +define+AUTO=1 +define+TB_VIDEO & run off +define+AUTO=0 &
run faults +define+AUTO=1 +define+MODEL_FAULTS &
wait
bad=0
for name in auto video; do
    grep -q '^PASS' "$out/$name.log" && echo "ok   $name: $(grep -m1 'CPU port' "$out/$name.log")" ||
        { bad=1; echo "BAD  $name"; tail -n 5 "$out/$name.log"; }
done
for name in off faults; do
    grep -q 'timeout' "$out/$name.log" && grep -q 'x: own 0 rst 1 run 0' "$out/$name.log" &&
        ! grep -q '^PASS  ddr3' "$out/$name.log" && echo "ok   $name: no hand-over" ||
        { bad=1; echo "BAD  $name"; tail -n 5 "$out/$name.log"; }
done
[[ $bad == 0 ]] && echo "RESULT: PASS" || { echo "RESULT: FAIL"; exit 1; }
