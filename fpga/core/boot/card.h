/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Starting the kernel from the SD card: the file KERNEL.BIN in the root of its
 * FAT32 volume, or KERNEL.OLD if that is missing or damaged. A sector holds
 *
 *   TV_CARD_MAGIC, load address, length, entry, CRC of the image,
 *   CRC of the first 20 bytes, zeros
 *
 * and the image follows. Nothing here writes to the card.
 */
#ifndef TINYVCMI_CARD_H
#define TINYVCMI_CARD_H

#include <stdint.h>

#define TV_CARD_MAGIC 0x314b5445u /* "ETK1" */

/* Load the kernel; its entry, or 0, having said why. */
uint32_t tv_card_load(void);

/* sd.c. Each returns 0, or says what failed and returns -1. */
int tv_sd_start(void);
/* Whole sectors, any number, to a word-aligned place. */
int tv_sd_read(uint32_t sector, uint32_t count, void *to);

#endif
