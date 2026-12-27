// SPDX-License-Identifier: GPL-2.0-or-later
// What EspressoOS has that the C library does not, for C programs.
#ifndef ESPRESSO_H
#define ESPRESSO_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

void sleep_ms(unsigned ms);
// Since the system started.
unsigned uptime_ms(void);

// Have what is typed at once and not shown, until turned off or the program ends.
bool console_raw(bool raw);
// How many bytes standard input can read without waiting, if it is the console.
int console_typed(void);

// Have the BL616 run a command, as `bt` does. How many bytes it answered, at most
// `most` of them in `answer`, or -1 with errno set; EIO if the command failed.
long bl616(const char *command, void *answer, size_t most);

// The memory malloc has, 4 MiB unless a program defines this as something else.
extern const unsigned heap_size;

// The screen, for one program at a time. The console has it back when the
// program closes it or ends, however it ends.
struct screen {
    int fd;
    int width, height;
    uint32_t *page;     // 0x00RRGGBB, width to a line: draw here
};

// False, with errno set, if another program has it (EBUSY).
bool screen_open(struct screen *);
// Show what was drawn from the next frame on, and have the other page, which
// still has the picture before that, to draw in.
bool screen_show(struct screen *);
void screen_close(struct screen *);
// The same, but the console is not seen until the next program has closed it, or
// for 15 seconds.
void screen_leave_black(struct screen *);

// Sound over HDMI, a Pmod I2S2 and the speaker, for one program at a time: a file to write pairs of 16-bit
// samples to, left first, which waits when a third of a second is ahead. Silent at
// once when it is closed. -1 with errno set, EBUSY if another program has it.
int sound_open(void);
// Samples a second, 48000 unless told; any from 4000 to the sound unit's own, which
// is played as it is, where others are converted.
#define SOUND_OWN_RATE 48828
bool sound_rate(int sound, unsigned rate);
bool sound_volume(int sound, unsigned percent);
// The speaker's level, on top of the volume; 50 unless told.
bool sound_speaker(int sound, unsigned percent);
// Wait until all that was written is played.
bool sound_finish(int sound);
// How often it ran out while playing.
unsigned sound_gaps(int sound);

enum {
    PAD_B = 1 << 0, PAD_A = 1 << 1, PAD_Y = 1 << 2, PAD_X = 1 << 3,
    PAD_L = 1 << 4, PAD_R = 1 << 5, PAD_ZL = 1 << 6, PAD_ZR = 1 << 7,
    PAD_MINUS = 1 << 8, PAD_PLUS = 1 << 9, PAD_L3 = 1 << 10, PAD_R3 = 1 << 11,
    PAD_HOME = 1 << 12, PAD_CAPTURE = 1 << 13,
    PAD_UP = 1 << 16, PAD_RIGHT = 1 << 17, PAD_DOWN = 1 << 18, PAD_LEFT = 1 << 19,
};

// What is held on any of the gamepads; the left sticks count as the cross.
uint32_t pads_held(void);

#endif
