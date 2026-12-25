// SPDX-License-Identifier: GPL-3.0-or-later
#ifndef UPDATE_H
#define UPDATE_H

#include <stddef.h>
#include <stdint.h>

// Bytes the PC sent to this firmware itself; answers go to usb_write().
void update_feed(const uint8_t *data, size_t len);

#endif
