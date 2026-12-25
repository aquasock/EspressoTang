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
// Whole; not mixed with another call's. `type` is the message's, 0 for text.
void to_fpga(uint8_t type, const void *data, size_t len);
size_t status_text(char *out, size_t max);

typedef struct {
    bool linked;        // EspressoOS is speaking in messages
    uint32_t starts;    // how often it has asked to
    uint32_t bad;       // messages that arrived damaged
} bridge_state_t;

extern volatile bridge_state_t bridge;

// Provided by command.c, wifi.c and main.c, or the test.
void command_message(const uint8_t *data, size_t len);
void wifi_part(const uint8_t *data, size_t len);
void fpga_taken(uint32_t count);

// A message to EspressoOS, of at most LINK_DATA_MAX bytes; dropped if it does
// not speak in messages.
void link_send(uint8_t type, const void *data, size_t len);

void bridge_from_fpga(const uint8_t *data, size_t len);

// At most LINK_DATA_MAX bytes.
void bridge_from_usb(const uint8_t *data, size_t len);

#endif
