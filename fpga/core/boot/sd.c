/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Reading the SD card through the core's host (rtl/sd_host.v), polled, at
 * 25 MHz: what kernel/src/sd.rs does, without high speed or writing.
 */
#include "card.h"
#include "tinyvcmi.h"
#include "uart.h"

#define SD(n)      TV_REG(0x8000 + 4 * (n))
#define SD_ID      SD(0)
#define SD_ARG     SD(1)
#define SD_CMD     SD(2)
#define SD_STATUS  SD(3)
#define SD_RESP    SD(4)
#define SD_CLOCK   SD(9)
#define SD_DATA    SD(10)
#define SD_PTR     SD(11)
#define SD_KEY     SD(13)

#define SHORT      (1u << 6)
#define LONG       (2u << 6)
#define IN         (1u << 8)
#define WIDE       (1u << 10)
#define LEAD       (1u << 11)
#define BUSY       (1u << 12)
#define RUNNING    1u
#define ERRORS     0xfeu
#define RESP_CRC   0x08u
#define R1_ERRORS  0xfdf98008u
#define MOST       16u

static int by_block;

static int command(uint32_t index, uint32_t arg, uint32_t flags, int r1)
{
	uint32_t status;

	SD_ARG = arg;
	SD_CMD = index | flags;
	while ((status = SD_STATUS) & RUNNING)
		;
	status &= ERRORS;
	if (index == 41)
		status &= ~RESP_CRC;	/* R3 carries none */
	if (status || (r1 && (SD_RESP & R1_ERRORS))) {
		tv_put_str("card: CMD");
		tv_put_dec(index);
		tv_put_str(" host ");
		tv_put_hex(status);
		tv_put_str(" card ");
		tv_put_hex(SD_RESP);
		tv_put_str("\r\n");
		return -1;
	}
	return 0;
}

int tv_sd_start(void)
{
	uint32_t start, rca;

	if (SD_ID != 0x53444331u)	/* "SDC1" */
		return -1;
	SD_KEY = 0;
	SD_CLOCK = 1u << 8 | 188;	/* 399 kHz */
	if (command(0, 0, LEAD, 0) || command(8, 0x1aa, SHORT, 0) ||
	    (SD_RESP & 0xfff) != 0x1aa)
		return -1;
	start = tv_cycles();
	do {
		if (tv_cycles() - start > TV_CORE_HZ) {
			tv_put_str("card: does not start\r\n");
			return -1;
		}
		if (command(55, 0, SHORT, 1) ||
		    command(41, 0x40ff8000u, SHORT, 0))
			return -1;
	} while (!(SD_RESP >> 31));
	by_block = SD_RESP >> 30 & 1;
	if (command(2, 0, LONG, 0) || command(3, 0, SHORT, 0))
		return -1;
	rca = SD_RESP & 0xffff0000u;
	if (command(7, rca, SHORT | BUSY, 1))
		return -1;
	SD_CLOCK = 1u << 8 | 3;		/* 25 MHz */
	/* ACMD6: four data lines */
	return command(55, rca, SHORT, 1) || command(6, 2, SHORT, 1) ? -1 : 0;
}

int tv_sd_read(uint32_t sector, uint32_t count, void *to)
{
	uint32_t *word = to;

	while (count) {
		uint32_t n = count < MOST ? count : MOST;
		int bad = command(n == 1 ? 17 : 18, by_block ? sector : sector * 512,
				  SHORT | IN | WIDE | (n - 1) << 16, 1);

		if (n > 1)
			bad |= command(12, 0, SHORT | BUSY, 1);
		if (bad)
			return -1;
		SD_PTR = 0;
		for (uint32_t i = 0; i < n * 128; i++)
			*word++ = SD_DATA;
		sector += n;
		count -= n;
	}
	return 0;
}
