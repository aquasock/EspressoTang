// SPDX-License-Identifier: GPL-3.0-or-later
// The BL616's bridge, with the test at both ends of it.
#include <string.h>

#include "bridge.h"
#include "frame.h"

typedef void (*out_t)(const uint8_t *, size_t);
static out_t s_usb, s_fpga;

void to_usb(const void *data, size_t len) { s_usb(data, len); }
void to_fpga(const void *data, size_t len) { s_fpga(data, len); }
size_t status_text(char *out, size_t max)
{
    // As long as can be, with every awkward byte in it.
    for (size_t i = 0; i < max; i++)
        out[i] = (char)(i % 7);
    return max;
}
void ends_start(out_t usb, out_t fpga) { s_usb = usb; s_fpga = fpga; }
int ends_linked(void) { return bridge.linked; }
