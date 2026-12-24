/* SPDX-License-Identifier: GPL-3.0-only
 *
 * The boot ROM's side of the UART load protocol in tinyvcmi.h.
 */
#ifndef TINYVCMI_LOAD_H
#define TINYVCMI_LOAD_H

#include <stdint.h>

/* Forget any partial header and clear the receive error flags. */
void tv_load_reset(void);

/* Continue an IEEE CRC-32 kept inverted: start at ~0, finish with ~. */
uint32_t tv_crc32(uint32_t crc, const uint8_t *bytes, uint32_t count);

/* Whether an image fits the DDR3 and its entry is inside it. */
int tv_load_fits(uint32_t address, uint32_t length, uint32_t entry);

/* Nonzero once the PC has begun a load or sent Ctrl-\ three times: from then
 * on the board is the PC's. */
extern int tv_load_claimed;

/* Watch the UART for up to cycles core cycles. If a header starts, receive
 * the program it describes into the DDR3, then print "TinyVCMI RUN <entry>"
 * and return the entry once the line is sent; the caller must fence.i and
 * jump. Returns 0 if nothing was loaded. */
uint32_t tv_load_poll(uint32_t cycles);

#endif
