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

// In the order of KEPT_: what the card has, for the player.
static const unsigned s_file_of[KEPT] = { FILE_BATTERY, FILE_STATE, FILE_CLOCK };
static uint32_t s_give_size[KEPT], s_give_crc[KEPT];
static kept_t s_kept[KEPT];

// As the player keeps them, its HostSettings. This only hands them on.
static uint8_t s_settings[64];
static uint32_t s_settings_size;

bool play_settings(const char *hex)
{
    s_settings_size = 0;
    if (!hex)
        return true;
    const size_t digits = strlen(hex);
    if (digits == 0 || digits % 2 || digits > 2 * sizeof(s_settings) || strspn(hex, "0123456789abcdef") != digits)
        return false;
    for (; s_settings_size < digits / 2; s_settings_size++)
        s_settings[s_settings_size] = strtoul((char[]){ hex[2 * s_settings_size], hex[2 * s_settings_size + 1], 0 }, NULL, 16);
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

static void file_open(source_t *s, unsigned file, uint8_t *part)
{
    *s = (source_t){ .at = { .file = file }, .part = part, .to = part };
}

static void game_open(source_t *s, uint8_t *part)
{
    file_open(s, FILE_GAME, part);
    s->head = GAME_HEAD;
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
    for (unsigned i = 0; i < KEPT; i++) {
        s_give_size[i] = sizes[s_file_of[i]];
        if (s_give_size[i] > PLAY_SAVE_MOST)
            return "the save on the card is too large";
        file_open(&s, s_file_of[i], part);
        if (!sum(&s, s_give_size[i], &s_give_crc[i]))
            return "the save cannot be read";
    }
    return NULL;
}

// ---- What the player saves. It counts only when all of it is there.

static struct {
    kept_t kept;        // what is arriving
    unsigned which;
    uint32_t have;
    bool hex, failed;   // in lines of digits, or as it is
} s_saving;
static bool s_lost[KEPT]; // for want of memory; nothing newer has come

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
    s_saving.hex = which != KEPT_STATE;
    s_saving.have = 0;
    s_saving.kept.size = size;
    s_saving.kept.crc = crc;
    // Without room its bytes still have to be let go by.
    s_saving.failed = size == 0 || size > PLAY_SAVE_MOST || strstr(end, "BLANK");
    if (s_saving.failed)
        return;
    s_saving.kept.data = play_memory(size);
    if (!s_saving.kept.data) {
        // The last one of its kind, which this one replaces, may be what has the room.
        drop(&s_kept[which]);
        s_saving.kept.data = play_memory(size);
    }
    if (!s_saving.kept.data && which != KEPT_STATE && s_kept[KEPT_STATE].data) {
        drop(&s_kept[KEPT_STATE]);
        s_lost[KEPT_STATE] = true;
        s_saving.kept.data = play_memory(size);
    }
    s_lost[which] = !s_saving.kept.data;
    if (!s_saving.kept.data) {
        s_saving.failed = true;
        play_say("there is no memory for a save");
    }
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

// ---- What the player says: lines, and in link mode frames with lines in them.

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

// What s_heard.line goes on with, behind the player's name and `what`; NULL if it does not.
static const char *said(const char *what)
{
    static const char *const names[] = { "TinyNES ", "TinyGBC " };
    for (unsigned i = 0; i < 2; i++) {
        const char *at = strstr(s_heard.line, names[i]);
        if (at && !strncmp(at + strlen(names[i]), what, strlen(what)))
            return at + strlen(names[i]) + strlen(what);
    }
    return NULL;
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
    const char *counts;
    if ((counts = said("NVRAM SAVE ")))
        saving_start(KEPT_BATTERY, counts);
    else if ((counts = said("RTC SAVE ")))
        saving_start(KEPT_CLOCK, counts);
    else if ((counts = said("STATE DATA ")))
        saving_start(KEPT_STATE, counts);
    else if (s_saving.which != KEPT && (said("NVRAM DONE") || said("RTC DONE")))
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

// Until the player says one of these, up to a NULL. With `gone`, until no frames have
// come for that long.
static heard_t wait_line(const char *const *whats, uint32_t ms, uint32_t gone)
{
    const uint32_t start = play_ms();
    s_heard.frame_ms = start;
    for (;;) {
        for (int byte; (byte = hear()) >= 0;) {
            if (!hear_byte(byte))
                continue;
            if (!said("") && !strstr(s_heard.line, "BAD"))
                continue;
            play_say(s_heard.line);
            for (const char *const *what = whats; *what; what++)
                if (said(*what))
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
        return "the player's core does not take it";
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
                return "the link to the player's core fails";
        }
        left -= n;
    }
    return reply(CHECK_MS) ? "the player's core has not got it whole" : NULL;
}

// What the line in s_heard asks for, if it is there and as large.
static const char *give(uint8_t *part)
{
    static const char *const asked[KEPT + 1] = { "NVRAM WANT ", "STATE WANT ", "RTC WANT ", "SETTINGS WANT " };
    for (unsigned i = 0; i <= KEPT; i++) {
        const char *at = said(asked[i]);
        if (!at)
            continue;
        char *end;
        const uint32_t address = strtoul(at, &end, 16), room = strtoul(end, NULL, 16);
        const uint32_t size = i < KEPT ? s_give_size[i] : s_settings_size;
        if (size == 0)
            return NULL;
        if (size != room) {
            // It would begin without its save, and end with another in its place.
            return i == KEPT_BATTERY ? "the save on the card is not this game's" : NULL;
        }
        source_t s = { .part = s_settings, .have = s_settings_size };
        if (i < KEPT)
            file_open(&s, s_file_of[i], part);
        return send(&s, address, size, i < KEPT ? s_give_crc[i] : crc32_update(0, s_settings, size));
    }
    return NULL;
}

// The player has the card's state but loads it only for HOME and R. Its core takes
// a Bluetooth pad's buttons from here, as TinyTang sends them, so they are pressed
// until the player says what came of it.
static bool resume(void)
{
    static const uint8_t held[] = { 0xaa, 0, 5, 0x09, 0x18, 0, 0, 0 }, none[] = { 0xaa, 0, 5, 0x09, 0, 0, 0, 0 };
    static const char *const answer[] = { "NES STATE LOAD ", "GB STATE LOAD ", NULL };
    const uint32_t start = play_ms();
    bool answered = false;
    while (!answered && play_ms() - start < RESUME_MS) {
        play_write(held, sizeof(held));
        answered = wait_line(answer, PRESS_MS, 0) == HEARD;
    }
    play_write(none, sizeof(none));
    return answered && strstr(s_heard.line, "LOAD OK");
}

static const char *const s_loader[] = { "LOAD", NULL }; // the boot ROM, waiting for a program

static const char *start(uint8_t *part, bool *gone)
{
    static const char *const asks[] = { "WANT ", "SETTINGS WANT ", "LOAD", NULL };
    static const char *const goes[] = { "NVRAM WANT ", "STATE WANT ", "RTC WANT ", "SETTINGS WANT ", "LINK", "LOAD", NULL };
    source_t s;
    head_t head;
    if (wait_line(s_loader, START_MS, 0) != HEARD)
        return "the player's core has not started";
    if (!card_take())
        return "the card does not answer";
    if (!program_open(&s, part, &head))
        return "the player cannot be read";
    const char *wrong = send(&s, s_program.about, s_program.size, s_program.crc);
    if (wrong)
        return wrong;
    // TinyGBC's wants its settings before the game.
    for (;;) {
        if (wait_line(asks, ASK_MS, 0) != HEARD || said("LOAD"))
            return "the player has not asked for a game";
        if (said("WANT "))
            break;
        wrong = give(part);
        if (wrong)
            return wrong;
    }
    char *room;
    const uint32_t address = strtoul(said("WANT "), &room, 16);
    if (strtoul(room, NULL, 16) < GAME_HEAD + s_game_size)
        return "the game is too large for the player";
    game_open(&s, part);
    wrong = send(&s, address, GAME_HEAD + s_game_size, s_game_crc);
    if (wrong)
        return wrong;
    // It asks for what there may be, and goes on after a second without it.
    for (;;) {
        if (wait_line(goes, LINK_MS, 0) != HEARD || said("LOAD"))
            return "the player does not take the game";
        if (said("LINK"))
            break;
        wrong = give(part);
        if (wrong)
            return wrong;
    }
    // After RECONFIG, EspressoOS needs the card.
    card_give();
    const bool resumed = !s_resume || resume();
    // The player ends in its boot ROM.
    *gone = wait_line(s_loader, 0, GONE_MS) == SILENT;
    return resumed ? NULL : "the save state could not be resumed";
}

const char *play_run(uint8_t *part, bool *flash)
{
    bool gone = false;
    memset(&s_heard, 0, sizeof(s_heard));
    s_playing = true;
    play_uart(true);
    saving_stop();
    memset(s_lost, 0, sizeof(s_lost));
    const char *wrong = start(part, &gone);
    saving_stop();
    if (!wrong && (s_lost[KEPT_BATTERY] || s_lost[KEPT_CLOCK]))
        wrong = "there was no memory for the battery save";
    else if (!wrong && s_lost[KEPT_STATE])
        wrong = "there was no memory for the save state";
    card_give();
    play_uart(false);
    s_playing = false;
    *flash = !gone;
    return wrong;
}
