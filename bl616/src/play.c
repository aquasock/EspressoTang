// SPDX-License-Identifier: GPL-3.0-or-later
#include "play.h"

#include <stdlib.h>
#include <string.h>

#include "card.h"
#include "core.h"
#include "files.h"
#include "frame.h"

#define PROGRAM_MAGIC 0x31505445u // "ETP1"
#define PROGRAM_MOST (16u << 20)
#define LOAD_MAGIC 0x314c4e54u    // "TNL1"
#define GAME_MAGIC 0x31524e54u    // "TNR1", then the game's size, before the game
#define GAME_HEAD 8u
#define ACK 0x06
#define NAK 0x15
#define BLOCK 8192u
#define TRIES 5

#define START_MS 5000   // until the boot ROM waits for a program, once a second
#define ANSWER_MS 2000
#define CHECK_MS 20000  // it reads all of it back; far more than it takes
#define ASK_MS 5000     // from there until the player asks for its game
#define LINK_MS 15000   // and from there to its first frame's
// In link mode the core itself sends a frame every half second at least, even
// if its processor has stopped.
#define GONE_MS 2000
#define PRESS_MS 40     // how often a button is said to be held; it is let go after 250
#define RESUME_MS 5000  // for the player to load the state

static volatile bool s_playing;
static head_t s_program;
static uint32_t s_game_size, s_game_crc;
static bool s_resume;

// From the card, for the player, until it has them.
static kept_t s_give[KEPT];
static kept_t s_kept[KEPT];

// How the player's own defaults read, its HostSettings: which button of the pad
// is which of the NES's for both pads, the picture's shape and palette, the
// volume, and whether it is mute.
static const uint8_t s_defaults[20] = {
    0, 1, 6, 7, 2, 3, 4, 5, 0, 1, 6, 7, 2, 3, 4, 5, 0, 0, 100, 0,
};
static uint8_t s_settings[sizeof(s_defaults)];

bool play_settings(const char *hex)
{
    if (!hex) {
        memcpy(s_settings, s_defaults, sizeof(s_settings));
        return true;
    }
    if (strlen(hex) != 2 * sizeof(s_settings) || strspn(hex, "0123456789abcdef") != 2 * sizeof(s_settings))
        return false;
    for (unsigned i = 0; i < sizeof(s_settings); i++)
        s_settings[i] = strtoul((char[]){ hex[2 * i], hex[2 * i + 1], 0 }, NULL, 16);
    return true;
}

bool playing(void)
{
    return s_playing;
}

const kept_t *play_kept(unsigned which)
{
    return &s_kept[which];
}

static void drop(kept_t *kept)
{
    free(kept->data);
    *kept = (kept_t){ 0 };
}

void play_forget(void)
{
    for (unsigned i = 0; i < KEPT; i++)
        drop(&s_kept[i]);
}

static void put(uint8_t *to, uint32_t word)
{
    for (int i = 0; i < 4; i++)
        to[i] = word >> 8 * i;
}

// ---- What is sent: a program, a game behind its own head, or what is in memory.

typedef struct {
    place_t at;
    const uint8_t *part; // of the file, or all there is
    uint8_t *to;        // where a part goes, NULL if there are no more
    uint32_t have, used;
    uint32_t head;      // of `first`, still to come
    uint8_t first[GAME_HEAD];
} source_t;

static bool source_take(source_t *s, uint8_t *to, uint32_t len)
{
    for (; s->head && len; len--)
        *to++ = s->first[GAME_HEAD - s->head--];
    while (len) {
        if (s->used == s->have) {
            s->used = 0;
            s->have = s->to ? SECTOR_SIZE * file_next(&s->at, s->to, PART) : 0;
            if (s->have == 0)
                return false;
        }
        const uint32_t left = s->have - s->used, n = left < len ? left : len;
        memcpy(to, s->part + s->used, n);
        s->used += n;
        to += n;
        len -= n;
    }
    return true;
}

static bool program_open(source_t *s, uint8_t *part, head_t *head)
{
    *s = (source_t){ .at = { .file = FILE_PROGRAM }, .part = part, .to = part };
    return file_head(&s->at, part, PROGRAM_MAGIC, head);
}

static void game_open(source_t *s, uint8_t *part)
{
    *s = (source_t){ .at = { .file = FILE_GAME }, .part = part, .to = part, .head = GAME_HEAD };
    put(s->first, GAME_MAGIC);
    put(s->first + 4, s_game_size);
}

static bool sum(source_t *s, uint32_t size, uint32_t *crc)
{
    uint8_t some[256];
    *crc = 0;
    for (uint32_t left = size; left;) {
        const uint32_t n = left < sizeof(some) ? left : sizeof(some);
        if (!source_take(s, some, n))
            return false;
        *crc = crc32_update(*crc, some, n);
        left -= n;
        if (s->used == s->have)
            core_wait(0);
    }
    return true;
}

