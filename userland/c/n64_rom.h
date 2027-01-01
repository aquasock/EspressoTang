// SPDX-License-Identifier: GPL-2.0-or-later
// A Nintendo 64 game as the BL616 sends it to EspressoN64's core: "N64R", how many bytes follow
// and their sum, and then the cartridge: the game, high byte first as in a .z64, and behind it,
// on the next 64 KB, the program that the core's AE350 runs as the RSP. The core gives every game
// the number that Nintendo's 6102 chip has; for a game that expects another, a starter takes the
// place of its boot code, which goes behind the program. Both are in the file that EspressoN64's
// tools/launcher_file.py makes, and with them what each game saves in. No calls but the C library's for files, and miniz for zips:
// tests/n64 runs it on a PC.
#pragma once
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>

#include "zip.h"

#define N64_HEAD 12
#define N64_MOST (64u << 20)
#define N64_TOO_LARGE "larger than the 64 MB there is room for"
#define N64_PART ZIP_PART       // also what the program is on a multiple of
#define N64_BOOT 0x40           // the cartridge's boot code, and its end
#define N64_BOOTED 0x1000
#define N64_MORE_MOST (512u << 10)
#define N64_NUMBER 0x3b         // of the cartridge: four letters, the last one the country
#define N64_SAVES 3             // for a game that is not in the list, 32 KB of SRAM: none reads what was left in the memory

static struct {
    int fd;
    uint8_t part[N64_PART] __attribute__((aligned(4)));
    uint32_t used, done;        // of the part, and written before it
    uint32_t game;              // the game's size
    uint32_t sum, crc;
    uint8_t order;              // 0, 1 or 3: a byte's place in its word, against a .z64's
    bool failed, wrong;
    uint8_t boot[N64_BOOTED - N64_BOOT];
    bool keep_boot;
    uint8_t saves;              // what it saves in, the core's number for it, 0 for nothing
} n64_out;

static struct {
    uint32_t starter, orig_at, seed_at, program, list;
    uint8_t data[N64_MORE_MOST];
} n64_more;

static void (*n64_progress)(uint32_t done, uint32_t all); // in bytes, now and then

static void n64_put32(uint8_t *to, uint32_t word)
{
    for (int i = 0; i < 4; i++)
        to[i] = word >> 8 * i;
}

static uint32_t n64_up(uint32_t size)
{
    return (size + N64_PART - 1) / N64_PART * N64_PART;
}

// The numbers of the boot codes that are for other chips, by their CRC-32.
static int n64_seed(const uint8_t *boot)
{
    switch (mz_crc32(0, boot, N64_BOOTED - N64_BOOT)) {
    case 0x0b050ee0: return 0x78; // 6103
    case 0x98bc2c86: return 0x91; // 6105
    case 0xacc8580a: return 0x85; // 6106
    }
    return -1; // the 6101 and 6102 have the core's own; others are left as they are
}

// The list has four letters and a byte for each; _ is any country, and behind those that are named.
static uint8_t n64_saves(const uint8_t number[4])
{
    const uint8_t *at = n64_more.data + n64_more.starter + n64_more.program;
    for (uint32_t i = 0; i + 5 <= n64_more.list; i += 5)
        if (!memcmp(at + i, number, 3) && (at[i + 3] == number[3] || at[i + 3] == '_'))
            return at[i + 4];
    return N64_SAVES;
}

// The cartridge's start, which is all in the first part.
static void n64_begin(uint8_t *game)
{
    n64_out.saves = n64_saves(game + N64_NUMBER);
    const int seed = n64_seed(game + N64_BOOT);
    if (seed < 0)
        return;
    memcpy(n64_out.boot, game + N64_BOOT, sizeof n64_out.boot);
    n64_out.keep_boot = true;
    const uint32_t at = 0xb0000000 + n64_up(n64_up(n64_out.game) + n64_more.program);
    uint8_t *starter = game + N64_BOOT;
    memcpy(starter, n64_more.data, n64_more.starter);
    starter[n64_more.orig_at] = at >> 24;
    starter[n64_more.orig_at + 1] = at >> 16;
    starter[n64_more.seed_at] = 0;
    starter[n64_more.seed_at + 1] = seed;
}

