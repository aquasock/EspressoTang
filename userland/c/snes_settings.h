// SPDX-License-Identifier: GPL-2.0-or-later
// The settings of the Super Nintendo's games, as nes_settings.h has the NES's. The BL616 gives
// them to the core, as ten bytes (bl616/src/play.c): the pad's map, the picture, the volume,
// and how many KB the cartridge's battery keeps.
#pragma once
#include "settings.h"

#define SNES_SETTINGS "/etc/launcher/snes.json"
#define SNES_BUTTONS 12
#define SNES_SHAPES 3
enum { SNES_SHAPE, SNES_LINES, SNES_VOLUME, SNES_PAD, SNES_CHOICES = SNES_PAD + SNES_BUTTONS, SNES_SENT = 10 };

// The places in these lists are what the core goes by: the bits of its pad word, the numbers of its shapes.
static const char *const snes_buttons[SNES_BUTTONS] = {
    "B", "Y", "Select", "Start", "Up", "Down", "Left", "Right", "A", "X", "L", "R",
};
static const char *const snes_pad_buttons[SNES_BUTTONS] = {
    "B", "Y", "-", "+", "Up", "Down", "Left", "Right", "A", "X", "L", "R",
};
static const char *const snes_shapes[SNES_SHAPES] = { "4:3", "8:7", "1:1" };
static const char *const snes_lines[2] = { "Off", "On" }; // the fifteen under the usual 224
static const uint8_t snes_defaults[SNES_CHOICES] = {
    [SNES_LINES] = 1, [SNES_VOLUME] = VOLUME_DEFAULT, [SNES_PAD] = 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11,
};

// What its own file says of one thing.
static inline void snes_setting(const char *key, const char *text, uint8_t *to)
{
    if (!strcmp(key, "Shape"))
        to[SNES_SHAPE] = settings_find(snes_shapes, SNES_SHAPES, text, to[SNES_SHAPE]);
    else if (!strcmp(key, "Lines"))
        to[SNES_LINES] = settings_find(snes_lines, 2, text, to[SNES_LINES]);
    else if (!strncmp(key, "Pad.", 4)) {
        const int button = settings_find(snes_buttons, SNES_BUTTONS, key + 4, -1);
        if (button >= 0)
            to[SNES_PAD + button] = settings_find(snes_pad_buttons, SNES_BUTTONS, text, to[SNES_PAD + button]);
    }
}

// What the files say, and the defaults for what they do not or what makes no sense.
static inline void snes_settings_read(const char *snes, const char *all, unsigned save_kb, uint8_t to[SNES_SENT])
{
    uint8_t chosen[SNES_CHOICES];
    memcpy(chosen, snes_defaults, SNES_CHOICES);
    settings_read(snes, snes_setting, chosen);
    // Four bits for each button of the console's, the last one's first.
    for (int i = 0; i < SNES_BUTTONS; i += 2)
        to[5 - i / 2] = chosen[SNES_PAD + i + 1] << 4 | chosen[SNES_PAD + i];
    to[6] = chosen[SNES_LINES] << 2 | chosen[SNES_SHAPE];
    // Of 256, and squared, as it is heard.
    const unsigned volume = settings_volume(all), gain = (volume * volume * 256 + 5000) / 10000;
    to[7] = gain;
    to[8] = gain >> 8;
    to[9] = save_kb;
}
