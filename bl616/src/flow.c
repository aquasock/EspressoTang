// SPDX-License-Identifier: GPL-3.0-or-later
#include "flow.h"

#include <string.h>

#define ROOM 508        // of the FPGA's 512
#define SILENCE_MS 100  // without a word of what is under way, it was lost

// Without its word.
#define PACE_BURST 264
#define PACE_RATE 20

void flow_start(flow_t *f)
{
    memset(f, 0, sizeof(*f));
}

void flow_taken(flow_t *f, uint32_t count, uint64_t now_ms)
{
    const uint32_t taken = count + f->lost;
    f->told = true;
    f->since = now_ms;
    // What was given up may come after all: then less was lost.
    if (taken - f->taken <= f->sent - f->taken)
        f->taken = taken;
    else if ((int32_t)(taken - f->sent) > 0) {
        f->lost -= taken - f->sent;
        f->taken = f->sent;
    }
}

bool flow_send(flow_t *f, size_t len, uint64_t now_ms)
{
    if (!f->told) {
        const uint64_t gone = (now_ms - f->since) * PACE_RATE;
        f->level = gone < f->level ? f->level - gone : 0;
        f->since = now_ms;
        if (f->level && f->level + len > PACE_BURST)
            return false;
        f->level += len;
    } else {
        if (f->sent != f->taken && now_ms - f->since > SILENCE_MS) {
            f->lost += f->sent - f->taken;
            f->taken = f->sent;
        }
        if (f->sent == f->taken)
            f->since = now_ms;
        else if (f->sent - f->taken + len > ROOM)
            return false;
    }
    f->sent += len;
    return true;
}
