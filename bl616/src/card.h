// SPDX-License-Identifier: GPL-3.0-or-later
// The SD card, read only. It is the FPGA's but for the moments between these.
#ifndef CARD_H
#define CARD_H

#include <stdbool.h>
#include <stdint.h>

#define SECTOR_SIZE 512

// Only when nothing in the FPGA uses it.
bool card_take(void);
bool card_read(void *to, uint32_t first, uint32_t count);
void card_give(void);

#endif