static const char *give_load(kept_t *give, unsigned file, uint8_t *part, uint32_t size)
{
    drop(give);
    if (size == 0)
        return NULL;
    if (size > PLAY_SAVE_MOST || !(give->data = play_memory(size)))
        return "the save on the card is too large";
    source_t s = { .at = { .file = file }, .part = part, .to = part };
    if (!source_take(&s, give->data, size))
        return "the save cannot be read";
    give->size = size;
    give->crc = crc32_update(0, give->data, size);
    return NULL;
}

const char *play_check(uint8_t *part, const uint32_t *sizes, bool resume)
{
    s_resume = resume;
    const uint32_t game_size = sizes[FILE_GAME];
    source_t s;
    uint32_t crc;
    if (!program_open(&s, part, &s_program) || s_program.size == 0 || s_program.size > PROGRAM_MOST)
        return "the player's file is not one";
    if (!sum(&s, s_program.size, &crc))
        return "the player cannot be read, or is cut short";
    if (crc != s_program.crc)
        return "the player's file is damaged";
    if (game_size == 0 || game_size > PLAY_GAME_MOST)
        return "the game is empty or too large";
    s_game_size = game_size;
    game_open(&s, part);
    if (!sum(&s, GAME_HEAD + game_size, &s_game_crc))
        return "the game cannot be read";
    play_forget();
    const char *wrong = give_load(&s_give[KEPT_BATTERY], FILE_BATTERY, part, sizes[FILE_BATTERY]);
    return wrong ? wrong : give_load(&s_give[KEPT_STATE], FILE_STATE, part, sizes[FILE_STATE]);
}

// ---- What the player saves. It counts only when all of it is there.

static struct {
    kept_t kept;        // what is arriving
    unsigned which;
    uint32_t have;
    bool hex, failed;   // in lines of digits, or as it is
} s_saving;

static void saving_stop(void)
{
    drop(&s_saving.kept);
    s_saving.which = KEPT;
}

// "SIZE CRC", and " BLANK" for a battery nothing was written to.
static void saving_start(unsigned which, const char *counts)
{
    saving_stop();
    char *end;
    const uint32_t size = strtoul(counts, &end, 10), crc = strtoul(end, &end, 16);
    s_saving.which = which;
    s_saving.hex = which == KEPT_BATTERY;
    s_saving.have = 0;
    s_saving.kept.size = size;
    s_saving.kept.crc = crc;
    // Without room its bytes still have to be let go by.
    s_saving.failed = size == 0 || size > PLAY_SAVE_MOST || strstr(end, "BLANK") ||
                      !(s_saving.kept.data = play_memory(size));
}

static void saving_byte(uint8_t byte)
{
    if (!s_saving.failed && s_saving.have < s_saving.kept.size)
        s_saving.kept.data[s_saving.have] = byte;
    s_saving.have++;
}

static void saving_end(void)
{
    if (!s_saving.failed && s_saving.have == s_saving.kept.size &&
        crc32_update(0, s_saving.kept.data, s_saving.kept.size) == s_saving.kept.crc) {
        drop(&s_kept[s_saving.which]);
        s_kept[s_saving.which] = s_saving.kept;
        s_saving.kept.data = NULL;
    } else if (!s_saving.failed) {
        play_say("a save has not arrived whole");
    }
    saving_stop();
}

static int digit(char c)
{
    return c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}

static void saving_line(const char *line)
{
    for (; line[0] && digit(line[0]) >= 0 && digit(line[1]) >= 0; line += 2)
        saving_byte(digit(line[0]) << 4 | digit(line[1]));
}

// ---- What TinyNES says: lines, and in link mode frames with lines in them.

static struct {
    char line[128];
    size_t len;
    uint8_t head[4];    // of a frame: 0xaa, two bytes of length, the type
    unsigned head_len;
    uint32_t left;      // of its payload
    uint32_t frame_ms;  // when the last whole one arrived
    uint8_t bytes[256]; // read, and not looked at yet
    size_t have, at;
} s_heard;

// Whether that was the end of a line, which is then in s_heard.line.
static bool hear_line(uint8_t byte)
{
    if (byte == '\n') {
        s_heard.line[s_heard.len] = '\0';
        s_heard.len = 0;
        return true;
    }
    // A line too long for this is none of those looked for.
    if (byte >= ' ' && byte < 0x7f && s_heard.len < sizeof(s_heard.line) - 1)
        s_heard.line[s_heard.len++] = byte;
    return false;
}

