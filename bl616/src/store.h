// SPDX-License-Identifier: GPL-3.0-or-later
// What is kept in the flash past the update's staging area: pairings, choices,
// how starting the radio went, and the last crash.
#ifndef STORE_H
#define STORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define STORE_BASE 0x3F0000u
#define STORE_LOG 0x3FE000u     // starts of the radio
#define STORE_CRASH 0x3FF000u

typedef enum {
    STORE_LE_PAIRINGS,
    STORE_PADS,
    STORE_RADIO_OFF,            // one byte: the radio stays off at power-up
    STORE_KINDS,
} store_kind_t;

#define STORE_MAX 1024

// Returns how much was kept, or 0 for nothing or something damaged.
size_t store_read(store_kind_t kind, void *data, size_t max);
// The old contents stay until the new are written and checked.
bool store_write(store_kind_t kind, const void *data, size_t len);

// The radio is not started at power-up after two starts in a row that did not
// end well, so that USB and the update still work.
bool radio_allowed(void);
void radio_trying(void);
void radio_worked(void);
const char *radio_kept_off(void);   // why, or NULL

#endif
