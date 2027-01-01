// SPDX-License-Identifier: GPL-2.0-or-later
// A game out of a zip, a part at a time, for snes_rom.h and n64_rom.h. No calls but the C
// library's for files, and miniz.
#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>

#include "miniz.h"

#define ZIP_PART (64 << 10)

static unsigned zip_half(const uint8_t *p)
{
    return p[0] | p[1] << 8;
}

static uint32_t zip_word(const uint8_t *p)
{
    return zip_half(p) | (uint32_t)zip_half(p + 2) << 16;
}

static bool zip_read(int fd, uint32_t at, void *to, uint32_t len)
{
    if (lseek(fd, at, SEEK_SET) != (off_t)at)
        return false;
    for (ssize_t n; len; len -= n, to = (uint8_t *)to + n)
        if ((n = read(fd, to, len)) <= 0)
            return false;
    return true;
}

// The first file in the zip that is `named` so: `start` gets its size and `put` its bytes. NULL, or why not.
static const char *zip_first(int from, uint32_t size, bool (*named)(const char *name, size_t length), const char *none,
                             uint32_t most, const char *too_large, void (*start)(uint32_t size),
                             void (*put)(const uint8_t *data, uint32_t len))
{
    static uint8_t in[ZIP_PART], window[TINFL_LZ_DICT_SIZE];
    static tinfl_decompressor inflater;
    static const char broken[] = "the zip is damaged";
    uint8_t end[22], entry[46], name[256];
    // Its directory is told of at the end, before a comment there may be.
    uint32_t at = 0;
    const uint32_t tail = size < sizeof in ? size : sizeof in;
    if (tail < sizeof end || !zip_read(from, size - tail, in, tail))
        return broken;
    for (at = tail - sizeof end; zip_word(in + at) != 0x06054b50 || at + sizeof end + zip_half(in + at + 20) != tail; at--)
        if (!at)
            return broken;
    memcpy(end, in + at, sizeof end);
    at = zip_word(end + 16);
    for (unsigned left = zip_half(end + 10);; left--) {
        if (!left)
            return none;
        if (!zip_read(from, at, entry, sizeof entry) || zip_word(entry) != 0x02014b50)
            return broken;
        const unsigned length = zip_half(entry + 28), short_ = length < sizeof name ? length : sizeof name;
        // Of a long one, its end.
        if (!zip_read(from, at + sizeof entry + length - short_, name, short_))
            return broken;
        if (named((char *)name, short_))
            break;
        at += sizeof entry + length + zip_half(entry + 30) + zip_half(entry + 32);
    }
    const uint32_t crc = zip_word(entry + 16), whole = zip_word(entry + 24), local = zip_word(entry + 42);
    uint32_t packed = zip_word(entry + 20);
    const unsigned method = zip_half(entry + 10);
    if (whole > most)
        return too_large;
    if (entry[8] & 1 || (method && method != 8))
        return "the zip is of a kind that is not known here";
    if (!zip_read(from, local, entry, 30) || zip_word(entry) != 0x04034b50)
        return broken;
    at = local + 30 + zip_half(entry + 26) + zip_half(entry + 28);
    start(whole);
    uint32_t sum = 0, made = 0, have = 0, used = 0, where = 0;
    tinfl_init(&inflater);
    for (tinfl_status status = TINFL_STATUS_NEEDS_MORE_INPUT; status != TINFL_STATUS_DONE;) {
        if (used == have && packed) {
            have = packed < sizeof in ? packed : sizeof in;
            used = 0;
            if (!zip_read(from, at, in, have))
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
        put(data, given);
    }
    return made == whole && sum == crc ? NULL : broken;
}