// The player's text, with what it saves in it.
static bool hear_text(uint8_t byte)
{
    if (s_saving.which != KEPT && !s_saving.hex) {
        saving_byte(byte);
        if (s_saving.have >= s_saving.kept.size)
            saving_end();
        return false;
    }
    if (!hear_line(byte))
        return false;
    static const char battery[] = "TinyNES NVRAM SAVE ", state[] = "TinyNES STATE DATA ";
    if (!strncmp(s_heard.line, battery, sizeof(battery) - 1))
        saving_start(KEPT_BATTERY, s_heard.line + sizeof(battery) - 1);
    else if (!strncmp(s_heard.line, state, sizeof(state) - 1))
        saving_start(KEPT_STATE, s_heard.line + sizeof(state) - 1);
    else if (s_saving.which != KEPT && !strncmp(s_heard.line, "TinyNES NVRAM DONE", 18))
        saving_end();
    else if (s_saving.which != KEPT)
        saving_line(s_heard.line);
    return true;
}

// The kinds the core sends, and no longer than it makes them: noise at the wrong
// speed must not pass for a frame.
static bool frame_likely(unsigned type, unsigned len)
{
    switch (type) {
    case 0x03: return len == 9;
    case 0x21: return len == 7;
    case 0x20: return len >= 2 && len <= 129;
    }
    return false;
}

// Whether that was the end of a line. Outside of frames there is the boot ROM's
// text, and the player's until it says LINK.
static bool hear_byte(uint8_t byte)
{
    if (s_heard.left) {
        if (--s_heard.left == 0)
            s_heard.frame_ms = play_ms();
        return s_heard.head[3] == 0x20 && hear_text(byte);
    }
    if (s_heard.head_len == 0 && byte != 0xaa)
        return hear_line(byte);
    s_heard.head[s_heard.head_len++] = byte;
    if (s_heard.head_len < sizeof(s_heard.head))
        return false;
    s_heard.head_len = 0;
    const unsigned len = s_heard.head[1] << 8 | s_heard.head[2];
    if (frame_likely(byte, len))
        s_heard.left = len - 1;
    return false;
}

// The next byte, or -1 if none is there now.
static int hear(void)
{
    if (s_heard.at == s_heard.have) {
        s_heard.at = 0;
        s_heard.have = play_read(s_heard.bytes, sizeof(s_heard.bytes));
        if (s_heard.have == 0)
            return -1;
    }
    return s_heard.bytes[s_heard.at++];
}

typedef enum { HEARD, TIMEOUT, SILENT } heard_t;

// Until a line with `what`, or, if `other` is not NULL, with that. With `gone`,
// until no frames have come for that long.
static heard_t wait_line(const char *what, const char *other, uint32_t ms, uint32_t gone)
{
    const uint32_t start = play_ms();
    s_heard.frame_ms = start;
    for (;;) {
        for (int byte; (byte = hear()) >= 0;) {
            if (!hear_byte(byte))
                continue;
            if (!strstr(s_heard.line, "TinyNES") && !strstr(s_heard.line, "BAD"))
                continue;
            play_say(s_heard.line);
            if (strstr(s_heard.line, what) || (other && strstr(s_heard.line, other)))
                return HEARD;
        }
        const uint32_t now = play_ms();
        if (ms && now - start > ms)
            return TIMEOUT;
        if (gone && now - s_heard.frame_ms > gone)
            return SILENT;
        core_wait(1);
    }
}

// ---- The load protocol.

// 0 for ACK, NAK, or -1 for neither.
static int reply(uint32_t ms)
{
    const uint32_t start = play_ms();
    bool refused = false;
    do {
        for (int byte; (byte = hear()) >= 0;) {
            if (refused)
                return NAK; // and this was why
            if (byte == ACK)
                return 0;
            refused = byte == NAK;
            if (!refused)
                hear_line(byte);
        }
        core_wait(1);
    } while (play_ms() - start <= ms);
    return -1;
}

static const char *send(source_t *s, uint32_t address, uint32_t size, uint32_t crc)
{
    static uint8_t block[BLOCK + 4];
    put(block, LOAD_MAGIC);
    put(block + 4, address);
    put(block + 8, size);
    put(block + 12, address); // where a program starts
    put(block + 16, crc);
    put(block + 20, crc32_update(0, block, 20));
    play_write(block, 24);
    if (reply(ANSWER_MS))
        return "TinyNES does not take it";
    for (uint32_t left = size; left;) {
        const uint32_t n = left < BLOCK ? left : BLOCK;
        if (!source_take(s, block, n))
            return "the card cannot be read";
        put(block + n, crc32_update(0, block, n));
        for (int attempt = 0;; attempt++) {
            play_write(block, n + 4);
            const int answer = reply(ANSWER_MS);
            if (answer == 0)
                break;
            if (answer != NAK || attempt == TRIES)
                return "the link to TinyNES fails";
        }
        left -= n;
    }
    return reply(CHECK_MS) ? "TinyNES has not got it whole" : NULL;
}

