// SPDX-License-Identifier: GPL-2.0-or-later
// A Super Nintendo game as the BL616 sends it to TinySNES: the 64 bytes of the cartridge's
// header, by which the core maps it, and then the whole game. No calls but the C library's
// for files, and miniz for zips: tests/snes runs it on a PC.
#pragma once
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>

#include "miniz.h"

#define SNES_HEADER 64
#define SNES_MOST (8 << 20) // the core's loader has 23 bits of address
#define SNES_PART (64 << 10)
#define SNES_BEFORE 16      // of what is before a header

// Where a header can be, LoROM, HiROM and ExHiROM, and the core's number for each.
enum { SNES_LOROM, SNES_HIROM, SNES_EXHIROM, SNES_MAPS };
static const uint32_t snes_places[SNES_MAPS] = { 0x7fc0, 0xffc0, 0x40ffc0 };

struct snes_rom {
    uint32_t size, crc; // of the file made
    unsigned save_kb;   // 0 for a cartridge without a battery
};

static struct {
    int fd;
    uint8_t part[SNES_PART];
    uint32_t used, skip, size, crc;
    uint8_t near[SNES_MAPS][SNES_BEFORE + SNES_HEADER];
    bool failed;
} snes_out;

static void snes_flush(void)
{
    uint32_t done = 0;
    while (!snes_out.failed && done < snes_out.used) {
        const ssize_t n = write(snes_out.fd, snes_out.part + done, snes_out.used - done);
        if (n <= 0)
            snes_out.failed = true;
        else
            done += n;
    }
    snes_out.used = 0;
}

// More of the game, of which the first `skip` bytes, a copier's, are left out.
static void snes_put(const uint8_t *data, uint32_t len)
{
    const uint32_t skip = snes_out.skip < len ? snes_out.skip : len;
    snes_out.skip -= skip;
    data += skip;
    len -= skip;
    for (int map = 0; map < SNES_MAPS; map++) {
        const uint32_t from = snes_places[map] - SNES_BEFORE, to = snes_places[map] + SNES_HEADER;
        const uint32_t start = from > snes_out.size ? from : snes_out.size;
        const uint32_t end = to < snes_out.size + len ? to : snes_out.size + len;
        if (start < end)
            memcpy(snes_out.near[map] + (start - from), data + (start - snes_out.size), end - start);
    }
    snes_out.crc = mz_crc32(snes_out.crc, data, len);
    snes_out.size += len;
    while (len) {
        const uint32_t room = SNES_PART - snes_out.used, n = room < len ? room : len;
        memcpy(snes_out.part + snes_out.used, data, n);
        snes_out.used += n;
        data += n;
        len -= n;
        if (snes_out.used == SNES_PART)
            snes_flush();
    }
}

static unsigned snes_half(const uint8_t *p)
{
    return p[0] | p[1] << 8;
}

static uint32_t snes_word(const uint8_t *p)
{
    return snes_half(p) | (uint32_t)snes_half(p + 2) << 16;
}

static bool snes_read(int fd, uint32_t at, void *to, uint32_t len)
{
    if (lseek(fd, at, SEEK_SET) != (off_t)at)
        return false;
    for (ssize_t n; len; len -= n, to = (uint8_t *)to + n)
        if ((n = read(fd, to, len)) <= 0)
            return false;
    return true;
}

// How well it looks like a header: tang_snes_load.c of TinyTang's firmware weighs the same.
static int snes_score(const uint8_t *h)
{
    const unsigned sum = snes_half(h + 0x1e), map = h[0x15] & 15;
    bool text = true;
    for (int i = 0x10; i < 0x15; i++)
        text &= h[i] >= 0x20 && h[i] <= 0x7e;
    return (sum && (sum ^ snes_half(h + 0x1c)) == 0xffff ? 3 : 0) + (map <= 3 || map == 5 ? 2 : 0) +
           (h[0x17] >= 1 && h[0x17] <= 13) + text;
}

// What TinySNES does not have, by the kind of cartridge; NULL if it has all of it.
static const char *snes_missing(const uint8_t *h)
{
    static const char *const chips[16] = {
        [2] = "the OBC1 chip", [3] = "the SA-1 chip", [4] = "the S-DD1 chip", [5] = "the S-RTC clock",
        [14] = "a chip of its own", [15] = "a chip of its own (Cx4, SPC7110, ST010, ST011 or ST018)",
    };
    return (h[0x16] & 15) >= 3 ? chips[h[0x16] >> 4] : NULL;
}

