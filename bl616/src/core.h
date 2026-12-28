// SPDX-License-Identifier: GPL-3.0-or-later
// Another core for the FPGA, from a file on the SD card that tools/core_file.py
// made. EspressoOS says where the file is, stops, and is gone; the core in the
// FPGA's flash, which this never changes, brings it back. No hardware here:
// tests/core runs it.
#ifndef CORE_H
#define CORE_H

#include <stdbool.h>
#include <stddef.h>

// "core": how the last one went. For EspressoOS alone:
//   core begin
//   core add SECTOR COUNT ...   the file's places on the card, in order
//   core program                and the places added from here on are of the
//                               program to give the core's boot ROM, if it has one,
//   core game BYTES TAG         and of the game this asks for (play.h), whose
//                               tag, 32 bits, EspressoOS chooses,
//   core battery BYTES          and of what was saved in it before,
//   core state BYTES
//   core clock BYTES            the file of a cartridge's clock
//   core settings HEX           for the player
//   core resume                 the game goes on from the state
//   core go                     and EspressoOS says goodbye
// For tests, until power-up:
//   core hold N                 the length of the clocks
//   core clear CLOCKS 0|1       how the FPGA is cleared (gowin_clocks, gowin_forget)
// After a game:
//   core kept                   lines: "wrong WHY" if something was, and
//                               "battery TAG BYTES CRC", and so for state and clock
//   core kept battery|state|clock     its bytes
//   core stored                 forget them
// If the file is no good, the FPGA has not been touched and EspressoOS gets a
// line of plain text. If it fails later, the FPGA loads its flash. With a game
// "core go" lasts until the game is over, and then brings EspressoOS back.
int core_command(int argc, char **argv);

bool core_loading(void);

// Have the FPGA load its flash. False while a core is being loaded.
bool core_reload(void);

// Provided by the rest of the firmware, or the test.
int command_printf(const char *format, ...) __attribute__((format(printf, 1, 2)));
void command_write(const void *data, size_t len);
void core_say(const char *text); // plain, to whatever the FPGA runs
void core_wait(unsigned ms);

#endif
