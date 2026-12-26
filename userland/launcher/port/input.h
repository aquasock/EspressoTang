// SPDX-License-Identifier: GPL-2.0-only
// The gamepads and the console's keys, for rg_input.c.
#include <espresso.h>
#include <unistd.h>

// One key that was typed, as if it were held for two looks at the pads and
// then let go for one: a terminal does not say when a key is released.
static uint32_t typed_key(void)
{
    static uint32_t key;
    static int looks;
    if (looks > 0)
        return --looks > 0 ? key : 0;
    if (!console_typed())
        return 0;
    char text[4] = {0};
    if (read(0, text, 1) != 1)
        return 0;
    if (text[0] == '\e' && console_typed() >= 2 && read(0, text + 1, 2) != 2)
        return 0;
    key = 0;
    if (text[1])
    {
        switch (text[2])
        {
        case 'A': key = RG_KEY_UP; break;
        case 'B': key = RG_KEY_DOWN; break;
        case 'C': key = RG_KEY_RIGHT; break;
        case 'D': key = RG_KEY_LEFT; break;
        case 'Z': key = RG_KEY_SELECT; break;
        }
    }
    else
    {
        switch (text[0])
        {
        case '\r': case '\n': key = RG_KEY_A; break;
        case '\e': case '\b': case 0x7f: key = RG_KEY_B; break;
        case '\t': key = RG_KEY_START; break;
        case 'm': key = RG_KEY_MENU; break;
        case 'o': key = RG_KEY_OPTION; break;
        case 'x': key = RG_KEY_X; break;
        }
    }
    looks = 2;
    return key;
}

static uint32_t read_pads_and_keys(void)
{
    static const struct { uint32_t pad, key; } map[] = {
        {PAD_UP, RG_KEY_UP}, {PAD_RIGHT, RG_KEY_RIGHT}, {PAD_DOWN, RG_KEY_DOWN}, {PAD_LEFT, RG_KEY_LEFT},
        {PAD_MINUS, RG_KEY_SELECT}, {PAD_PLUS, RG_KEY_START}, {PAD_HOME, RG_KEY_MENU},
        {PAD_ZL | PAD_ZR, RG_KEY_OPTION}, {PAD_A, RG_KEY_A}, {PAD_B, RG_KEY_B}, {PAD_X, RG_KEY_X},
        {PAD_Y, RG_KEY_Y}, {PAD_L, RG_KEY_L}, {PAD_R, RG_KEY_R},
    };
    const uint32_t held = pads_held();
    uint32_t keys = 0;
    for (size_t i = 0; i < RG_COUNT(map); ++i)
        if (held & map[i].pad)
            keys |= map[i].key;
    return keys ? keys : typed_key();
}
