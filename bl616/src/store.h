// SPDX-License-Identifier: GPL-3.0-or-later
// What is kept in the flash past the update's staging area: pairings, choices,
// how starting the radio went, and the last crash.
#ifndef STORE_H
#define STORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define STORE_BASE 0x3F0000u
#define STORE_WIFI_LOG 0x3FD000u // starts of Wi-Fi
#define STORE_LOG 0x3FE000u     // starts of Bluetooth
#define STORE_CRASH 0x3FF000u

typedef enum {
    STORE_LE_PAIRINGS,
    STORE_PADS,
    STORE_RADIO,                // one byte, a radio_t: who has it from power-up on
    STORE_COUNTRY,              // two letters: which Wi-Fi channels there are
    STORE_NETWORK,              // the Wi-Fi network and its password
    STORE_KINDS,                // at most 6 fit before STORE_WIFI_LOG
} store_kind_t;

#define STORE_MAX 1024

// Returns how much was kept, or 0 for nothing or something damaged.
size_t store_read(store_kind_t kind, void *data, size_t max);
// The old contents stay until the new are written and checked.
bool store_write(store_kind_t kind, const void *data, size_t len);

// Neither is started at power-up after two starts in a row that did not end
// well, so that USB and the update still work.
typedef enum { START_BLUETOOTH, START_WIFI } start_t;
bool start_allowed(start_t what);
void start_trying(start_t what);
void start_worked(start_t what);
void start_forgive(start_t what);   // it may be tried again

// Bluetooth and Wi-Fi share one antenna, and both at once were not reliable
// (record BRD-010). So one of them has the radio from power-up to power-down.
typedef enum { RADIO_BLUETOOTH, RADIO_OFF, RADIO_WIFI } radio_t; // as kept
radio_t radio_choice(void);         // from the next power-up on
bool radio_choose(radio_t who);
const char *radio_name(radio_t who);
// Who gets it if the board starts now; `network`: there is one to join.
radio_t radio_next(bool network);
void radio_begin(bool network);     // once, at power-up
radio_t radio_now(void);
// Before starting either. False if the other has it.
bool radio_take(radio_t who);

#endif
