// SPDX-License-Identifier: GPL-3.0-or-later
// Messages on a byte stream that also carries plain text. A message is
//   0x00  COBS(type, data..., CRC-16 low, CRC-16 high)  0x00
// kernel/src/link.rs has the same code for the other end, and tests/link
// compares the two.
#ifndef FRAME_H
#define FRAME_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// On the wire to EspressoOS a whole message fits its 512-byte receive buffer.
#define LINK_DATA_MAX 240
#define SERVICE_DATA_MAX 1040
#define FRAME_BODY(data) ((data) + 3)
#define FRAME_WIRE(data) (FRAME_BODY(data) + FRAME_BODY(data) / 254 + 3)

// Between EspressoOS and the BL616.
enum {
    MSG_HELLO = 0x01,   // from the BL616: its version, in answer to LINK_HELLO
    MSG_BYE = 0x02,     // from EspressoOS: plain text follows
    MSG_CONSOLE = 0x10, // console bytes, either way
    MSG_STATUS = 0x20,  // empty from EspressoOS; text in answer
    MSG_TAKEN = 0x21,   // from EspressoOS: how many bytes it has taken since MSG_HELLO's
                        // last, 32 bits (flow.h)
    MSG_COMMAND = 0x30, // from EspressoOS: a number, text (command.h)
    MSG_OUTPUT = 0x31,  // to it: the command's number, text
    MSG_DONE = 0x32,    // to it: the command's number, its status
    MSG_KEYBOARD = 0x40,// to it: a HID boot keyboard's report
    MSG_MOUSE = 0x41,   // to it: buttons, pressed; x, y, wheel since the last, 16 bits
    MSG_PAD = 0x42,     // to it: which; connected; buttons, 16 bits; hat; four sticks, 16 bits
    MSG_NETWORK = 0x50, // to it: Wi-Fi connected; the address, 6 bytes; signal, dBm;
                        // 8 random bytes
    MSG_FRAME = 0x51,   // part of an Ethernet frame, either way (parts.h)
};

// EspressoOS asks for messages with this. A terminal shows nothing for it.
#define LINK_HELLO "\x1b_EspressoTang link 1\x1b\\"

uint32_t crc32_update(uint32_t crc, const void *data, size_t len);

// Returns the length written to `out`, which holds FRAME_WIRE(len).
size_t frame_encode(uint8_t *out, uint8_t type, const void *data, size_t len);

typedef struct {
    uint8_t *hold;      // FRAME_WIRE(data maximum) bytes
    size_t size, len;
    bool open;
} frame_decoder_t;

typedef enum {
    FRAME_NONE,         // nothing yet
    FRAME_TEXT,         // the byte is plain text
    FRAME_MESSAGE,      // hold[0] is the type, hold[1..len] the data
    FRAME_BAD,          // hold[0..len] was no message
} frame_event_t;

// After FRAME_MESSAGE and FRAME_BAD, `*len` says how much of `hold` there is,
// until the next byte.
frame_event_t frame_feed(frame_decoder_t *d, uint8_t byte, size_t *len);

#endif
