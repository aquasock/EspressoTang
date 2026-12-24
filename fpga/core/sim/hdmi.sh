#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Simulate the HDMI transmitter with sound (tb_hdmi.sv): it must hand the
# serialiser exactly what TinyVCMI's, which it came from, does for two frames,
# and three broken copies must fail. Needs TinyVCMI beside this repository.
set -uo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
vcmi=${TINYVCMI:-$root/../TinyVCMI}
out=$root/build/sim-hdmi; new=$root/fpga/core/rtl/hdmi
# shellcheck source=/dev/null
source "$vcmi/tools/openflow_env.sh"
rm -rf "$out"; mkdir -p "$out"
broken() { mkdir "$out/src-$1"; cp "$new"/*.sv "$out/src-$1"; sed -i "$3" "$out/src-$1/$2"
           ! cmp -s "$new/$2" "$out/src-$1/$2" || { echo "BAD  $1: nothing was broken"; exit 1; }; }
broken half packet_picker.sv 's/audio_sample_word_buffer\[!sample_buffer_current\];/audio_sample_word_buffer[sample_buffer_current];/'
broken moves packet_picker.sv "s/^ *sample_buffer_ready <= 1'b0;\$/&\n if (packet_enable) audio_sample_word_buffer[!sample_buffer_current][0][0] <= ~audio_sample_word_buffer[!sample_buffer_current][0][0];/"
broken line hdmi.sv "s/cx <= cx_n == frame_width-1'b1/cx <= cx_n == frame_width-2'd2/"
run() {     # name, sources, defines...
    local name=$1 src=$2; shift 2
    verilator --binary --timing -Wno-fatal -Wno-lint -Wno-style -Wno-MULTIDRIVEN --top-module tb_hdmi \
        -Mdir "$out/$name" -j 2 "$@" "$root/fpga/core/sim/tb_hdmi.sv" "$src"/*.sv >"$out/$name.build.log" 2>&1 ||
        { echo "$name did not build"; return; }
    "$out/$name/Vtb_hdmi" >"$out/$name.log" 2>&1
}
run old "$vcmi/fpga/ae350_ddr3/hdmi" +define+OLD & run new "$new" &
for m in half moves line; do run "$m" "$out/src-$m" & done
wait
bad=0
for n in old new half moves line; do
    want=FAIL; [[ $n == old || $n == new ]] && want=PASS
    grep -q "^RESULT: $want" "$out/$n.log" && echo "ok   $n $want: $(grep hash "$out/$n.log")" || { echo "BAD  $n"; bad=1; }
done
[[ $(grep -o 'hash [0-9a-f]*' "$out/old.log") == $(grep -o 'hash [0-9a-f]*' "$out/new.log") ]] || { echo "BAD  the outputs differ"; bad=1; }
grep -q 'moved 1' "$out/moves.log" || { echo "BAD  a sample that moved was not noticed"; bad=1; }
[[ $bad == 0 ]] && echo "RESULT: PASS" || { echo "RESULT: FAIL"; exit 1; }
