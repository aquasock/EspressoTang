// SPDX-License-Identifier: GPL-2.0-or-later
// n64 GAME: play it on EspressoN64 (game.h). The core has the whole console; the program that
// its AE350 runs comes with the game, from n64.program. The BL616 sends both, in a file that this
// makes. The core keeps no saves, and does not say when HOME and - are held: RECONFIG ends a game.
#define NAME "n64"
#define SYSTEM "Nintendo 64"
#define CORE "/sd/cores/n64.core"
#define ROOM (66 << 20) // a zip may be a little larger than the 64 MB in it
#define ROOM_SAID "64 MB"
#define LEAVE "Press RECONFIG on the board to come back. Nothing that the game saves is kept."
#include "game.h"

#include "n64_rom.h"

#define MADE "/sd/cores/n64.game"
#define SUPPORT "/sd/cores/n64.program"
#define SPEED 385000 // bytes a second, about, that the BL616 sends

static bool is_game(const uint8_t start[START])
{
    return start[0] == 0x80 || start[0] == 0x37 || start[0] == 0x40;
}

static const char *folder_of(const char *game)
{
    (void)game;
    return "n64";
}

static bool has_clock(void)
{
    return false;
}

static void progress(uint32_t done, uint32_t all)
{
    static uint32_t said = -1;
    const uint32_t percent = all ? (uint64_t)done * 100 / all : 100;
    if (percent / 5 == said / 5)
        return;
    said = percent;
    printf("\rUnpacking: %u%%", (unsigned)percent);
    fflush(stdout);
}

// It takes longer than any other system's, so the screen says what goes on.
static const char *made_of(const char *game, const char **why)
{
    show_text();
    printf("\n%s\n", strrchr(game, '/') + 1);
    n64_progress = progress;
    *why = n64_convert(game, SUPPORT, MADE);
    printf("\n");
    if (!*why)
        printf("The core is loaded and given %u MB, in about %u seconds.\n", (unsigned)(n64_out.done >> 20), 10 + (unsigned)(n64_out.done / SPEED));
    fflush(stdout);
    return MADE;
}

static void settings_text(char *to, size_t size)
{
    snprintf(to, size, "00"); // There are none yet, and the line has to have some
}
