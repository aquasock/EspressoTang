// SPDX-License-Identifier: GPL-3.0-or-later
// A card, an FPGA and an EspressoOS for bl616/src/core.c.
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "bridge.h"
#include "card.h"
#include "core.h"
#include "gowin.h"
#include "play.h"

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

// What the FPGA runs after a core was loaded; tests/play has one.
void (*on_uart)(int tinynes);
unsigned (*on_read)(unsigned char *to, unsigned most);
void (*on_write)(const unsigned char *data, unsigned len);
unsigned now_ms;
int no_memory; // for more than this
int no_memory_at, no_memory_times; // from the how manieth time on, and how many more
unsigned char written[1 << 18];
unsigned written_len;
char lines[4096];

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
    lines[0] = 0;
    no_memory = no_memory_at = no_memory_times = 0;
}

int command_printf(const char *format, ...)
{
    va_list args;
    va_start(args, format);
    vsnprintf(printed + strlen(printed), sizeof(printed) - strlen(printed), format, args);
    va_end(args);
    return 0;
}

void play_uart(bool tinynes) { event(tinynes ? "tinynes" : "espresso"); if (on_uart) on_uart(tinynes); }
size_t play_read(uint8_t *out, size_t max) { return on_read ? on_read(out, max) : 0; }
void play_write(const void *data, size_t len) { if (on_write) on_write(data, len); }
uint32_t play_ms(void) { return now_ms; }
void play_say(const char *line) { if (strlen(lines) + strlen(line) + 2 < sizeof(lines)) strcat(strcat(lines, line), "\n"); }

static void *memory(uint32_t size)
{
    if (no_memory_at && --no_memory_at == 0) {
        if (no_memory_times && no_memory_times--)
            no_memory_at = 1;
        return NULL;
    }
    return no_memory && size > (unsigned)no_memory ? NULL : malloc(size);
}

// Each piece alone, so that a byte past its end is found.
bool play_memory(uint8_t **piece, uint32_t size)
{
    void *may = memory(size);
    free(may);
    for (uint32_t at = 0; may && at < size; at += PLAY_PIECE)
        piece[at / PLAY_PIECE] = malloc(size - at < PLAY_PIECE ? size - at : PLAY_PIECE);
    return may;
}

void command_write(const void *data, size_t len)
{
    if (written_len + len <= sizeof(written))
        memcpy(written + written_len, data, len);
    written_len += len;
}

void core_say(const char *text) { strcat(said, text); }

void core_wait(unsigned ms)
{
    now_ms += ms;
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
