#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Build the EspressoTang core: the boot ROM, one synthesis, then one placement
# per seed, in parallel. From TinyVCMI 142f3db tools/ae350_ddr3_sweep.sh and
# tools/ddr3_pin_seed.sh.
#
#   build.sh OUT_DIR SEED...
#
# REUSE_FROM=<a seed's directory> starts from that build's placement, which
# takes minutes instead of most of an hour. REUSE_ARGS="--release-name REGEX" or
# "--release X0,Y0" keeps it but for one part, for a build that failed only
# there. A seed is good when its last line says PASS: every clock closed, no hold
# violation, the video's half-clock paths in time, the AE350's clock on its proven
# route, and the DDR3 pins' settings equal to Gowin's own. Needs TinyVCMI and
# Tang-Build beside this repository. Nothing here touches the board.
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
vcmi=${TINYVCMI:-$(cd "$here/../../../TinyVCMI" && pwd)}
export PYTHONDONTWRITEBYTECODE=1
# shellcheck source=/dev/null
source "$vcmi/tools/openflow_env.sh"
[[ $# -ge 2 ]] || { echo "usage: build.sh OUT_DIR SEED..." >&2; exit 2; }
out=$(mkdir -p "$1" && cd "$1" && pwd); shift
[[ -n ${REUSE_FROM:-} ]] && REUSE_FROM=$(cd "$REUSE_FROM" && pwd)/ctrl-routed.json
rtl=$here/rtl

make -s -C "$here/boot" BUILD="$out/boot" >"$out/boot.log" 2>&1 || { cat "$out/boot.log"; exit 1; }
cd "$out" && mkdir -p build/firmware/boot shim && cp boot/boot.hex build/firmware/boot/boot.hex
# The HDMI files need slang, which drops a primitive it was not told of.
awk '/^[[:space:]]*specify[[:space:]]*$/ { skip=1 } !skip { print }
     /^[[:space:]]*endspecify[[:space:]]*$/ { skip=0 }' \
    "$oss_suite/share/yosys/gowin/cells_sim.v" >shim/cells_sim_nospecify.v
cp "$oss_suite/share/yosys/gowin/cells_xtra_gw5a.v" shim/
export LC_ALL=C
names() { sed -nE "s/^[[:space:]]*$1([A-Za-z_][A-Za-z0-9_]*).*/\1/p" "${@:2}" | sort -u; }
black=$(comm -12 <(names 'module ' shim/cells_*.v) <(names '' "$rtl"/*.*v "$rtl"/hdmi/*.sv) |
        sed 's/^/--blackboxed-module /' | paste -sd' ')
yosys -Q -T -q -l synth.log -p "
    read_verilog -lib shim/cells_xtra_gw5a.v
    read_verilog -lib shim/cells_sim_nospecify.v
    read_slang --std 1800-2017 -U SYNTHESIS -D GW_IDE --allow-use-before-declare --allow-lib-module-redef $black -v shim/cells_sim_nospecify.v -v shim/cells_xtra_gw5a.v -I $rtl/hdmi $(echo "$rtl"/hdmi/*.sv)
    read_verilog $(echo "$rtl"/*.v)
    read_verilog -sv $(echo "$rtl"/*.sv)
    synth_gowin -family gw5a -top top -run :map_luts
    sort
    read_verilog -icells -lib -specify +/abc9_model.v
    abc9 -maxlut 8 -W 3000 -D 9000
    clean
    synth_gowin -family gw5a -top top -run map_cells:
    write_json ctrl.json
" || exit 1
grep -E 'conflicting drivers|has no driver|found logic loop' synth.log && exit 1
python3 "$here/tools/ddr3_boundary_check.py" ctrl.json || exit 1
json=$out/ctrl.json
if [[ -n ${REUSE_FROM:-} ]]; then
    python3 "$here/tools/reuse_place.py" "$REUSE_FROM" ctrl.json reuse.json \
        --cst "$here/top.cst" --min-fraction "${REUSE_MIN:-0.7}" ${REUSE_ARGS:-} || exit 1
    json=$out/reuse.json
fi
[[ -n ${SYNTH_ONLY:-} ]] && exit 0

export NPNR_GOWIN_CLK_FIRST=bus_clk
one() {
    local s=$1 d=$out/s$1
    rm -rf "$d"; mkdir -p "$d"
    TINYVCMI_STA_DUMP=$d/sta.json "$nextpnr_himbaechel" --json "$json" --write "$d/ctrl-routed.json" --device "$gowin_device" \
        --freq 50 --seed "$s" --vopt "cst=$here/top.cst" --sdc "$here/open.sdc" --timing-allow-fail \
        --placer-heap-beta 0.7 --pre-place "$here/tools/ae350_place.py" \
        --post-route "$vcmi/tools/ddr3_sta.py" >"$d/nextpnr.log" 2>&1 ||
        { echo "seed $s: FAIL nextpnr: $(grep -h ERROR "$d/nextpnr.log" | head -1)"; return; }
    grep -qE 'matched no objects|Cell .* not found' "$d/nextpnr.log" && { echo "seed $s: FAIL a constraint matched nothing"; return; }
    "$oss_suite/py3bin/python3" -m apycula.gowin_pack -d "$gowin_family" --ready_as_gpio --done_as_gpio \
        --ddr3-context "$vcmi/fpga/ddr3/ddr3_balls.json" -o "$d/core.fs" "$d/ctrl-routed.json" >"$d/pack.log" 2>&1 ||
        { echo "seed $s: FAIL pack"; return; }
    (cd "$vcmi/tools" && python3 ddr3_image_check.py "$d/core.fs" --exact-lanes \
        --vendor "$vcmi/build/ddr3_ctrl/vendor/impl/pnr/probe.fs") >"$d/check.log" 2>&1 ||
        { echo "seed $s: FAIL DDR3 settings"; return; }
    python3 "$here/tools/ae350_clock_check.py" "$d/ctrl-routed.json" >"$d/clocks.log" 2>&1 &&
        verdict=PASS || verdict="FAIL $(grep FAIL "$d/clocks.log" | tr '\n' ' ')"
    python3 "$here/tools/half_cycle_check.py" "$d/sta.json" >"$d/half.log" 2>&1 ||
        verdict="FAIL $(tail -1 "$d/half.log") ${verdict#PASS}"
    echo "seed $s: $verdict $(grep clocks: "$d/clocks.log") sha256 $(sha256sum <"$d/core.fs" | cut -c1-8)"
}
for s in "$@"; do one "$s" | tee "s$s.out" & done
wait
