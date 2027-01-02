// SPDX-License-Identifier: GPL-3.0-or-later
#include "core.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "bridge.h"
#include "card.h"
#include "files.h"
#include "frame.h"
#include "gowin.h"
#include "play.h"

#define MAGIC 0x31435445u // "ETC1"
#define LEAST 1024u
#define MOST (16u << 20)

#define RUNS 64 // of one file
#define GOODBYE_MS 500

// How long each clock of the FPGA's is made, first and then for a second try.
#define HOLD 2
#define HOLD_SAFE 16

static struct {
    struct {
        uint32_t first, count;
    } runs[RUNS];
    unsigned count;
} s_files[FILES];
static unsigned s_file; // the one whose places are being said
static uint32_t s_sizes[FILES], s_tag;
static bool s_resume; // the state, as soon as the game runs
static bool s_open;
static volatile bool s_busy;
static bool s_slow;
static unsigned s_hold = HOLD;
static uint32_t s_seen[GOWIN_SEEN]; // of a first attempt that failed
static const char *s_last = "none has been loaded since power-up", *s_wrong;

uint32_t file_next(place_t *at, uint8_t *to, uint32_t most)
{
    const typeof(s_files[0]) *file = &s_files[at->file];
    while (at->run < file->count && at->in_run == file->runs[at->run].count) {
        at->run++;
        at->in_run = 0;
    }
    if (at->run == file->count)
        return 0;
    const uint32_t left = file->runs[at->run].count - at->in_run, n = left < most ? left : most;
    if (!card_read(to, file->runs[at->run].first + at->in_run, n))
        return 0;
    at->in_run += n;
    return n;
}

bool file_run(unsigned file, unsigned run, uint32_t *first, uint32_t *count)
{
    if (run >= s_files[file].count)
        return false;
    *first = s_files[file].runs[run].first;
    *count = s_files[file].runs[run].count;
    return true;
}

static uint32_t word(const uint8_t *p)
{
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}

bool file_head(place_t *at, uint8_t *part, uint32_t magic, head_t *head)
{
    if (file_next(at, part, 1) != 1)
        return false;
    *head = (head_t){ word(part + 4), word(part + 8), word(part + 12) };
    return word(part) == magic && crc32_update(0, part, 16) == word(part + 16);
}

// All of the core's bytes, to the FPGA too if `send`. NULL if they are right.
static const char *pass(uint8_t *part, bool send, unsigned hold)
{
    place_t at = { .file = FILE_CORE };
    head_t head = { 0 };
    const bool good = file_head(&at, part, MAGIC, &head);
    if (at.in_run == 0)
        return "the card cannot be read";
    const uint32_t size = head.size;
    if (!good || size < LEAST || size > MOST)
        return "the file is not a core";
    if (head.about != GOWIN_IDCODE)
        return "the core is for another FPGA";
    uint32_t sum = 0;
    for (uint32_t left = size; left;) {
        const uint32_t sectors = file_next(&at, part, PART);
        if (sectors == 0)
            return "the card cannot be read, or the file is cut short";
        const uint32_t n = left < sectors * SECTOR_SIZE ? left : sectors * SECTOR_SIZE;
        sum = crc32_update(sum, part, n);
        if (send)
            gowin_send(part, n, n == left, hold);
        left -= n;
        core_wait(0);
    }
    return sum == head.crc ? NULL : "the file is damaged";
}

