#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Load the FPGA core into a board in one-wire mode, wait for its DDR3 to train
# and hand it to the AE350, whose boot ROM then waits for a program.
#
#   tools/load_core.sh <core.fs>
#
# The FPGA forgets the core when its power goes. Needs Tang-Build beside this
# repository, or OSS_CAD_SUITE.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
suite=${OSS_CAD_SUITE:-$here/../Tang-Build/toolchain/oss-cad-suite}
ports=(/dev/serial/by-id/usb-SIPEED_USB_Debugger_*-if01-port0)
[[ ${#ports[@]} == 1 && -e ${ports[0]} ]] || { echo "no board in one-wire mode" >&2; exit 1; }
probe() { PYTHONDONTWRITEBYTECODE=1 python3 "$here/fpga/core/tools/ddr3_write_probe.py" --port "${ports[0]}" --baud 2000000 "$@"; }
"$suite/bin/openFPGALoader" -c ft2232 "$1"
sleep 1
probe ctrl --wait-train 30 --watch 2
probe handover --soak 5 --listen 0
