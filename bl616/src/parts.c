// SPDX-License-Identifier: GPL-3.0-or-later
#include "parts.h"

#include <string.h>

size_t parts_next(const uint8_t *frame, size_t len, size_t *at, uint8_t *count, uint8_t *out)
{
    if (*at >= len)
        return 0;
    const size_t n = len - *at < PART_MAX ? len - *at : PART_MAX;
    out[0] = (*at == 0 ? PART_FIRST : 0) | (*at + n == len ? PART_LAST : 0) | (*count & PART_COUNT);
    memcpy(out + 1, frame + *at, n);
    *at += n;
    ++*count;
    return 1 + n;
}

size_t parts_take(parts_t *p, const uint8_t *data, size_t len)
{
    if (len < 2)
        return 0;
    const uint8_t head = data[0], count = head & PART_COUNT;
    if (head & PART_FIRST)
        p->len = 0;
    else if (p->len == 0 || count != ((p->count + 1) & PART_COUNT)) {
        p->len = 0;
        return 0;
    }
    if (p->len + len - 1 > sizeof(p->frame)) {
        p->len = 0;
        return 0;
    }
    memcpy(p->frame + p->len, data + 1, len - 1);
    p->len += len - 1;
    p->count = count;
    if (!(head & PART_LAST))
        return 0;
    const size_t whole = p->len;
    p->len = 0;
    return whole;
}
