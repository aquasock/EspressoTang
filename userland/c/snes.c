// SPDX-License-Identifier: GPL-2.0-or-later
// snes GAME: play it on TinySNES (game.h). All of it is in the FPGA: there is no player, and
// no save states. The BL616 sends the game as it is in a file that this makes of it.
#define NAME "snes"
#define SYSTEM "Super Nintendo"
#define CORE "/sd/cores/tinysnes.core"
#define ROOM ((8 << 20) + 512)
#define ROOM_SAID "8 MB"
#include "game.h"

#include "snes_rom.h"
#include "snes_settings.h"

#define MADE "/sd/cores/tinysnes.game"

static struct snes_rom rom;

// Nothing at its start says so; snes_rom.h finds out.
static bool is_game(const uint8_t start[START])
{
    (void)start;
    return true;
}

static const char *folder_of(const char *game)
{
    (void)game;
    return "snes";
}

static bool has_clock(void)
{
    return false;
}

static const char *made_of(const char *game, const char **why)
{
    *why = snes_convert(game, MADE, &rom);
    return MADE;
}

static void settings_text(char *to, size_t size)
{
    static char json[2][4096];
    uint8_t bytes[SNES_SENT];
    for (int i = 0; i < 2; i++) {
        const long length = read_file(i ? ALL_SETTINGS : SNES_SETTINGS, json[i], sizeof json[i] - 1);
        json[i][length > 0 ? length : 0] = 0;
    }
    snes_settings_read(json[0], json[1], rom.save_kb, bytes);
    for (int i = 0; i < SNES_SENT; i++)
        snprintf(to + 2 * i, size - 2 * i, "%02x", bytes[i]);
}
