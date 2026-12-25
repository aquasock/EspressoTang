// SPDX-License-Identifier: GPL-3.0-or-later
// How much may be sent to EspressoOS without overrunning the FPGA's 512-byte
// receive buffer. EspressoOS says how much it has taken out, and so much may be
// under way. One that never says so empties it every 10 ms, and is sent bytes
// at a rate that allows for that. No hardware here: tests/link runs it.
#ifndef FLOW_H
#define FLOW_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    bool told;          // EspressoOS says what it takes
    uint32_t sent;      // bytes since the start
    uint32_t taken;     // of those, known to be out of the buffer
    uint32_t lost;      // the difference to EspressoOS's count: bytes it never got
    uint64_t since;     // when `taken` last moved, or the pacing was last looked at
    size_t level;       // of the pacing
} flow_t;

void flow_start(flow_t *f);
// EspressoOS's count of all it has taken since the start.
void flow_taken(flow_t *f, uint32_t count, uint64_t now_ms);
// Whether `len` bytes may go now; if so they count as sent.
bool flow_send(flow_t *f, size_t len, uint64_t now_ms);

#endif
