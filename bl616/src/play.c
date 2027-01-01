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

// TinySNES's frames, as its fpga/snes/src/iosys/iosys_bl616.v takes them.
#define FRAME_PADS 0x03     // from it: two words; the first's highest bit is HOME and -
#define FRAME_HOLD 0x06     // in reset, to be loaded, or not
#define FRAME_GAME 0x07
#define FRAME_DESK 0x08     // TinyTang's, over the picture, or not
#define FRAME_SAVE 0x18     // to the cartridge's memory: three bytes of address, and the data
#define FRAME_SAVED 0x19    // from it: the address and how many; then the data and a sum
#define FRAME_MAP 0x1a
#define FRAME_PICTURE 0x1b
#define FRAME_VOLUME 0x1c
#define FRAME_DATA 1024u
#define SAVE_DATA 250u
#define HOLD_MS 50          // until it is in reset
#define DRAIN_MS 500        // until the last of the game is in its memory
#define SAVED_MS 200        // for an answer
#define CHOSEN 10           // the settings: play.h

// EspressoN64's core, as its study/rdp/n64_sys.v has it: text, at EspressoOS's speed.
#define N64_MAGIC 0x5234364eu // "N64R", how many bytes follow and their sum: the game's file starts so
#define N64_HEAD 12u
#define N64_ASK_MS 500      // it says something only when asked
#define N64_CHECK_MS 2000   // until it has its game's sum; half a second of silence is a wrong one
#define N64_SAID_MS 100     // for the rest of a line; EspressoOS wants the card soon
#define N64_TRIES 2

static volatile bool s_playing;
static head_t s_program;
static uint32_t s_game_size, s_game_crc;
static bool s_resume, s_player, s_n64;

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

