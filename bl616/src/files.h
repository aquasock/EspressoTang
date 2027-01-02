// SPDX-License-Identifier: GPL-3.0-or-later
// Files on the SD card, as EspressoOS says where they are: core.c has them.
#ifndef FILES_H
#define FILES_H

#include <stdbool.h>
#include <stdint.h>

enum { FILE_CORE, FILE_PROGRAM, FILE_GAME, FILE_BATTERY, FILE_STATE, FILE_CLOCK, FILES };

typedef struct {
    unsigned file, run;
    uint32_t in_run;
} place_t;

// The next sectors of the file, at most `most`; how many, or 0. `to` starts a
// cache line.
uint32_t file_next(place_t *at, uint8_t *to, uint32_t most);

// Where its piece `run` is, in sectors, or false if it has fewer.
bool file_run(unsigned file, unsigned run, uint32_t *first, uint32_t *count);

// The first sector of a core or a program: 512 bytes with
//   the magic, the number of bytes that follow, their CRC-32,
//   the FPGA's IDCODE or where the program goes, the head's CRC-32
typedef struct {
    uint32_t size, crc, about;
} head_t;

// Whether it is a head with this magic. The sector is left in `part`.
bool file_head(place_t *at, uint8_t *part, uint32_t magic, head_t *head);

#define PART 32 // sectors at a time

#endif
