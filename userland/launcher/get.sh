#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Put retro-go, at the commit the launcher is made from, with the changes it
# needs here, into a directory. RETRO_GO is another place to get it from.
#
#   userland/launcher/get.sh DIRECTORY
set -e
[ $# = 1 ] || { sed -n 's/^# \{0,1\}//p' "$0"; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
commit=4ced120669750ca7228fd0414211430c1d923166
rm -rf "$1.new"
git init -q "$1.new"
git -C "$1.new" fetch -q --depth 1 "${RETRO_GO:-https://github.com/ducalex/retro-go.git}" $commit
git -C "$1.new" -c advice.detachedHead=false checkout -q FETCH_HEAD
git -C "$1.new" apply "$here"/patches/*.patch
in="$1.new/components/retro-go"
mkdir "$in/targets/espresso"
cp "$here/port/config.h" "$in/targets/espresso/config.h"
cp "$here/port/display.h" "$in/drivers/display/espresso.h"
mkdir -p "$in/drivers/input"
cp "$here/port/input.h" "$in/drivers/input/espresso.h"
rm -rf "$1"
mv "$1.new" "$1"