static uint32_t word(const uint8_t *from)
{
    return from[0] | from[1] << 8 | from[2] << 16 | (uint32_t)from[3] << 24;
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

static uint8_t *s_room; // for the battery save, had before the game so that there is one after it

static const char *whole_check(uint8_t *part, const uint32_t *sizes)
{
    source_t s;
    s_game_size = sizes[FILE_GAME];
    uint8_t head[N64_HEAD];
    file_open(&s, FILE_GAME, part);
    if (s_game_size > N64_HEAD && source_take(&s, head, N64_HEAD) && word(head) == N64_MAGIC) {
        s_n64 = true;
        if (s_game_size > PLAY_N64_MOST || word(head + 4) != s_game_size - N64_HEAD)
            return "the game's file is not whole";
        // `n64` has read it back, and the core sums what it gets.
        play_forget();
        return NULL;
    }
    if (s_game_size == 0 || s_game_size > PLAY_WHOLE_MOST)
        return "the game is empty or too large";
    if (s_settings_size != CHOSEN)
        return "it is not known how the game is to be played";
    // The game's own sum is not sent: only whether the card has all of it counts.
    file_open(&s, FILE_GAME, part);
    if (!sum(&s, s_game_size, &s_game_crc))
        return "the game cannot be read";
    play_forget();
    const uint32_t save = s_settings[CHOSEN - 1] << 10;
    s_give_size[KEPT_BATTERY] = sizes[FILE_BATTERY];
    if (sizes[FILE_BATTERY] && sizes[FILE_BATTERY] != save)
        return "the save on the card is not this game's";
    file_open(&s, FILE_BATTERY, part);
    if (!sum(&s, sizes[FILE_BATTERY], &s_give_crc[KEPT_BATTERY]))
        return "the save cannot be read";
    free(s_room);
    s_room = save ? play_memory(save) : NULL;
    return save && !s_room ? "there is no memory for the battery save" : NULL;
}

const char *play_check(uint8_t *part, const uint32_t *sizes, bool resume, bool player)
{
    s_resume = resume;
    s_player = player;
    s_n64 = false;
    const uint32_t game_size = sizes[FILE_GAME];
    source_t s;
    uint32_t crc;
    if (!player)
        return whole_check(part, sizes);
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

// ---- A core that is the whole console.

static void frame(unsigned type, const void *data, unsigned len)
{
    const uint8_t head[] = { 0xaa, (len + 1) >> 8, len + 1, type };
    play_write(head, sizeof(head));
    play_write(data, len);
}

// The type of the frame that ends here, with what is in it in s_reply, or 0.
static uint8_t s_reply[SAVE_DATA + 2];
static unsigned s_reply_len;

static unsigned hear_frame(void)
{
    for (int byte; (byte = hear()) >= 0;) {
        if (s_heard.left) {
            s_reply[s_reply_len++] = byte;
            if (--s_heard.left)
                continue;
            s_heard.frame_ms = play_ms();
            return s_heard.head[3];
        }
        if (s_heard.head_len == 0 && byte != 0xaa)
            continue;
        s_heard.head[s_heard.head_len++] = byte;
        if (s_heard.head_len < sizeof(s_heard.head))
            continue;
        s_heard.head_len = 0;
        s_reply_len = 0;
        const unsigned len = (s_heard.head[1] << 8 | s_heard.head[2]) - 1u;
        if (byte == FRAME_PADS ? len == 4 : byte == 0x21 ? len == 6 : byte == FRAME_SAVED && len > 2 && len <= sizeof(s_reply))
            s_heard.left = len;
    }
    return 0;
}

static bool wait_frame(unsigned type, uint32_t ms)
{
    const uint32_t start = play_ms();
    do {
        for (unsigned got; (got = hear_frame());)
            if (got == type)
                return true;
        core_wait(1);
    } while (play_ms() - start <= ms);
    return false;
}

static void hold_core(bool held)
{
    frame(FRAME_HOLD, &(uint8_t){ held }, 1);
    core_wait(HOLD_MS);
}

// All that the cartridge's battery keeps, to s_room. The core answers only while it is held.
static bool read_save(uint32_t size)
{
    for (uint32_t at = 0; at < size;) {
        const unsigned n = size - at < SAVE_DATA ? size - at : SAVE_DATA;
        const uint8_t ask[] = { at >> 16, at >> 8, at, n };
        for (int attempt = 0;; attempt++) {
            if (attempt == TRIES)
                return false;
            if (attempt) {
                // An answer that is only late must not pass for the next one's.
                core_wait(SAVED_MS);
                while (hear_frame())
                    ;
            }
            frame(FRAME_SAVED, ask, sizeof(ask));
            if (!wait_frame(FRAME_SAVED, SAVED_MS) || s_reply_len != n + 2)
                continue;
            uint16_t crc = 0xffff;
            for (int i = -1; i < (int)n; i++) {
                crc ^= (i < 0 ? FRAME_SAVED : s_reply[i]) << 8;
                for (int bit = 0; bit < 8; bit++)
                    crc = crc << 1 ^ (crc & 0x8000 ? 0x1021 : 0);
            }
            if (crc == (s_reply[n] << 8 | s_reply[n + 1]))
                break;
        }
        memcpy(s_room + at, s_reply, n);
        at += n;
    }
    return true;
}

// The card's save, or as a new cartridge's memory is; read back, as the frames have no sum.
static const char *write_save(uint8_t *part, uint32_t size)
{
    uint8_t data[3 + SAVE_DATA];
    for (int attempt = 0; attempt < TRIES; attempt++) {
        source_t s;
        uint32_t crc = 0;
        file_open(&s, FILE_BATTERY, part);
        for (uint32_t at = 0; at < size;) {
            const unsigned n = size - at < SAVE_DATA ? size - at : SAVE_DATA;
            data[0] = at >> 16;
            data[1] = at >> 8;
            data[2] = at;
            if (!s_give_size[KEPT_BATTERY])
                memset(data + 3, 0xff, n);
            else if (!source_take(&s, data + 3, n))
                return "the save cannot be read";
            crc = crc32_update(crc, data + 3, n);
            frame(FRAME_SAVE, data, 3 + n);
            at += n;
        }
        if (read_save(size) && crc32_update(0, s_room, size) == crc) {
            s_give_crc[KEPT_BATTERY] = crc;
            return NULL;
        }
    }
    return "the core has not got the save whole";
}

static const char *whole_start(uint8_t *part, bool *gone)
{
    static uint8_t some[FRAME_DATA];
    const uint32_t save = s_settings[CHOSEN - 1] << 10;
    source_t s;
    if (!wait_frame(FRAME_PADS, START_MS))
        return "the core has not started";
    if (!card_take())
        return "the card does not answer";
    play_say("TinySNES is given the game");
    frame(FRAME_MAP, s_settings, 6);
    frame(FRAME_PICTURE, s_settings + 6, 1);
    frame(FRAME_VOLUME, s_settings + 7, 2);
    frame(FRAME_DESK, "", 1);
    hold_core(true);
    file_open(&s, FILE_GAME, part);
    for (uint32_t left = s_game_size; left;) {
        const uint32_t n = left < sizeof(some) ? left : sizeof(some);
        if (!source_take(&s, some, n))
            return "the card cannot be read";
        frame(FRAME_GAME, some, n);
        left -= n;
        core_wait(0);
    }
    core_wait(DRAIN_MS);
    if (save) {
        const char *wrong = write_save(part, save);
        if (wrong)
            return wrong;
    }
    // After RECONFIG, EspressoOS needs the card.
    card_give();
    hold_core(false);
    frame(FRAME_DESK, "", 1);
    play_say("TinySNES runs");
    s_heard.frame_ms = play_ms();
    for (;;) {
        for (unsigned type; (type = hear_frame());) {
            if (type != FRAME_PADS || !(s_reply[0] & 0x80))
                continue;
            play_say("TinySNES is left");
            hold_core(true);
            if (!save)
                return NULL;
            if (!read_save(save))
                return "the battery save could not be read";
            // One that is as it was is not news.
            const uint32_t crc = crc32_update(0, s_room, save);
            if (crc != s_give_crc[KEPT_BATTERY]) {
                s_kept[KEPT_BATTERY] = (kept_t){ s_room, save, crc };
                s_room = NULL;
            }
            return NULL;
        }
        if (play_ms() - s_heard.frame_ms > GONE_MS) {
            *gone = true;
            return NULL;
        }
        core_wait(1);
    }
}

// ---- EspressoN64's core, the whole console too. It keeps nothing, and cannot be asked to stop:
// RECONFIG ends the game.

// Until it says one of two lines, NULL for none: 0 or 1 for which, -1 for neither.
static int n64_says(const char *one, const char *other, uint32_t ms)
{
    const uint32_t start = play_ms();
    do {
        for (int byte; (byte = hear()) >= 0;) {
            if (!hear_line(byte))
                continue;
            if (strstr(s_heard.line, one))
                return 0;
            if (other && strstr(s_heard.line, other))
                return 1;
        }
        core_wait(1);
    } while (play_ms() - start <= ms);
    return -1;
}

// NULL and not `gone` if it has all of the game and runs it.
static const char *n64_give(uint8_t *part, bool *gone)
{
    static uint8_t some[FRAME_DATA];
    for (int attempt = 0; attempt < N64_TRIES; attempt++) {
        source_t s;
        file_open(&s, FILE_GAME, part);
        // It says twice a second that it waits, and nothing once it gets a game.
        if (n64_says("N64 ready", NULL, START_MS))
            return attempt ? "the core does not wait for the game again" : "the core has not started";
        bool stopped = false;
        for (uint32_t left = s_game_size; left && !stopped;) {
            const uint32_t n = left < sizeof(some) ? left : sizeof(some);
            if (!source_take(&s, some, n))
                return "the card cannot be read";
            play_write(some, n);
            left -= n;
            core_wait(0);
            // Who speaks now is the core, which has missed something, or after RECONFIG
            // EspressoOS, to which the rest would be what somebody types.
            stopped = left && hear() >= 0;
        }
        const int got = n64_says("64 rom bad", "N64 rom ok", stopped ? N64_SAID_MS : N64_CHECK_MS);
        if (got == 1 && !stopped)
            return NULL;
        if (got < 0) {
            *gone = stopped;
            return stopped ? NULL : "the core does not answer";
        }
    }
    return "the core has not got the game whole";
}

static const char *n64_start(uint8_t *part, bool *gone)
{
    static const char answer[] = "N64ST";
    if (!card_take())
        return "the card does not answer";
    play_say("EspressoN64 is given the game");
    const char *wrong = n64_give(part, gone);
    // After RECONFIG, EspressoOS needs the card.
    card_give();
    if (wrong || *gone)
        return wrong;
    play_say("EspressoN64 runs");
    uint32_t heard = play_ms(), asked = heard;
    unsigned match = 0; // of the answer; a game may say something too, without an end of a line
    for (;;) {
        for (int byte; (byte = hear()) >= 0;) {
            match = byte == answer[match] ? match + 1 : byte == answer[0];
            if (match == sizeof(answer) - 1) {
                match = 0;
                heard = play_ms();
            }
        }
        const uint32_t now = play_ms();
        if (now - heard > GONE_MS) {
            *gone = true;
            return NULL;
        }
        if (now - asked >= N64_ASK_MS) {
            asked = now;
            play_write("?", 1);
        }
        core_wait(1);
    }
}

const char *play_run(uint8_t *part, bool *flash)
{
    bool gone = false;
    memset(&s_heard, 0, sizeof(s_heard));
    s_playing = true;
    play_uart(!s_n64);
    saving_stop();
    memset(s_lost, 0, sizeof(s_lost));
    const char *wrong = s_player ? start(part, &gone) : s_n64 ? n64_start(part, &gone) : whole_start(part, &gone);
    free(s_room);
    s_room = NULL;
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