// What the line in s_heard asks for, if it is there and as large.
static const char *give(void)
{
    static const struct {
        const char *what;
        unsigned which;
    } asked[] = { { "NVRAM WANT ", KEPT_BATTERY }, { "STATE WANT ", KEPT_STATE }, { "SETTINGS WANT ", KEPT } };
    for (unsigned i = 0; i < 3; i++) {
        const char *at = strstr(s_heard.line, asked[i].what);
        if (!at)
            continue;
        const unsigned which = asked[i].which;
        char *end;
        const uint32_t address = strtoul(at + strlen(asked[i].what), &end, 16), room = strtoul(end, NULL, 16);
        source_t s = { .part = s_settings, .have = sizeof(s_settings) };
        uint32_t crc = crc32_update(0, s_settings, sizeof(s_settings));
        if (which < KEPT) {
            s.part = s_give[which].data;
            s.have = s_give[which].size;
            crc = s_give[which].crc;
        }
        if (s.have == 0)
            return NULL;
        if (s.have != room) {
            // It would begin without its save, and end with another in its place.
            return which == KEPT_BATTERY ? "the save on the card is not this game's" : NULL;
        }
        const char *wrong = send(&s, address, room, crc);
        if (which < KEPT)
            drop(&s_give[which]);
        return wrong;
    }
    return NULL;
}

// The player has the card's state but loads it only for HOME and R. Its core takes
// a Bluetooth pad's buttons from here, as TinyTang sends them, so they are pressed
// until the player says what came of it.
static bool resume(void)
{
    static const uint8_t held[] = { 0xaa, 0, 5, 0x09, 0x18, 0, 0, 0 }, none[] = { 0xaa, 0, 5, 0x09, 0, 0, 0, 0 };
    const uint32_t start = play_ms();
    bool answered = false;
    while (!answered && play_ms() - start < RESUME_MS) {
        play_write(held, sizeof(held));
        answered = wait_line("NES STATE LOAD ", NULL, PRESS_MS, 0) == HEARD;
    }
    play_write(none, sizeof(none));
    return answered && strstr(s_heard.line, "LOAD OK");
}

static const char *start(uint8_t *part, bool *gone)
{
    static const char want[] = "TinyNES WANT ";
    source_t s;
    head_t head;
    if (wait_line("TinyNES LOAD", NULL, START_MS, 0) != HEARD)
        return "TinyNES has not started";
    if (!card_take())
        return "the card does not answer";
    if (!program_open(&s, part, &head))
        return "the player cannot be read";
    const char *wrong = send(&s, s_program.about, s_program.size, s_program.crc);
    if (wrong)
        return wrong;
    if (wait_line(want, "TinyNES LOAD", ASK_MS, 0) != HEARD || !strstr(s_heard.line, want))
        return "the player has not asked for a game";
    const char *numbers = strstr(s_heard.line, want) + sizeof(want) - 1;
    char *room;
    const uint32_t address = strtoul(numbers, &room, 16);
    if (strtoul(room, NULL, 16) < GAME_HEAD + s_game_size)
        return "the game is too large for the player";
    game_open(&s, part);
    wrong = send(&s, address, GAME_HEAD + s_game_size, s_game_crc);
    // After RECONFIG, EspressoOS needs the card.
    card_give();
    if (wrong)
        return wrong;
    // It asks for what there may be, and goes on after a second without it.
    for (;;) {
        if (wait_line(" WANT ", "TinyNES L", LINK_MS, 0) != HEARD || strstr(s_heard.line, "TinyNES LOAD"))
            return "the player does not take the game";
        if (strstr(s_heard.line, "TinyNES LINK"))
            break;
        wrong = give();
        if (wrong)
            return wrong;
    }
    const bool resumed = !s_resume || resume();
    // The player ends in its boot ROM.
    *gone = wait_line("TinyNES LOAD", NULL, 0, GONE_MS) == SILENT;
    return resumed ? NULL : "the save state could not be resumed";
}

const char *play_run(uint8_t *part, bool *flash)
{
    bool gone = false;
    memset(&s_heard, 0, sizeof(s_heard));
    s_playing = true;
    play_uart(true);
    saving_stop();
    const char *wrong = start(part, &gone);
    saving_stop();
    for (unsigned i = 0; i < KEPT; i++)
        drop(&s_give[i]);
    card_give();
    play_uart(false);
    s_playing = false;
    *flash = !gone;
    return wrong;
}
