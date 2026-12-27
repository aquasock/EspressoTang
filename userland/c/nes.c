// SPDX-License-Identifier: GPL-2.0-or-later
// nes [--resume] GAME: play it on TinyNES (game.h).
#define NAME "nes"
#define SYSTEM "NES"
#define CORE "/sd/cores/tinynes.core"
#define PLAYER "/sd/cores/tinynes.play" // tools/player_file.py
#define ROOM (2 << 20)            // the player's CART_MAX
#define ROOM_SAID "2 MB"
#include "game.h"

#include "nes_settings.h"

static bool is_game(const uint8_t start[START])
{
    return !memcmp(start, "NES\x1a", 4);
}

static const char *folder_of(const char *game)
{
    (void)game;
    return "nes";
}

static bool has_clock(void)
{
    return false;
}

static void settings_text(char *to, size_t size)
{
    static char json[2][4096];
    uint8_t bytes[NES_SETTINGS_SIZE];
    for (int i = 0; i < 2; i++) {
        const long length = read_file(i ? ALL_SETTINGS : NES_SETTINGS, json[i], sizeof json[i] - 1);
        json[i][length > 0 ? length : 0] = 0;
    }
    nes_settings_read(json[0], json[1], bytes);
    for (int i = 0; i < NES_SETTINGS_SIZE; i++)
        snprintf(to + 2 * i, size - 2 * i, "%02x", bytes[i]);
}
