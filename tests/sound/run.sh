#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The kernel's sample rate converter and volume on the PC (main.rs).
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$here"
PATH="$HOME/.cargo/bin:$PATH" rustc --edition 2021 -O -C debug-assertions -o "$work/test" main.rs
"$work/test"
