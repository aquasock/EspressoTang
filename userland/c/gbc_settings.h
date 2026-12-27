// SPDX-License-Identifier: GPL-2.0-or-later
// The settings of the Game Boy's and the Game Boy Color's games, as nes_settings.h has the
// NES's. TinyGBC's player takes them as 24 bytes, its HostSettings: the volume in percent and
// mute, four of nothing, the palette, the colours' correction, the time in seconds since 1970
// or 0, and for each button of the Game Boy which one of the pad it is.
#pragma once
#include "settings.h"

#define GBC_SETTINGS "/etc/launcher/gbc.json"
#define GBC_BUTTONS 8
#define GBC_PAD_BUTTONS 14
#define GBC_PALETTES 6
#define GBC_COLOURS 3
enum { GBC_VOLUME, GBC_PALETTE = 6, GBC_COLOUR, GBC_TIME, GBC_MAP = GBC_TIME + 8, GBC_SETTINGS_SIZE = GBC_MAP + GBC_BUTTONS };

// The places in these lists are what the player goes by: its tinygbc_pad.h and tinygbc_video.h.
static const char *const gbc_buttons[GBC_BUTTONS] = { "B", "A", "Select", "Start", "Up", "Down", "Left", "Right" };
static const char *const gbc_pad_buttons[GBC_PAD_BUTTONS] = {
    "A", "B", "+", "-", "Up", "Down", "Left", "Right", "X", "Y", "L", "R", "ZL", "ZR",
};
static const char *const gbc_palettes[GBC_PALETTES] = { "Off", "Auto", "DMG", "Pocket", "Light", "GBC" };
static const char *const gbc_colours[GBC_COLOURS] = { "Off", "Accurate", "Fast" };
static const uint8_t gbc_defaults[GBC_SETTINGS_SIZE] = {
    [GBC_VOLUME] = VOLUME_DEFAULT, [GBC_MAP] = 1, 0, 3, 2, 4, 5, 6, 7,
};

// What its own file says of one thing.
static inline void gbc_setting(const char *key, const char *text, uint8_t *to)
{
    if (!strcmp(key, "Palette"))
        to[GBC_PALETTE] = settings_find(gbc_palettes, GBC_PALETTES, text, to[GBC_PALETTE]);
    else if (!strcmp(key, "Colours"))
        to[GBC_COLOUR] = settings_find(gbc_colours, GBC_COLOURS, text, to[GBC_COLOUR]);
    else if (!strncmp(key, "Pad.", 4)) {
        const int button = settings_find(gbc_buttons, GBC_BUTTONS, key + 4, -1);
        if (button >= 0)
            to[GBC_MAP + button] = settings_find(gbc_pad_buttons, GBC_PAD_BUTTONS, text, to[GBC_MAP + button]);
    }
}

// What the files say, and the defaults for what they do not or what makes no sense.
static inline void gbc_settings_read(const char *gbc, const char *all, uint64_t time, uint8_t *to)
{
    memcpy(to, gbc_defaults, GBC_SETTINGS_SIZE);
    settings_read(gbc, gbc_setting, to);
    to[GBC_VOLUME] = settings_volume(all);
    for (int i = 0; i < 8; i++)
        to[GBC_TIME + i] = time >> 8 * i;
}
