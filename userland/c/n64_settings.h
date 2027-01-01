// SPDX-License-Identifier: GPL-2.0-or-later
// The settings of the Nintendo 64's games, as nes_settings.h has the NES's. The BL616 gives them
// to the core, as nine bytes (bl616/src/play.c): what the game saves in, and for each button of a
// Wii Classic Controller, in the order of its report's bits, which of the N64's it is.
#pragma once
#include "settings.h"

#define N64_SETTINGS "/etc/launcher/n64.json"
#define N64_BUTTONS 14
#define N64_PAD_BUTTONS 15
#define N64_SENT 9

// The places in the first list are the core's numbers for them.
static const char *const n64_buttons[N64_BUTTONS] = {
    "A", "B", "Z", "Start", "Up", "Down", "Left", "Right", "L", "R", "C Up", "C Down", "C Left", "C Right",
};
// The right stick is always the C buttons, so that one of them needs no button. ZR is another Z until something else is put on it.
enum { N64_ZR = 7, N64_STICK = 14, N64_NONE = 15 };
static const char *const n64_pad_buttons[N64_PAD_BUTTONS] = {
    "A", "B", "X", "Y", "L", "R", "ZL", "ZR", "+", "-", "Up", "Down", "Left", "Right", "Right stick",
};
static const uint8_t n64_pad_bits[N64_STICK] = { 12, 14, 11, 13, 5, 1, 15, 10, 2, 4, 8, 6, 9, 7 }; // wii_pad.v
static const uint8_t n64_defaults[N64_BUTTONS] = { 0, 1, 4, 8, 10, 11, 12, 13, 6, 5, N64_STICK, 9, 3, 2 };

static inline void n64_setting(const char *key, const char *text, uint8_t *to)
{
    const int button = strncmp(key, "Pad.", 4) ? -1 : settings_find(n64_buttons, N64_BUTTONS, key + 4, -1);
    if (button >= 0)
        to[button] = settings_find(n64_pad_buttons, N64_PAD_BUTTONS, text, to[button]);
}

// What the file says, and the defaults for what it does not or what makes no sense.
static inline void n64_settings_read(const char *n64, unsigned saves, uint8_t to[N64_SENT])
{
    uint8_t chosen[N64_BUTTONS], of[16];
    memcpy(chosen, n64_defaults, sizeof chosen);
    settings_read(n64, n64_setting, chosen);
    memset(of, N64_NONE, sizeof of);
    for (int i = 0; i < N64_BUTTONS; i++)
        if (chosen[i] != N64_STICK)
            of[n64_pad_bits[chosen[i]]] = i;
    if (of[n64_pad_bits[N64_ZR]] == N64_NONE)
        of[n64_pad_bits[N64_ZR]] = 2;
    to[0] = saves;
    for (int i = 0; i < 16; i += 2)
        to[1 + i / 2] = of[i + 1] << 4 | of[i];
}