static void n64_flush(void)
{
    uint8_t *part = n64_out.part;
    uint32_t from = n64_out.done ? 0 : N64_HEAD;
    if (!n64_out.done) {
        static const uint8_t orders[3][5] = { { 0x80, 0x37, 0x12, 0x40, 0 }, { 0x37, 0x80, 0x40, 0x12, 1 }, { 0x40, 0x12, 0x37, 0x80, 3 } };
        n64_out.wrong = true;
        for (int i = 0; i < 3; i++) {
            if (!memcmp(part + N64_HEAD, orders[i], 4)) {
                n64_out.order = orders[i][4];
                n64_out.wrong = false;
            }
        }
    }
    if (n64_out.wrong)
        return;
    // Only the game's own bytes: what this puts behind it is in order.
    if (n64_out.order) {
        const uint32_t end = N64_HEAD + n64_out.game, left = end > n64_out.done ? end - n64_out.done : 0;
        for (uint32_t i = from; i + 4 <= n64_out.used && i < left; i += 4) {
            uint8_t word[4];
            memcpy(word, part + i, 4);
            for (int k = 0; k < 4; k++)
                part[i + k] = word[k ^ n64_out.order];
        }
    }
    if (!n64_out.done)
        n64_begin(part + N64_HEAD);
    for (uint32_t i = from; i < n64_out.used; i++)
        n64_out.sum += part[i];
    n64_out.crc = mz_crc32(n64_out.crc, part + from, n64_out.used - from);
    for (uint32_t done = 0; !n64_out.failed && done < n64_out.used;) {
        const ssize_t n = write(n64_out.fd, part + done, n64_out.used - done);
        if (n <= 0)
            n64_out.failed = true;
        else
            done += n;
    }
    n64_out.done += n64_out.used;
    n64_out.used = 0;
    if (n64_progress)
        n64_progress(n64_out.done < n64_out.game ? n64_out.done : n64_out.game, n64_out.game);
}

static void n64_put(const uint8_t *data, uint32_t len)
{
    while (len && !n64_out.failed && !n64_out.wrong) {
        const uint32_t room = N64_PART - n64_out.used, n = room < len ? room : len;
        memcpy(n64_out.part + n64_out.used, data, n);
        n64_out.used += n;
        data += n;
        len -= n;
        if (n64_out.used == N64_PART)
            n64_flush();
    }
}

// Zeros, until the cartridge has a multiple of `of` bytes.
static void n64_pad(uint32_t of)
{
    static const uint8_t none[64];
    for (uint32_t left = -(n64_out.done + n64_out.used - N64_HEAD) % of; left;) {
        const uint32_t n = left < sizeof none ? left : sizeof none;
        n64_put(none, n);
        left -= n;
    }
}

static void n64_start(uint32_t size)
{
    n64_out.used = N64_HEAD; // which is written last
    memset(n64_out.part, 0, N64_HEAD);
    n64_out.game = size;
    n64_out.done = n64_out.sum = n64_out.crc = n64_out.order = 0;
    n64_out.failed = n64_out.wrong = n64_out.keep_boot = false;
}

static bool n64_named(const char *name, size_t length)
{
    return length > 4 && (!strncasecmp(name + length - 4, ".z64", 4) || !strncasecmp(name + length - 4, ".n64", 4) ||
                          !strncasecmp(name + length - 4, ".v64", 4));
}

static const char *n64_plain(int from, uint32_t size)
{
    static uint8_t some[N64_PART];
    for (uint32_t at = 0; at < size && !n64_out.failed && !n64_out.wrong;) {
        const uint32_t n = size - at < sizeof some ? size - at : sizeof some;
        if (!zip_read(from, at, some, n))
            return "it cannot be read";
        n64_put(some, n);
        at += n;
    }
    return NULL;
}

