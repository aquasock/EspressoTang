// SPDX-License-Identifier: GPL-3.0-or-later
// A card, an FPGA and an EspressoOS for bl616/src/core.c.
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "bridge.h"
#include "card.h"
#include "core.h"
#include "gowin.h"

volatile bridge_state_t bridge;

const unsigned char *disk;
unsigned disk_sectors;
int fail_finishes, no_card_again;
uint32_t gowin_seen[GOWIN_SEEN], gowin_clocks;
bool gowin_forget;
int bye_after, no_card, fail_read, fail_open, fail_erase, fail_finish, spoil_after;
char events[4096], said[1024], printed[1024];
unsigned char taken[1 << 20];
unsigned taken_len, reads, passes;
int card_mine, takes;

static void event(const char *name)
{
    strcat(events, name);
    strcat(events, " ");
}

void host_reset(void)
{
    fail_finishes = no_card_again = takes = 0;
    bye_after = no_card = fail_read = fail_open = fail_erase = fail_finish = spoil_after = 0;
    events[0] = said[0] = printed[0] = 0;
    taken_len = reads = passes = 0;
    card_mine = 0;
    bridge.linked = true;
}

int command_printf(const char *format, ...)
{
    va_list args;
    va_start(args, format);
    vsnprintf(printed + strlen(printed), sizeof(printed) - strlen(printed), format, args);
    va_end(args);
    return 0;
}

void core_say(const char *text) { strcat(said, text); }

void core_wait(unsigned ms)
{
    if (ms && bye_after >= 0 && (bye_after -= ms) <= 0)
        bridge.linked = false;
}

bool card_take(void)
{
    event(bridge.linked ? "TAKEN-IN-USE" : "take");
    card_mine = 1;
    return !no_card && !(++takes > 1 && no_card_again);
}

bool card_read(void *to, uint32_t first, uint32_t count)
{
    if (!card_mine || (uintptr_t)to % 32)
        event("BAD-READ");
    if (++reads == (unsigned)fail_read || first + count > disk_sectors)
        return false;
    memcpy(to, disk + 512 * first, 512 * count);
    if (spoil_after && reads > (unsigned)spoil_after)
        ((unsigned char *)to)[7] ^= 1;
    return true;
}

void card_give(void)
{
    if (card_mine)
        event("give");
    card_mine = 0;
}

bool gowin_open(void) { event("open"); return !fail_open; }
void gowin_close(void) { event("close"); }
bool gowin_erase(void) { event("erase"); return !fail_erase; }
void gowin_begin(void) { event("begin"); taken_len = 0; }
void gowin_send(const uint8_t *bytes, size_t len, bool last, unsigned hold)
{
    memcpy(taken + taken_len, bytes, len);
    taken_len += len;
    if (last)
        event(hold > 10 ? "last-slowly" : "last");
}
bool gowin_finish(void) { event(card_mine ? "FINISH-WITH-CARD" : "finish"); return !fail_finish && fail_finishes-- <= 0; }
void gowin_reload(void) { event(card_mine ? "RELOAD-WITH-CARD" : "reload"); }