static const char *load(uint8_t *part, bool *gone)
{
    if (!card_take())
        return "the card does not answer";
    const char *wrong = pass(part, false, 0);
    if (!wrong && s_files[FILE_GAME].count)
        wrong = play_check(part, s_sizes, s_resume, s_files[FILE_PROGRAM].count);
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

static void forget(void)
{
    for (unsigned i = 0; i < FILES; i++)
        s_files[i].count = s_sizes[i] = 0;
    s_file = FILE_CORE;
    s_resume = false;
    play_settings(NULL);
}

static int go(void)
{
    if (s_files[FILE_CORE].count == 0 || (s_files[FILE_PROGRAM].count && !s_files[FILE_GAME].count))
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
    uint8_t *part = (uint8_t *)(((uintptr_t)memory + 31) & ~(uintptr_t)31);
    const char *wrong = memory ? load(part, &gone) : "not enough memory";
    card_give();
    if (wrong && gone)
        gowin_reload();
    gowin_close();
    s_last = wrong ? wrong : "the last one was started";
    if (!wrong && s_files[FILE_GAME].count) {
        // A PC may have the FPGA load its flash meanwhile.
        s_busy = false;
        bool flash;
        wrong = play_run(part, &flash);
        s_last = wrong ? wrong : flash ? "the last game was left" : "the last game was cut off";
        if (flash)
            core_reload();
    }
    free(memory);
    s_wrong = wrong;
    if (wrong && !gone) {
        core_say("core: ");
        core_say(wrong);
        core_say("\n");
    }
    forget();
    s_busy = false;
    return wrong != NULL;
}

static int add(int argc, char **argv)
{
    if (!s_open || argc < 4 || argc % 2)
        return 1;
    typeof(s_files[0]) *file = &s_files[s_file];
    for (int i = 2; i < argc; i += 2) {
        const uint32_t first = strtoul(argv[i], NULL, 10), count = strtoul(argv[i + 1], NULL, 10);
        if (count == 0 || file->count == RUNS) {
            s_open = false;
            forget();
            command_printf("core: the file is in too many pieces; copy it to an emptier card\n");
            return 1;
        }
        file->runs[file->count].first = first;
        file->runs[file->count++].count = count;
    }
    return 0;
}

// For `nes --saves` and the others: what went wrong, and what there is to store.
static int kept(int argc, char **argv)
{
    static const char *const names[KEPT] = { "battery", "state", "clock" };
    if (argc == 2) {
        if (s_wrong)
            command_printf("wrong %s\n", s_wrong);
        for (unsigned i = 0; i < KEPT; i++)
            if (play_kept(i)->piece[0])
                command_printf("%s %08x %u %08x\n", names[i], (unsigned)s_tag, (unsigned)play_kept(i)->size,
                               (unsigned)play_kept(i)->crc);
        return 0;
    }
    for (unsigned i = 0; i < KEPT; i++) {
        if (!strcmp(argv[2], names[i]) && play_kept(i)->piece[0]) {
            const kept_t *it = play_kept(i);
            for (uint32_t at = 0; at < it->size; at += PLAY_PIECE)
                command_write(it->piece[at / PLAY_PIECE], it->size - at < PLAY_PIECE ? it->size - at : PLAY_PIECE);
            return 0;
        }
    }
    return 1;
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
        forget();
        s_open = true;
        return 0;
    }
    if (!strcmp(argv[1], "program") && argc == 2 && s_open) {
        s_file = FILE_PROGRAM;
        return 0;
    }
    if (!strcmp(argv[1], "game") && argc == 4 && s_open) {
        s_file = FILE_GAME;
        s_sizes[FILE_GAME] = strtoul(argv[2], NULL, 10);
        s_tag = strtoul(argv[3], NULL, 16);
        return 0;
    }
    if ((!strcmp(argv[1], "battery") || !strcmp(argv[1], "state") || !strcmp(argv[1], "clock")) && argc == 3 && s_open) {
        s_file = *argv[1] == 'b' ? FILE_BATTERY : *argv[1] == 's' ? FILE_STATE : FILE_CLOCK;
        s_sizes[s_file] = strtoul(argv[2], NULL, 10);
        return 0;
    }
    if (!strcmp(argv[1], "resume") && argc == 2 && s_open && s_files[FILE_STATE].count) {
        s_resume = true;
        return 0;
    }
    if (!strcmp(argv[1], "settings") && argc == 3 && s_open)
        return !play_settings(argv[2]);
    if (!strcmp(argv[1], "kept") && argc <= 3)
        return kept(argc, argv);
    if (!strcmp(argv[1], "stored")) {
        play_forget();
        s_wrong = NULL;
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
