// SPDX-License-Identifier: Apache-2.0
// The FPGA's configuration over JTAG, from the BL616's pins; see gowin.c.
#ifndef GOWIN_H
#define GOWIN_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define GOWIN_IDCODE 0x0001081bu // GW5AST-138

// Take the pins, and see that the FPGA is there.
bool gowin_open(void);
void gowin_close(void);
// The core that runs is gone after this.
bool gowin_erase(void);
void gowin_begin(void);
// The core's bytes, in order; `last` with the last of them. `hold` makes every
// clock longer. The board works without, too.
void gowin_send(const uint8_t *bytes, size_t len, bool last, unsigned hold);
// Start what was sent. False if the FPGA does not take it.
bool gowin_finish(void);
// Have the FPGA load the core in its flash, as at power-up.
void gowin_reload(void);

// The FPGA's status register before it was cleared and after, when all had been
// sent and at the end.
#define GOWIN_SEEN 4
extern uint32_t gowin_seen[GOWIN_SEEN];

// How it is cleared: the clocks it gets for that, and whether it is always told
// first to forget an error.
extern uint32_t gowin_clocks;
extern bool gowin_forget;

#endif
