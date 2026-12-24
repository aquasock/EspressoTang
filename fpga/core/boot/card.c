/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Finds the kernel's file on a FAT32 volume and loads it; see card.h. The
 * card's contents are not trusted: every number from it is checked before it
 * is used. tests/boot runs this file on the PC.
 */
#include "card.h"
#include "load.h"
#include "tinyvcmi.h"
#include "uart.h"



static uint32_t sector[128];		/* the last one read by get() */
static uint32_t held;			/* its number, 0 for none */
static uint32_t fat, data, clusters, per_cluster, root;

static int say(const char *what)
{
	tv_put_str("card: ");
	tv_put_str(what);
	tv_put_str("\r\n");
	return -1;
}

static uint32_t byte(uint32_t at)
{
	return ((const uint8_t *)sector)[at];
}

static uint32_t half(uint32_t at)
{
	return byte(at) | byte(at + 1) << 8;
}

static uint32_t word(uint32_t at)
{
	return half(at) | half(at + 2) << 16;
}

static int get(uint32_t number)
{
	if (number && number == held)
		return 0;
	held = 0;
	if (tv_sd_read(number, 1, sector))
		return -1;
	held = number;
	return 0;
}

static int is_volume(void)
{
	return half(510) == 0xaa55 && word(82) == 0x33544146u /* "FAT3" */ &&
	       half(86) == 0x2032 /* "2 " */;
}

static int mount(void)
{
	uint32_t start = 0, fat_size, total;

	if (get(0))
		return -1;
	if (!is_volume()) {
		if (half(510) != 0xaa55)
			return say("no partition table");
		for (int i = 0; i < 4 && !start; i++) {
			uint32_t entry = 446 + 16 * i, kind = byte(entry + 4);

			if (kind == 0x0b || kind == 0x0c)
				start = word(entry + 8);
		}
		if (!start || get(start))
			return say("no FAT32 partition");
		if (!is_volume())
			return say("no FAT32 volume");
	}
	per_cluster = byte(13);
	fat_size = word(36);
	total = word(32);
	root = word(44);
	if (half(11) != 512 || !per_cluster || (per_cluster & (per_cluster - 1)) ||
	    !half(14) || byte(16) < 1 || byte(16) > 2 || fat_size > 1u << 21 ||
	    total > ~0u - start ||
	    half(14) + byte(16) * fat_size >= total)
		return say("damaged FAT32 volume");
	fat = start + half(14);
	data = fat + byte(16) * fat_size;
	clusters = (total - (data - start)) / per_cluster;
	if (clusters + 2 > fat_size * 128)
		return say("damaged FAT32 volume");
	return 0;
}

static int valid(uint32_t cluster)
{
	return cluster >= 2 && cluster - 2 < clusters;
}

static uint32_t place(uint32_t cluster)
{
	return data + (cluster - 2) * per_cluster;
}

/* The link after a valid cluster; 0 if it cannot be read. */
static uint32_t next(uint32_t cluster)
{
	if (get(fat + cluster / 128))
		return 0;
	return sector[cluster % 128] & 0x0fffffffu;
}

/* Look for a file in the root directory by its short name. */
static int find(const char *name, uint32_t *first, uint32_t *size)
{
	uint32_t cluster = root;

	/* A directory has at most 65,536 entries. */
	for (uint32_t left = 4096; left && valid(cluster);) {
		for (uint32_t s = 0; s < per_cluster && left; s++, left--) {
			if (get(place(cluster) + s))
				return -1;
			for (uint32_t e = 0; e < 512; e += 32) {
				uint32_t i = 0;

				if (byte(e) == 0)
					return -1;
				while (i < 11 && byte(e + i) == (uint8_t)name[i])
					i++;
				if (i < 11 || (byte(e + 11) & 0x18))
					continue;
				*first = half(e + 26) | half(e + 20) << 16;
				*size = word(e + 28);
				return 0;
			}
		}
		cluster = next(cluster);
	}
	return -1;
}

static uint32_t load(uint32_t cluster, uint32_t size)
{
	uint32_t address, length, entry, crc, left, skip = 1;
	uint8_t *to;

	if (size < 512 || !valid(cluster) || get(place(cluster))) {
		say("no kernel in it");
		return 0;
	}
	address = sector[1];
	length = sector[2];
	entry = sector[3];
	crc = sector[4];
	if (sector[0] != TV_CARD_MAGIC ||
	    ~tv_crc32(~0u, (const uint8_t *)sector, 20) != sector[5]) {
		say("no kernel in it");
		return 0;
	}
	if (!tv_load_fits(address, length, entry) || (address & 3) || (length & 3) ||
	    length > size - 512) {
		say("cut short, or for another place");
		return 0;
	}
	to = (uint8_t *)(uintptr_t)address;
	for (left = length; left;) {
		uint32_t here = place(cluster) + skip, room = per_cluster - skip;
		uint32_t whole = left / 512 < room ? left / 512 : room;

		if (whole && tv_sd_read(here, whole, to))
			return 0;
		to += 512 * whole;
		left -= 512 * whole;
		if (left && left < 512 && whole < room) {
			/* The last piece, so nothing past the image changes. */
			if (get(here + whole))
				return 0;
			for (uint32_t i = 0; i < left; i++)
				*to++ = (uint8_t)byte(i);
			left = 0;
		}
		skip = 0;
		if (left) {
			cluster = next(cluster);
			if (!valid(cluster)) {
				say("damaged file");
				return 0;
			}
		}
	}
	/* Check what reached the DDR3, not what is in the D-cache. */
	tv_dcache_wbinval();
	if (~tv_crc32(~0u, (const uint8_t *)(uintptr_t)address, length) != crc) {
		say("wrong checksum");
		return 0;
	}
	tv_put_str("TinyVCMI RUN ");
	tv_put_hex(entry);
	tv_put_str("\r\n");
	tv_wait_tx_idle();
	return entry;
}

uint32_t tv_card_load(void)
{
	static const char names[2][12] = { "KERNEL  BIN", "KERNEL  OLD" };

	held = 0;
	if (tv_sd_start()) {
		say("none, or it does not answer");
		return 0;
	}
	if (mount())
		return 0;
	for (int i = 0; i < 2; i++) {
		uint32_t first, size, entry;

		if (find(names[i], &first, &size)) {
			say(i ? "no kernel.old" : "no kernel.bin");
			continue;
		}
		say(i ? "loading kernel.old" : "loading kernel.bin");
		entry = load(first, size);
		if (entry)
			return entry;
	}
	return 0;
}
