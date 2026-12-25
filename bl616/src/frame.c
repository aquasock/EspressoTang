// SPDX-License-Identifier: GPL-3.0-or-later
#include "frame.h"

// CRC-16/CCITT-FALSE.
static uint16_t crc16(uint16_t crc, uint8_t byte)
{
    crc ^= (uint16_t)(byte << 8);
    for (int i = 0; i < 8; i++)
        crc = (uint16_t)(crc & 0x8000 ? crc << 1 ^ 0x1021 : crc << 1);
    return crc;
}

uint32_t crc32_update(uint32_t crc, const void *data, size_t len)
{
    const uint8_t *p = data;
    crc = ~crc;
    while (len--) {
        crc ^= *p++;
        for (int i = 0; i < 8; i++)
            crc = crc & 1 ? crc >> 1 ^ 0xedb88320u : crc >> 1;
    }
    return ~crc;
}

typedef struct {
    uint8_t *out;
    size_t at, code_at;
    uint8_t code;
} cobs_t;

static void cobs_put(cobs_t *c, uint8_t byte)
{
    // A full block is closed only when more follows it.
    if (c->code == 0xff) {
        c->out[c->code_at] = 0xff;
        c->code_at = c->at++;
        c->code = 1;
    }
    if (byte) {
        c->out[c->at++] = byte;
        c->code++;
    } else {
        c->out[c->code_at] = c->code;
        c->code_at = c->at++;
        c->code = 1;
    }
}

size_t frame_encode(uint8_t *out, uint8_t type, const void *data, size_t len)
{
    const uint8_t *p = data;
    cobs_t c = { .out = out, .at = 2, .code_at = 1, .code = 1 };
    uint16_t crc = crc16(0xffff, type);
    out[0] = 0;
    cobs_put(&c, type);
    for (size_t i = 0; i < len; i++) {
        crc = crc16(crc, p[i]);
        cobs_put(&c, p[i]);
    }
    cobs_put(&c, (uint8_t)crc);
    cobs_put(&c, (uint8_t)(crc >> 8));
    out[c.code_at] = c.code;
    out[c.at++] = 0;
    return c.at;
}

// Decodes in place; returns the length of type and data, or 0.
static size_t decode(uint8_t *buf, size_t len)
{
    size_t in = 0, out = 0;
    // A first pass that changes nothing, so a refused message is still whole.
    while (in < len)
        in += buf[in];
    if (in != len)
        return 0;
    uint16_t crc = 0xffff;
    uint8_t last[2] = { 0, 0 };
    for (int write = 0; write < 2; write++) {
        in = out = 0;
        while (in < len) {
            const uint8_t code = buf[in++];
            for (uint8_t i = 1; i <= code; i++) {
                uint8_t byte;
                if (i < code)
                    byte = buf[in++];
                else if (code != 0xff && in < len)
                    byte = 0;
                else
                    break;
                if (write) {
                    buf[out] = byte;
                } else {
                    if (out >= 2)
                        crc = crc16(crc, last[0]);
                    last[0] = last[1];
                    last[1] = byte;
                }
                out++;
            }
        }
        if (out < 3 || crc != (last[0] | last[1] << 8))
            return 0;
    }
    return out - 2;
}

frame_event_t frame_feed(frame_decoder_t *d, uint8_t byte, size_t *len)
{
    if (!d->open) {
        if (byte)
            return FRAME_TEXT;
        d->open = true;
        d->len = 0;
        return FRAME_NONE;
    }
    if (byte) {
        d->hold[d->len++] = byte;
        if (d->len < d->size)
            return FRAME_NONE;
        *len = d->len;
        d->open = false;
        return FRAME_BAD;
    }
    if (d->len == 0)
        return FRAME_NONE;
    const size_t got = decode(d->hold, d->len);
    *len = got ? got : d->len;
    d->len = 0;
    // The zero that ends what is no message may start one.
    d->open = got == 0;
    return got ? FRAME_MESSAGE : FRAME_BAD;
}
