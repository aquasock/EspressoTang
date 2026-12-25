// SPDX-License-Identifier: GPL-3.0-or-later
// A flash whose power can go at any byte, under bl616/src/store.c.
#include <stdlib.h>
#include <string.h>

#include "store.h"

#define FIRST 0x3F0000u
static uint8_t s_flash[0x10000];
static long s_left = -1; // steps until the power goes; negative for never
static int s_wrong;

void flash_new(void) { memset(s_flash, 0xff, sizeof(s_flash)); s_left = -1; s_wrong = 0; }
void flash_power(long steps) { s_left = steps; }
int flash_wrong(void) { return s_wrong; }
uint8_t *flash(void) { return s_flash; }

static int gone(void) { return s_left == 0 || (s_left > 0 && --s_left == 0); }
static int outside(uint32_t at, uint32_t len)
{
    if (at < FIRST || at + len > FIRST + sizeof(s_flash))
        s_wrong++;
    return s_wrong;
}

int bflb_flash_erase(uint32_t at, uint32_t len)
{
    if (outside(at, len) || at % 4096 || len != 4096)
        return s_wrong++, -1;
    // Stopped half way, some of it is erased and some not quite.
    for (uint32_t i = 0; i < len; i += 64) {
        if (gone())
            return -1;
        memset(s_flash + at - FIRST + i, 0xff, 64);
    }
    return 0;
}
int bflb_flash_write(uint32_t at, uint8_t *data, uint32_t len)
{
    if (outside(at, len))
        return -1;
    for (uint32_t i = 0; i < len; i++) {
        if (gone())
            return -1;
        s_flash[at - FIRST + i] &= data[i]; // only an erase sets bits
    }
    return 0;
}
int bflb_flash_read(uint32_t at, uint8_t *data, uint32_t len)
{
    if (outside(at, len))
        return -1;
    memcpy(data, s_flash + at - FIRST, len);
    return 0;
}
