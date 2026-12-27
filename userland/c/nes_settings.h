// SPDX-License-Identifier: GPL-2.0-or-later
// The settings of the NES's games, in files that the launcher writes (its
// port/settings.c) and `nes` reads for each game: its own, and for the volume the one
// for all programs. TinyNES's player takes them as 20
// bytes, its HostSettings: for each button of the NES which one of the pad it is, for
// both pads, then the picture's shape and palette, the volume in percent, and mute,
// which stays off: a volume of 0 is silent.
#pragma once
#include "settings.h"

#define NES_SETTINGS "/etc/launcher/nes.json"
#define NES_BUTTONS 8
#define NES_PAD_BUTTONS 14
#define NES_SHAPES 3
#define NES_PALETTES 24
enum { NES_SHAPE = 2 * NES_BUTTONS, NES_PALETTE, NES_VOLUME, NES_MUTE, NES_SETTINGS_SIZE };

// The places in these lists are what the player goes by.
static const char *const nes_buttons[NES_BUTTONS] = { "A", "B", "Select", "Start", "Up", "Down", "Left", "Right" };
static const char *const nes_pad_buttons[NES_PAD_BUTTONS] = {
    "B", "Y", "Up", "Down", "Left", "Right", "-", "+", "A", "X", "L", "R", "ZL", "ZR",
};
static const char *const nes_shapes[NES_SHAPES] = { "8:7", "1:1", "4:3" };
static const char *const nes_palettes[NES_PALETTES] = { // TinyNES's tools/gen_fceumm_palettes.py
    "fceumm", "asqrealc", "restored-wii-vc", "wii-vc", "rgb", "yuv-v3", "unsaturated-final",
    "sony-cxa2025as-us", "pal", "bmf-final2", "bmf-final3", "smooth-fbx", "composite-direct-fbx",
    "pvm-style-d93-fbx", "ntsc-hardware-fbx", "nes-classic-fbx-fs", "nescap", "wavebeam",
    "digital-prime-fbx", "magnum-fbx", "smooth-v2-fbx", "nes-classic-fbx", "royaltea", "mugicha",
};
static const uint8_t nes_defaults[NES_SETTINGS_SIZE] = { 0, 1, 6, 7, 2, 3, 4, 5, 0, 1, 6, 7, 2, 3, 4, 5, 0, 0, VOLUME_DEFAULT, 0 };

// What its own file says of one thing.
static inline void nes_setting(const char *key, const char *text, uint8_t *to)
{
    if (!strcmp(key, "Shape"))
        to[NES_SHAPE] = settings_find(nes_shapes, NES_SHAPES, text, to[NES_SHAPE]);
    else if (!strcmp(key, "Palette"))
        to[NES_PALETTE] = settings_find(nes_palettes, NES_PALETTES, text, to[NES_PALETTE]);
    else if (!strncmp(key, "Pad", 3) && (key[3] == '1' || key[3] == '2') && key[4] == '.') {
        const int button = settings_find(nes_buttons, NES_BUTTONS, key + 5, -1);
        uint8_t *map = to + (key[3] - '1') * NES_BUTTONS;
        if (button >= 0)
            map[button] = settings_find(nes_pad_buttons, NES_PAD_BUTTONS, text, map[button]);
    }
}

// What the files say, and the defaults for what they do not or what makes no sense.
static inline void nes_settings_read(const char *nes, const char *all, uint8_t *to)
{
    memcpy(to, nes_defaults, NES_SETTINGS_SIZE);
    settings_read(nes, nes_setting, to);
    to[NES_VOLUME] = settings_volume(all);
}
