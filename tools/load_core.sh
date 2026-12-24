#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Load the FPGA core into a board in one-wire mode and show how it starts. The
# core tests the DDR3 and starts the AE350, whose boot ROM waits two seconds for
# the PC and then starts the kernel on the SD card.
#
#   tools/load_core.sh [--hold] <core.fs>
#
# --hold keeps the boot ROM waiting for the PC. The FPGA forgets the core when
# its power goes. Needs Tang-Build beside this repository, or OSS_CAD_SUITE.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
suite=${OSS_CAD_SUITE:-$here/../Tang-Build/toolchain/oss-cad-suite}
hold=
if [[ ${1:-} == --hold ]]; then hold=--hold; shift; fi
[[ $# == 1 && -f $1 ]] || { echo "usage: load_core.sh [--hold] <core.fs>" >&2; exit 2; }
ports=(/dev/serial/by-id/usb-SIPEED_USB_Debugger_*-if01-port0)
[[ ${#ports[@]} == 1 && -e ${ports[0]} ]] || { echo "no board in one-wire mode" >&2; exit 1; }
"$suite/bin/openFPGALoader" -c ft2232 "$1"
python3 "$here/tools/one_wire.py" start $hold && exit
echo "the core did not start the processor; its DDR3 training and memory test say:" >&2
PYTHONDONTWRITEBYTECODE=1 python3 "$here/fpga/core/tools/ddr3_write_probe.py" \
    --port "${ports[0]}" --baud 2000000 ctrl --wait-train 10 --watch 2
exit 1
