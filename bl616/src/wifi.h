// SPDX-License-Identifier: GPL-3.0-or-later
// Wi-Fi as a client of one network. Ethernet frames pass between EspressoOS and
// the network unread; TCP/IP is EspressoOS's, and nothing here listens.
#ifndef WIFI_H
#define WIFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// At power-up: reads the network to join, if there is one, and then, if Wi-Fi
// has the radio, starts it.
bool wifi_load(void);
void wifi_boot(void);
bool wifi_has_network(void);
const char *wifi_text(void);
int wifi_command(int argc, char **argv);

// For wifi/port.c. The first two are called from the Wi-Fi library's task.
void wifi_event(int code, int value);
void wifi_received(const uint8_t *frame, size_t len);
bool wifi_output(const void *frame, size_t len);

#endif
