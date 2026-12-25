// SPDX-License-Identifier: GPL-3.0-or-later
// A crash is noted in the flash and ends in a reset, which brings up Sipeed's
// debugger: the console is back, and the radio at the next power-up.
#ifndef CRASH_H
#define CRASH_H

#include <stdbool.h>
#include <stddef.h>

// The last crash, a line of text; false for none.
bool crash_text(char *out, size_t max);

#endif
