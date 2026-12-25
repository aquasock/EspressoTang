// SPDX-License-Identifier: GPL-3.0-or-later
// An Ethernet frame is longer than a message. It goes in parts, in order, each
// a message whose first byte has PART_FIRST, PART_LAST and a count of parts.
// kernel/src/link/parts.rs is the other end's.
#ifndef PARTS_H
#define PARTS_H

#include <stddef.h>
#include <stdint.h>

#include "frame.h"

#define PART_FIRST 0x80
#define PART_LAST 0x40
#define PART_COUNT 0x3f
#define PART_MAX (LINK_DATA_MAX - 1)
#define ETHERNET_MAX 1514

// Writes the next part of `frame` and moves `*at` past it. Returns the
// message's length, or 0 when all of it has gone. `count` runs on from one
// frame to the next.
size_t parts_next(const uint8_t *frame, size_t len, size_t *at, uint8_t *count, uint8_t *out);

typedef struct {
    uint8_t frame[ETHERNET_MAX];
    size_t len;         // 0 while waiting for a first part
    uint8_t count;
} parts_t;

// Returns the length of the frame that this part ends, in `p->frame`, or 0. A
// frame with a part missing is dropped.
size_t parts_take(parts_t *p, const uint8_t *data, size_t len);

#endif
