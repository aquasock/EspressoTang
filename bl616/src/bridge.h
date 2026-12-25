// SPDX-License-Identifier: GPL-3.0-or-later
// What passes between the PC on USB and the FPGA's UART. Until EspressoOS asks
// for messages every byte goes through untouched, so the core's boot ROM and
// its loader see a plain serial port. No hardware here: tests/link runs it.
#ifndef BRIDGE_H
#define BRIDGE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Provided by the rest of the firmware, or the test.
void to_usb(const void *data, size_t len);
void to_fpga(const void *data, size_t len); // whole; not mixed with another call's
size_t status_text(char *out, size_t max);

typedef struct {
    bool linked;        // EspressoOS is speaking in messages
    uint32_t bad;       // messages that arrived damaged
} bridge_state_t;

extern volatile bridge_state_t bridge;

void bridge_from_fpga(const uint8_t *data, size_t len);

// At most LINK_DATA_MAX bytes. While `bridge.linked`, EspressoOS must have
// some 10 ms after each call to empty its buffer.
void bridge_from_usb(const uint8_t *data, size_t len);

#endif
