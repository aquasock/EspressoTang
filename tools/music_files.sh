#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Make the launcher's music from the album "A Bag of Chips [Vol.3]" by Zane Little,
# as downloaded in FLAC and unpacked: its loops, as WAV files of 16 bits, and
# credits.txt, which the launcher shows. All of it goes to /sd/launcher_media/music. Needs ffmpeg.
#
#     tools/music_files.sh ALBUM OUT
set -euo pipefail
[ $# = 2 ] || { sed -n 's/^# \{0,1\}//p' "$0" | tail -n +2; exit 2; }
mkdir -p "$2"
found=0
for from in "$1"/*" -Loop-.flac"; do
    [ -e "$from" ] || continue
    name="${from##* - }"                # 13 Jelly -Loop-.flac
    name="${name#* }"
    ffmpeg -nostdin -loglevel error -y -i "$from" -map 0:a -map_metadata -1 -fflags +bitexact \
        -af aresample=dither_method=triangular -c:a pcm_s16le "$2/${name% -Loop-.flac}.wav"
    found=$((found + 1))
done
[ $found != 0 ] || { echo "$1: no loops" >&2; exit 1; }
cat > "$2/credits.txt" <<'T'
A Bag of Chips [Vol.3] by Zane Little
zanelittle.bandcamp.com/album/a-bag-of-chips-vol-3
Licence: CC BY 4.0
creativecommons.org/licenses/by/4.0
Changed: converted to 16-bit WAV
T
echo "$found loops in $2"