// The header is what the core goes by, so it is made to say what is so.
static void snes_mend(uint8_t *h, int map, uint32_t size)
{
    // It takes the two lowest bits for the map, and some have others there.
    static const uint8_t maps[SNES_MAPS] = { 0x20, 0x21, 0x26 };
    if ((h[0x15] & 3) != map)
        h[0x15] = (h[0x15] & 0x10) | maps[map];
    // The power of two of KB that holds it all; it knows none below 128.
    unsigned kb = 7;
    while (1024u << kb < size)
        kb++;
    h[0x17] = kb;
    if (h[0x18] > 7)
        h[0x18] = 0;
}

// Only what a battery keeps is saved.
static unsigned snes_save_kb(const uint8_t *h, const uint8_t *before)
{
    static const uint16_t batteries = 1 << 2 | 1 << 5 | 1 << 6 | 1 << 9 | 1 << 10;
    if (!(batteries >> (h[0x16] & 15) & 1))
        return 0;
    unsigned kb = h[0x18] & 15;
    if (h[0x16] >> 4 == 1) {
        // One with a SuperFX says it elsewhere, and the core gives it 64 KB at most.
        if (!kb)
            kb = before[SNES_BEFORE - 3];
        if (kb < 1 || kb > 6)
            kb = 5;
    }
    return kb >= 1 && kb <= 7 ? 1u << kb : 0;
}

static const char *snes_plain(int from, uint32_t size)
{
    static uint8_t some[SNES_PART];
    for (uint32_t at = 0; at < size;) {
        const uint32_t n = size - at < sizeof some ? size - at : sizeof some;
        if (!snes_read(from, at, some, n))
            return "it cannot be read";
        snes_put(some, n);
        at += n;
    }
    return NULL;
}

static void snes_start(uint32_t size)
{
    snes_out.used = SNES_HEADER; // which comes last
    memset(snes_out.part, 0, SNES_HEADER);
    memset(snes_out.near, 0, sizeof snes_out.near);
    snes_out.size = snes_out.crc = 0;
    snes_out.failed = false;
    snes_out.skip = size % 1024 == 512 ? 512 : 0;
}

static bool snes_named(const char *name, size_t length)
{
    return length > 4 && (!strncasecmp(name + length - 4, ".sfc", 4) || !strncasecmp(name + length - 4, ".smc", 4));
}

static const char *snes_unzip(int from, uint32_t size)
{
    static uint8_t in[SNES_PART], window[TINFL_LZ_DICT_SIZE];
    static tinfl_decompressor inflater;
    static const char broken[] = "the zip is damaged";
    uint8_t end[22], entry[46], name[256];
    // Its directory is told of at the end, before a comment there may be.
    uint32_t at = 0;
    const uint32_t tail = size < sizeof in ? size : sizeof in;
    if (tail < sizeof end || !snes_read(from, size - tail, in, tail))
        return broken;
    for (at = tail - sizeof end; snes_word(in + at) != 0x06054b50 || at + sizeof end + snes_half(in + at + 20) != tail; at--)
        if (!at)
            return broken;
    memcpy(end, in + at, sizeof end);
    at = snes_word(end + 16);
    for (unsigned left = snes_half(end + 10);; left--) {
        if (!left)
            return "there is no .sfc or .smc in the zip";
        if (!snes_read(from, at, entry, sizeof entry) || snes_word(entry) != 0x02014b50)
            return broken;
        const unsigned length = snes_half(entry + 28), short_ = length < sizeof name ? length : sizeof name;
        // Of a long one, its end.
        if (!snes_read(from, at + sizeof entry + length - short_, name, short_))
            return broken;
        if (snes_named((char *)name, short_))
            break;
        at += sizeof entry + length + snes_half(entry + 30) + snes_half(entry + 32);
    }
    const uint32_t crc = snes_word(entry + 16), whole = snes_word(entry + 24), local = snes_word(entry + 42);
    uint32_t packed = snes_word(entry + 20);
    const unsigned method = snes_half(entry + 10);
    if (whole > SNES_MOST + 512)
        return "larger than the 8 MB there is room for";
    if (entry[8] & 1 || (method && method != 8))
        return "the zip is of a kind that is not known here";
    if (!snes_read(from, local, entry, 30) || snes_word(entry) != 0x04034b50)
        return broken;
    at = local + 30 + snes_half(entry + 26) + snes_half(entry + 28);
    snes_start(whole);
    uint32_t sum = 0, made = 0, have = 0, used = 0, where = 0;
    tinfl_init(&inflater);
    for (tinfl_status status = TINFL_STATUS_NEEDS_MORE_INPUT; status != TINFL_STATUS_DONE;) {
        if (used == have && packed) {
            have = packed < sizeof in ? packed : sizeof in;
            used = 0;
            if (!snes_read(from, at, in, have))
                return broken;
            at += have;
            packed -= have;
        }
        const uint8_t *data = in + used;
        size_t taken = have - used, given;
        if (method) {
            given = sizeof window - where;
            data = window + where;
            status = tinfl_decompress(&inflater, in + used, &taken, window, window + where, &given,
                                      packed ? TINFL_FLAG_HAS_MORE_INPUT : 0);
            if (status < TINFL_STATUS_DONE || (status == TINFL_STATUS_NEEDS_MORE_INPUT && !packed))
                return broken;
            where = (where + given) % sizeof window;
        } else {
            given = taken;
            status = packed ? TINFL_STATUS_NEEDS_MORE_INPUT : TINFL_STATUS_DONE;
        }
        used += taken;
        made += given;
        if (made > whole)
            return broken;
        sum = mz_crc32(sum, data, given);
        snes_put(data, given);
    }
    return made == whole && sum == crc ? NULL : broken;
}

