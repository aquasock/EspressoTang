// SPDX-License-Identifier: GPL-3.0-or-later
// The BL616's bridge, with the test at both ends of it.
#include <string.h>

#include "bridge.h"
#include "flow.h"
#include "frame.h"
#include "parts.h"

typedef void (*out_t)(const uint8_t *, size_t);
static out_t s_usb, s_fpga;

void to_usb(const void *data, size_t len) { s_usb(data, len); }
void to_fpga(uint8_t type, const void *data, size_t len)
{
    if (type && (len < 4 || type != ((const uint8_t *)data)[2]))
        __builtin_trap();
    s_fpga(data, len); }
size_t status_text(char *out, size_t max)
{
    // As long as can be, with every awkward byte in it.
    for (size_t i = 0; i < max; i++)
        out[i] = (char)(i % 7);
    return max;
}
void ends_start(out_t usb, out_t fpga) { s_usb = usb; s_fpga = fpga; }
static uint8_t s_command[LINK_DATA_MAX];
static size_t s_command_len;
void command_message(const uint8_t *data, size_t len) { memcpy(s_command, data, s_command_len = len); }
size_t ends_command(uint8_t *out) { memcpy(out, s_command, s_command_len); return s_command_len; }
int ends_linked(void) { return bridge.linked; }
static uint32_t s_taken;
void fpga_taken(uint32_t count) { s_taken = count; }
uint32_t ends_taken(void) { return s_taken; }
static uint8_t s_part[LINK_DATA_MAX];
static size_t s_part_len;
void wifi_part(const uint8_t *data, size_t len) { memcpy(s_part, data, s_part_len = len); }
size_t ends_part(uint8_t *out) { memcpy(out, s_part, s_part_len); return s_part_len; }

size_t flow_size(void) { return sizeof(flow_t); }
size_t parts_size(void) { return sizeof(parts_t); }
// The frame's parts, each after its length's two bytes.
size_t ends_split(const uint8_t *frame, size_t len, uint8_t *count, uint8_t *out)
{
    size_t at = 0, n, total = 0;
    while ((n = parts_next(frame, len, &at, count, out + total + 2))) {
        out[total] = n;
        out[total + 1] = n >> 8;
        total += 2 + n;
    }
    return total;
}
