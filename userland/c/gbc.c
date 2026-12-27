// SPDX-License-Identifier: GPL-2.0-or-later
// gbc [--resume] GAME: play it, a Game Boy's or a Game Boy Color's, on TinyGBC (game.h).
#define NAME "gbc"
#define SYSTEM "Game Boy"
#define CORE "/sd/cores/tinygbc.core"
#define PLAYER "/sd/cores/tinygbc.play" // tools/player_file.py
#define ROOM (4 << 20)            // the player's CART_MAX
#define ROOM_SAID "4 MB"
#include "game.h"

#include "gbc_settings.h"

#include <time.h>

// The start of the logo, without which a Game Boy does not run it.
static bool is_game(const uint8_t start[START])
{
    return !memcmp(start + 0x104, "\xce\xed\x66\x66", 4);
}

// The launcher has a page for each, and the same name may be on both.
static const char *folder_of(const char *game)
{
    static const char gb[] = "/sd/media/gb/";
    return strncmp(game, gb, sizeof gb - 1) ? "gbc" : "gb";
}

static bool has_clock(void)
{
    return true;
}

static void settings_text(char *to, size_t size)
{
    static char json[2][4096];
    uint8_t bytes[GBC_SETTINGS_SIZE];
    for (int i = 0; i < 2; i++) {
        const long length = read_file(i ? ALL_SETTINGS : GBC_SETTINGS, json[i], sizeof json[i] - 1);
        json[i][length > 0 ? length : 0] = 0;
    }
    // Without a clock of its own this system starts in 1970, and the cartridge's is not kept.
    const time_t now = time(NULL);
    gbc_settings_read(json[0], json[1], now > 1735689600 ? now : 0, bytes);
    for (int i = 0; i < GBC_SETTINGS_SIZE; i++)
        snprintf(to + 2 * i, size - 2 * i, "%02x", bytes[i]);
}