static const char *snes_make(int from, struct snes_rom *rom)
{
    uint8_t start[4] = { 0 };
    const off_t size = lseek(from, 0, SEEK_END);
    if (size < 0 || !snes_read(from, 0, start, size < 4 ? size : 4))
        return "it cannot be read";
    if (size > SNES_MOST + 512)
        return "larger than the 8 MB there is room for";
    const char *why;
    if (!memcmp(start, "PK\3\4", 4)) {
        why = snes_unzip(from, size);
    } else {
        snes_start(size);
        why = snes_plain(from, size);
    }
    if (why)
        return why;
    int map = SNES_LOROM, best = 0;
    for (int i = 0; i < SNES_MAPS; i++) {
        const int score = snes_out.size >= snes_places[i] + SNES_HEADER ? snes_score(snes_out.near[i] + SNES_BEFORE) : 0;
        // One of more than 4 MB may have the same twice, and the last is what the console sees.
        if (score > best || (score && score == best && i == SNES_EXHIROM && map == SNES_HIROM)) {
            best = score;
            map = i;
        }
    }
    if (!best || snes_out.size > SNES_MOST)
        return "not a Super Nintendo game";
    static char said[128];
    uint8_t *header = snes_out.near[map] + SNES_BEFORE;
    const char *missing = snes_missing(header);
    if (missing) {
        snprintf(said, sizeof said, "its cartridge has %s, which TinySNES does not", missing);
        return said;
    }
    snes_mend(header, map, snes_out.size);
    rom->save_kb = snes_save_kb(header, snes_out.near[map]);
    rom->size = SNES_HEADER + snes_out.size;
    snes_flush();
    if (snes_out.failed || lseek(snes_out.fd, 0, SEEK_SET) != 0 || write(snes_out.fd, header, SNES_HEADER) != SNES_HEADER)
        return "the card could not be written";
    return NULL;
}

// Whether the card has what was written: the header, and the game's sum.
static bool snes_there(const char *path, uint32_t size)
{
    static uint8_t some[SNES_PART];
    uint32_t sum = 0;
    const int fd = open(path, O_RDONLY);
    bool good = fd >= 0;
    for (uint32_t at = 0; good && at < size;) {
        const uint32_t n = size - at < sizeof some ? size - at : sizeof some, head = at ? 0 : SNES_HEADER;
        good = snes_read(fd, at, some, n);
        if (good)
            sum = mz_crc32(sum, some + head, n - head);
        at += n;
    }
    if (fd >= 0)
        close(fd);
    return good && sum == snes_out.crc;
}

// Make the file `to` of the game `path`, a .sfc, a .smc or a .zip with one. NULL, or why not.
static const char *snes_convert(const char *path, const char *to, struct snes_rom *rom)
{
    const int from = open(path, O_RDONLY);
    if (from < 0)
        return strerror(errno);
    snes_out.fd = open(to, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (snes_out.fd < 0) {
        const int why = errno;
        close(from);
        return strerror(why);
    }
    const char *why = snes_make(from, rom);
    if (!why && snes_out.failed)
        why = "the card could not be written";
    close(from);
    if (close(snes_out.fd) && !why)
        why = "the card could not be written";
    if (!why) {
        // From the card: what a file has is not kept in memory.
        sync();
        if (!snes_there(to, rom->size))
            why = "the card does not hold what was written";
    }
    if (why)
        unlink(to);
    return why;
}
