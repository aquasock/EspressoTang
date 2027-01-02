// SPDX-License-Identifier: GPL-3.0-or-later
// TinyNES or TinyGBC in the FPGA: give its boot ROM the player, and the player its game and
// what was saved in it, keep what it saves, and see when it is over. The protocol is that of
// their firmware/boot/load.c and firmware/include, the same but for the name. TinySNES has no
// player: its core is held in reset while it is given the game and the battery save, and again
// when HOME and - are held, to read the save. EspressoN64's core has no player either and is
// known by its game's file, which starts as the core wants it; it gives the save while the game runs. No hardware here: tests/play runs it.
#ifndef PLAY_H
#define PLAY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define PLAY_GAME_MOST (4u << 20) // TinyGBC's CART_MAX; TinyNES's is 2 MB, and each player says its own
#define PLAY_WHOLE_MOST (64u + (8u << 20)) // without a player: a header, and TinySNES's largest
#define PLAY_N64_MOST (12u + (68u << 20)) // EspressoN64's largest game with what goes behind it
#define PLAY_SAVE_MOST (192u << 10) // a state holds the cartridge's memory, of which there may be 128 KB

// The player's settings for the next game, in hex; it keeps its own with NULL. For TinySNES
// they are ten bytes: the pad's map, the picture, the volume's two, all three as its frames have
// them, and how many KB the cartridge's battery keeps. For EspressoN64 they are nine: what the
// game saves in, and the pad's map, both as its study/rdp/n64_sys.v has them.
bool play_settings(const char *hex);

// Before the core is touched, with the card: look at the files, whose sizes
// these are by their FILE_ number, 0 for none. NULL if they can be
// sent, else why not. `part` has PART sectors and starts a cache line. What was
// kept from the last game is gone. With `resume` the game goes on from the state.
// Without `player` the core is TinySNES's or EspressoN64's.
const char *play_check(uint8_t *part, const uint32_t *sizes, bool resume, bool player);

// Once the core has started. Returns when the game is over. NULL if nothing
// went wrong. `flash` says whether the FPGA is still the player's core's and has to load
// its flash; it is not after RECONFIG.
const char *play_run(uint8_t *part, bool *flash);

// The UART is play_run's for now.
bool playing(void);

// What the player saved in the last game, until it is forgotten: the cartridge's
// battery save, as it left the game, the last save state, and
// what the cartridge's clock counts from.
enum { KEPT_BATTERY, KEPT_STATE, KEPT_CLOCK, KEPT };
// In pieces: the BL616's memory is in two parts, and neither has 128 KB in one.
#define PLAY_PIECE 4096u
#define PLAY_PIECES (PLAY_SAVE_MOST / PLAY_PIECE)
typedef struct {
    uint8_t *piece[PLAY_PIECES]; // the first is NULL for none; all but the last are full
    uint32_t size, crc;
} kept_t;
const kept_t *play_kept(unsigned which);
void play_forget(void);

// Provided by the rest of the firmware, or the test.
void play_uart(bool player); // at the players' speed, or EspressoOS's and EspressoN64's; nothing is waiting then
size_t play_read(uint8_t *out, size_t max);
void play_write(const void *data, size_t len);
uint32_t play_ms(void);
bool play_memory(uint8_t **piece, uint32_t size); // all its pieces, each for free(); none if the rest needs it
void play_say(const char *line); // what the player says, for a PC

#endif
