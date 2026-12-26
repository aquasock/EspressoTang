// SPDX-License-Identifier: GPL-3.0-or-later
#include "core.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "bridge.h"
#include "card.h"
#include "frame.h"
#include "gowin.h"

// The file is one head, and then the core's bytes:
//   "ETC1", their number, their CRC-32, the FPGA's IDCODE, the head's CRC-32
#define HEAD SECTOR_SIZE
#define MAGIC 0x31435445u
#define LEAST 1024u
#define MOST (16u << 20)

#define RUNS 64
#define PART 32 // sectors at a time
#define GOODBYE_MS 500

// How long each clock of the FPGA's is made, first and then for a second try.
#define HOLD 2
#define HOLD_SAFE 16

static struct {
    uint32_t first, count;
} s_runs[RUNS];
static size_t s_count;
static bool s_open;
static volatile bool s_busy;
static bool s_slow;
static unsigned s_hold = HOLD;
static uint32_t s_seen[GOWIN_SEEN]; // of a first attempt that failed
static const char *s_last = "none has been loaded since power-up";

typedef struct {
    size_t run;
    uint32_t in_run;
} place_t;

// The next sectors of the file, at most `most`; how many, or 0.
static uint32_t next(place_t *at, uint8_t *to, uint32_t most)
{
    while (at->run < s_count && at->in_run == s_runs[at->run].count) {
        at->run++;
        at->in_run = 0;
    }
    if (at->run == s_count)
        return 0;
    const uint32_t left = s_runs[at->run].count - at->in_run, n = left < most ? left : most;
    if (!card_read(to, s_runs[at->run].first + at->in_run, n))
        return 0;
    at->in_run += n;
    return n;
}

static uint32_t word(const uint8_t *p)
{
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}

// All of the core's bytes, to the FPGA too if `send`. NULL if they are right.
static const char *pass(uint8_t *part, bool send, unsigned hold)
{
    place_t at = { 0, 0 };
    if (next(&at, part, 1) != 1)
        return "the card cannot be read";
    const uint32_t size = word(part + 4), crc = word(part + 8);
    if (word(part) != MAGIC || crc32_update(0, part, 16) != word(part + 16) || size < LEAST || size > MOST)
        return "the file is not a core";
    if (word(part + 12) != GOWIN_IDCODE)
        return "the core is for another FPGA";
    uint32_t sum = 0;
    for (uint32_t left = size; left;) {
        const uint32_t sectors = next(&at, part, PART);
        if (sectors == 0)
            return "the card cannot be read, or the file is cut short";
        const uint32_t n = left < sectors * SECTOR_SIZE ? left : sectors * SECTOR_SIZE;
        sum = crc32_update(sum, part, n);
        if (send)
            gowin_send(part, n, n == left, hold);
        left -= n;
        core_wait(0);
    }
    return sum == crc ? NULL : "the file is damaged";
}

static const char *load(uint8_t *part, bool *gone)
{
    if (!card_take())
        return "the card does not answer";
    const char *wrong = pass(part, false, 0);
    if (wrong)
        return wrong;
    if (!gowin_open())
        return "the FPGA does not answer";
    *gone = true;
    for (int attempt = 0; attempt < 2; attempt++) {
        if (!gowin_erase())
            return "the FPGA could not be cleared";
        gowin_begin();
        wrong = pass(part, true, attempt ? HOLD_SAFE : s_hold);
        if (wrong)
            return wrong;
        // The new core may use the card as soon as it starts.
        card_give();
        if (gowin_finish()) {
            s_slow = attempt;
            return NULL;
        }
        if (attempt == 0) {
            memcpy(s_seen, gowin_seen, sizeof(s_seen));
            if (!card_take())
                return "the card does not answer again";
        }
    }
    return "the FPGA did not take the core";
}

static int go(void)
{
    if (s_count == 0)
        return 1;
    // While EspressoOS runs, the card is in use.
    for (int ms = 0; bridge.linked; ms += 10) {
        if (ms >= GOODBYE_MS) {
            command_printf("core: EspressoOS has not stopped\n");
            return 1;
        }
        core_wait(10);
    }
    s_busy = true;
    bool gone = false;
    s_slow = false;
    memset(s_seen, 0, sizeof(s_seen));
    memset(gowin_seen, 0, sizeof(gowin_seen));
    uint8_t *memory = malloc(PART * SECTOR_SIZE + 32); // whole cache lines
    const char *wrong = memory
        ? load((uint8_t *)(((uintptr_t)memory + 31) & ~(uintptr_t)31), &gone) : "not enough memory";
    free(memory);
    card_give();
    if (wrong && gone)
        gowin_reload();
    gowin_close();
    s_last = wrong ? wrong : "the last one was started";
    if (wrong && !gone) {
        core_say("core: ");
        core_say(wrong);
        core_say("\n");
    }
    s_count = 0;
    s_busy = false;
    return wrong != NULL;
}

static int add(int argc, char **argv)
{
    if (!s_open || argc < 4 || argc % 2)
        return 1;
    for (int i = 2; i < argc; i += 2) {
        const uint32_t first = strtoul(argv[i], NULL, 10), count = strtoul(argv[i + 1], NULL, 10);
        if (count == 0 || s_count == RUNS) {
            s_open = false;
            s_count = 0;
            command_printf("core: the file is in too many pieces; copy it to an emptier card\n");
            return 1;
        }
        s_runs[s_count].first = first;
        s_runs[s_count++].count = count;
    }
    return 0;
}

static void show(const char *what, const uint32_t *seen)
{
    if (seen[GOWIN_SEEN - 1])
        command_printf("%s %08x %08x %08x %08x\n", what, (unsigned)seen[0], (unsigned)seen[1],
                       (unsigned)seen[2], (unsigned)seen[3]);
}

int core_command(int argc, char **argv)
{
    if (argc == 1) {
        command_printf("core: %s%s\n", s_last, s_slow ? ", slowly" : "");
        show("at first the FPGA said", s_seen);
        show("the FPGA said", gowin_seen);
        return 0;
    }
    if (!strcmp(argv[1], "begin")) {
        s_count = 0;
        s_open = true;
        return 0;
    }
    if (!strcmp(argv[1], "hold") && argc == 3) {
        s_hold = strtoul(argv[2], NULL, 10);
        return 0;
    }
    if (!strcmp(argv[1], "clear") && argc == 4) {
        gowin_clocks = strtoul(argv[2], NULL, 10);
        gowin_forget = *argv[3] == '1';
        return 0;
    }
    if (!strcmp(argv[1], "add"))
        return add(argc, argv);
    if (!strcmp(argv[1], "go") && s_open) {
        s_open = false;
        return go();
    }
    return 1;
}

bool core_loading(void)
{
    return s_busy;
}

bool core_reload(void)
{
    if (s_busy)
        return false;
    const bool there = gowin_open();
    if (there)
        gowin_reload();
    gowin_close();
    return there;
}