// What goes behind each game. False if it is not all there.
static bool n64_support(const char *path)
{
    uint8_t head[36];
    const int fd = open(path, O_RDONLY);
    if (fd < 0)
        return false;
    bool good = zip_read(fd, 0, head, sizeof head) && !memcmp(head, "ETN2", 4) && mz_crc32(0, head, 32) == zip_word(head + 32);
    const uint32_t size = zip_word(head + 4);
    n64_more.starter = zip_word(head + 12);
    n64_more.orig_at = zip_word(head + 16);
    n64_more.seed_at = zip_word(head + 20);
    n64_more.program = zip_word(head + 24);
    n64_more.list = zip_word(head + 28);
    good = good && size <= N64_MORE_MOST && n64_more.starter <= sizeof n64_out.boot && n64_more.program <= size && n64_more.list <= size && n64_more.list % 5 == 0 &&
           n64_more.starter + n64_more.program + n64_more.list == size &&
           n64_more.orig_at + 2 <= n64_more.starter && n64_more.seed_at + 2 <= n64_more.starter &&
           zip_read(fd, sizeof head, n64_more.data, size) && mz_crc32(0, n64_more.data, size) == zip_word(head + 8);
    close(fd);
    return good;
}

static const char *n64_make(int from)
{
    uint8_t start[4] = { 0 };
    const off_t size = lseek(from, 0, SEEK_END);
    if (size < 0 || !zip_read(from, 0, start, size < 4 ? size : 4))
        return "it cannot be read";
    const char *why;
    if (!memcmp(start, "PK\3\4", 4)) {
        why = zip_first(from, size, n64_named, "there is no .z64, .n64 or .v64 in the zip", N64_MOST, N64_TOO_LARGE, n64_start, n64_put);
    } else if (size > (off_t)N64_MOST) {
        return N64_TOO_LARGE;
    } else {
        n64_start(size);
        why = n64_plain(from, size);
    }
    if (why && !n64_out.wrong)
        return why;
    if (n64_out.wrong || n64_out.game < N64_BOOTED || n64_out.game % 4)
        return "not a Nintendo 64 game";
    n64_pad(N64_PART);
    n64_put(n64_more.data + n64_more.starter, n64_more.program);
    if (n64_out.wrong)
        return "not a Nintendo 64 game";
    if (n64_out.keep_boot) {
        n64_pad(N64_PART);
        n64_put(n64_out.boot, sizeof n64_out.boot);
    }
    n64_pad(8);
    n64_flush();
    memcpy(start, "N64R", 4);
    uint8_t head[N64_HEAD];
    memcpy(head, start, 4);
    n64_put32(head + 4, n64_out.done - N64_HEAD);
    n64_put32(head + 8, n64_out.sum);
    if (n64_out.failed || lseek(n64_out.fd, 0, SEEK_SET) != 0 || write(n64_out.fd, head, sizeof head) != sizeof head)
        return "the card could not be written";
    return NULL;
}

// Whether the card has what was written.
static bool n64_there(const char *path)
{
    uint32_t crc = 0;
    const int fd = open(path, O_RDONLY);
    bool good = fd >= 0;
    for (uint32_t at = 0; good && at < n64_out.done;) {
        const uint32_t n = n64_out.done - at < N64_PART ? n64_out.done - at : N64_PART, head = at ? 0 : N64_HEAD;
        good = zip_read(fd, at, n64_out.part, n);
        if (good && !at)
            good = !memcmp(n64_out.part, "N64R", 4) && zip_word(n64_out.part + 4) == n64_out.done - N64_HEAD &&
                   zip_word(n64_out.part + 8) == n64_out.sum;
        if (good)
            crc = mz_crc32(crc, n64_out.part + head, n - head);
        at += n;
    }
    if (fd >= 0)
        close(fd);
    return good && crc == n64_out.crc;
}

// Make the file `to` of the game `path`, a .z64, .n64 or .v64 or a .zip with one. NULL, or why not.
static const char *n64_convert(const char *path, const char *support, const char *to)
{
    if (!n64_support(support))
        return "/sd/cores/n64.program is not there, damaged or of another version";
    const int from = open(path, O_RDONLY);
    if (from < 0)
        return strerror(errno);
    n64_start(0);
    n64_out.fd = open(to, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (n64_out.fd < 0) {
        const int why = errno;
        close(from);
        return strerror(why);
    }
    const char *why = n64_make(from);
    if (n64_out.failed)
        why = "the card could not be written";
    close(from);
    if (close(n64_out.fd) && !why)
        why = "the card could not be written";
    if (!why) {
        // From the card: what a file has is not kept in memory.
        sync();
        if (!n64_there(to))
            why = "the card does not hold what was written";
    }
    if (why)
        unlink(to);
    return why;
}
