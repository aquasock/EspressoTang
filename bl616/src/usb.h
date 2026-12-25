// SPDX-License-Identifier: GPL-3.0-or-later
#ifndef USB_H
#define USB_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// The PC picks what the port is by the rate it opens it at: at this one it
// talks to this firmware (update.c), at any other to the console.
#define SERVICE_BAUD 14400

void usb_start(void);
// Starting the radio stops the clock USB runs from. The PC sees the port go and
// come back.
void usb_restart(void);
bool usb_service(void);
bool usb_open(void);

// Never waits: what does not fit is dropped, and all of it with no program at
// the other end.
void usb_write(const void *data, size_t len);

size_t usb_read(uint8_t *out, size_t max);

#endif
