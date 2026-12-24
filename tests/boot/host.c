/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * The boot ROM's card.c and load.c on the PC, with a card that is a file:
 * host IMAGE prints what the ROM says, and what it would start. The memory a
 * kernel may be loaded to is real here, at the board's address, with nothing
 * mapped around it.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include "card.h"
#include "tinyvcmi.h"
#include "uart.h"

volatile uint32_t uart_rx, uart_status;
static uint8_t *card;
static uint32_t sectors, reads;

uint32_t tv_cycles(void) { static uint32_t t; return t += 1000; }
void tv_put_char(char c) { putchar(c); }
void tv_put_str(const char *s) { fputs(s, stdout); }
void tv_put_hex(uint32_t v) { printf("%08x", v); }
void tv_put_dec(uint32_t v) { printf("%u", v); }
void tv_wait_tx_idle(void) {}
void tv_dcache_wbinval(void) {}
int tv_sd_start(void) { return sectors ? 0 : -1; }

int tv_sd_read(uint32_t sector, uint32_t count, void *to)
{
	if ((uintptr_t)to & 3 || !count)
		abort();
	if (++reads > 200000) {
		puts("TOO MANY READS");
		abort();
	}
	if (sector >= sectors || count > sectors - sector)
		return -1;
	memcpy(to, card + 512ull * sector, 512ull * count);
	return 0;
}

int main(int argc, char **argv)
{
	void *ddr3 = (void *)(uintptr_t)TV_DDR3_BASE;
	int status = 0;

	if (mmap(ddr3, TV_DDR3_BYTES, PROT_READ | PROT_WRITE,
		 MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_FIXED_NOREPLACE, -1, 0) != ddr3)
		return 2;
	for (int i = 1; i < argc; i++) {
		FILE *f = fopen(argv[i], "rb");
		uint32_t entry;

		fseek(f, 0, SEEK_END);
		sectors = ftell(f) / 512;
		rewind(f);
		card = malloc(512ull * sectors + 1);
		if (fread(card, 512, sectors, f) != sectors)
			return 2;
		fclose(f);
		reads = 0;
		madvise(ddr3, TV_DDR3_BYTES, MADV_DONTNEED);
		entry = tv_card_load();
		printf("entry %08x first %08x reads %u\n", entry, *(uint32_t *)ddr3, reads);
		free(card);
	}
	return status;
}
