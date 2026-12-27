// SPDX-License-Identifier: GPL-3.0-or-later
// TinyNES in the FPGA: give its boot ROM the player, and the player its game and
// what was saved in it, keep what it saves, and see when it is over. The protocol is that of its firmware/boot/load.c and
// firmware/include/tinynes.h. No hardware here: tests/play runs it.
#ifndef PLAY_H
#define PLAY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define PLAY_GAME_MOST (2u << 20) // the player's CART_MAX
#define PLAY_SAVE_MOST (128u << 10)

// The player's settings for the next game, in hex; its own defaults with NULL.
bool play_settings(const char *hex);

// Before the core is touched, with the card: look at the files, whose sizes
// these are by their FILE_ number, 0 for no save or state. NULL if they can be
// sent, else why not. `part` has PART sectors and starts a cache line. What was
// kept from the last game is gone. With `resume` the game goes on from the state.
const char *play_check(uint8_t *part, const uint32_t *sizes, bool resume);

// Once the core has started. Returns when the game is over. NULL if nothing
// went wrong. `flash` says whether the FPGA is still TinyNES's and has to load
// its flash; it is not after RECONFIG.
const char *play_run(uint8_t *part, bool *flash);

// The UART is play_run's for now.
bool playing(void);

// What the player saved in the last game, until it is forgotten: the cartridge's
// battery save, as it left the game, and the last save state.
enum { KEPT_BATTERY, KEPT_STATE, KEPT };
typedef struct {
    uint8_t *data; // NULL for none
    uint32_t size, crc;
} kept_t;
const kept_t *play_kept(unsigned which);
void play_forget(void);

// Provided by the rest of the firmware, or the test.
void play_uart(bool tinynes); // at TinyNES's speed, or EspressoOS's; nothing is waiting then
size_t play_read(uint8_t *out, size_t max);
void play_write(const void *data, size_t len);
uint32_t play_ms(void);
void *play_memory(uint32_t size); // for free(); NULL if the rest needs it
void play_say(const char *line); // what TinyNES says, for a PC

#endif
