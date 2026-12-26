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

static volatile bool s_playing;
static head_t s_program;
static uint32_t s_game_size, s_game_crc;

bool playing(void)
{
    return s_playing;
}

static void put(uint8_t *to, uint32_t word)
{
    for (int i = 0; i < 4; i++)
        to[i] = word >> 8 * i;
}

// ---- What is sent: a program, or a game behind its own head.

typedef struct {
    place_t at;
    uint8_t *part;      // of the file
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
            s->have = SECTOR_SIZE * file_next(&s->at, s->part, PART);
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
    *s = (source_t){ .at = { .file = FILE_PROGRAM }, .part = part };
    return file_head(&s->at, part, PROGRAM_MAGIC, head);
}

static void game_open(source_t *s, uint8_t *part)
{
    *s = (source_t){ .at = { .file = FILE_GAME }, .part = part, .head = GAME_HEAD };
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

const char *play_check(uint8_t *part, uint32_t game_size)
{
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
    return NULL;
}

// ---- What TinyNES says: lines, and in link mode frames with lines in them.

static struct {
    char line[128];
    size_t len;
    uint8_t head[4];    // of a frame: 0xaa, two bytes of length, the type
    unsigned head_len;
    uint32_t skip;      // of its payload
    uint32_t frame_ms;  // when the last whole one arrived
    uint8_t bytes[256]; // read, and not looked at yet
    size_t have, at;
} s_heard;

static void hear_line(uint8_t byte)
{
    if (byte == '\n') {
        s_heard.line[s_heard.len] = '\0';
        s_heard.len = 0;
    } else if (byte >= ' ' && byte < 0x7f) {
        // A line too long for this is none of those looked for.
        if (s_heard.len < sizeof(s_heard.line) - 1)
            s_heard.line[s_heard.len++] = byte;
    }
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

static void hear_frame(uint8_t byte)
{
    if (s_heard.skip) {
        if (--s_heard.skip == 0)
            s_heard.frame_ms = play_ms();
        return;
    }
    if (s_heard.head_len == 0 && byte != 0xaa)
        return;
    s_heard.head[s_heard.head_len++] = byte;
    if (s_heard.head_len < sizeof(s_heard.head))
        return;
    s_heard.head_len = 0;
    const unsigned len = s_heard.head[1] << 8 | s_heard.head[2];
    if (!frame_likely(byte, len))
        return;
    s_heard.skip = len - 1;
    // What other frames left in the line is no text.
    if (byte == 0x20)
        s_heard.len = 0;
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
            hear_line(byte);
            hear_frame(byte);
            if (byte != '\n')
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
    if (wait_line("TinyNES LINK", "TinyNES LOAD", LINK_MS, 0) != HEARD || !strstr(s_heard.line, "LINK"))
        return "the player does not take the game";
    // The player ends in its boot ROM.
    *gone = wait_line("TinyNES LOAD", NULL, 0, GONE_MS) == SILENT;
    return NULL;
}

const char *play_run(uint8_t *part, bool *flash)
{
    bool gone = false;
    memset(&s_heard, 0, sizeof(s_heard));
    s_playing = true;
    play_uart(true);
    const char *wrong = start(part, &gone);
    card_give();
    play_uart(false);
    s_playing = false;
    *flash = !gone;
    return wrong;
}
