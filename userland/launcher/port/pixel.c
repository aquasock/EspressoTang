// SPDX-License-Identifier: GPL-2.0-or-later
// The pictures in port/pixel/, made by userland/launcher/pixel.py from the
// Pixel theme's (THIRD_PARTY.md): put in as they are, each as a binfile_t.
#include <rg_system.h>
#include <string.h>
#include "gui.h"

#define PICTURE(name)                                              \
    __asm__(".section .rodata.picture_" #name ",\"a\"\n"           \
            ".balign 4\n"                                          \
            ".globl picture_" #name "\n"                           \
            "picture_" #name ":\n"                                 \
            "    .word 1f, 3f - 2f\n"                              \
            "2:  .incbin \"port/pixel/" #name ".png\"\n"           \
            "3:\n"                                                 \
            "1:  .asciz \"" #name ".png\"\n"                       \
            ".previous\n");                                        \
    extern const binfile_t picture_##name;
#define SYSTEM(name) PICTURE(list_##name) PICTURE(page_##name)

SYSTEM(nes) SYSTEM(snes) SYSTEM(n64) SYSTEM(gb) SYSTEM(gbc) SYSTEM(gba) SYSTEM(gw) SYSTEM(sms) SYSTEM(gg)
SYSTEM(md) SYSTEM(col) SYSTEM(pce) SYSTEM(lnx) SYSTEM(msx) SYSTEM(favorite) SYSTEM(recent)
PICTURE(background_doom) PICTURE(list_doom) // The theme has no picture for it

#define BOTH(name) &picture_list_##name, &picture_page_##name

const binfile_t *pixel_images[] = {
    BOTH(nes), BOTH(snes), BOTH(n64), BOTH(gb), BOTH(gbc), BOTH(gba), BOTH(gw), BOTH(sms), BOTH(gg),
    BOTH(md), BOTH(col), BOTH(pce), BOTH(lnx), BOTH(msx), BOTH(favorite), BOTH(recent),
    &picture_background_doom, &picture_list_doom, 0,
};

// Whether the system's logo is in its frame.
bool pixel_logo(const char *name)
{
    return strcmp(name, "doom") != 0;
}

rg_color_t pixel_colour(const char *name)
{
    static const struct {
        const char *name;
        uint16_t colour;
    } colours[] = {
#include "pixel/colours.h"
    };

    for (size_t i = 0; i < RG_COUNT(colours); i++)
        if (strcmp(colours[i].name, name) == 0)
            return colours[i].colour;
    return C_DIM_GRAY;
}
